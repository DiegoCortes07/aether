//! A code transfer is a separate expiring proposal. It never starts a build,
//! a session or a push. Only metadata and the approved pack digest are stored.
use super::{
    machines::{self,Role}, pack, remote::{self,Target,Transport}, source::{self,Checkout},
    store::{Observation,Outcome,Phase,Record,Store},
};
use aether_run::{sha256,Effects,Permit,Recipe,RetryBudget,Run};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{fmt::Write, fs::OpenOptions};

#[cfg(test)]
mod tests;
mod absence;

const CHUNK: usize = 512 * 1024;
const RECIPE: &str = "source-pack";
pub(super) const HELP: &str = "/equipos enviar <equipo> [SHA completo] [desde <SHA que ya está allí>]\n/equipos enviar lista · ver <id> · cancelar <id> <huella>\nSe revisa el historial de Git local. No envía cambios sin confirmar ni publica ramas.\nEl chat espera a que resuelvas los envíos pendientes de esa cuenta.";
const CHANGED: &str = "el envío, el permiso o la copia del proyecto cambió o venció; no se enviaron más datos";
const CUT: &str = "no hay un acuse válido. No se sabe qué llegó; usa el mismo id para reanudar";

pub(super) fn absence(db: &Store, project: Option<&str>, now: u64) -> Result<String, String> {
    absence::report(db, project, now)
}

#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    run:String,
    machine:String,
    role:Role,
    project:String,
    commit:String,
    base:Option<String>,
    sha256:String,
    bytes:u64,
    expires_ms:u64,
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Route { target:Target, manifest:Manifest, commits:usize }

fn route(r:&Record) -> Result<Route,String> {
    let route: Route = serde_json::from_value(r.plan.route.clone()).map_err(|_| CHANGED)?;
    let m = &route.manifest;
    let run = &r.plan.run;
    if run.recipe.name != RECIPE || run.id != m.run || run.project != m.project
        || run.source_sha != m.commit || run.destination != m.machine || m.role != route.target.role
        || m.machine != route.target.machine || m.expires_ms != run.permit.deadline_ms
        || sha256(remote::encode(m)?.as_bytes()) != route.target.wire_sha
        || m.bytes == 0 || m.bytes > pack::MAX_PACKAGE_BYTES as u64
    { return Err(CHANGED.into()); }
    Ok(route)
}

pub(super) fn bound_target(r: &Record) -> Result<Target, String> {
    route(r)?.target.approved(r)
}

/// What an upload carries, as its card showed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Contents { pub sha256:String, pub bytes:u64, pub commits:usize }

fn concurrent_uploads(db: &rusqlite::Connection, machine: &str) -> bool {
    machines::has_cap(db, machine, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false)
        || machines::has_cap(db, machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false)
}

/// Sends the code of a job whose card showed these contents. A cut is resumed with the same id; if it cannot be
/// finished, it is closed here so it does not hold the machine: nothing runs from an upload.
#[allow(clippy::too_many_arguments)]
pub(super) fn transfer(
    db:&mut Store, repo:&Checkout<'_>, project:&str, mut approved:Target, commit:&str, base:Option<&str>, shown:&Contents,
    now:&dyn Fn()->u64, request:&Transport<'_>, retry:&dyn Fn()->bool,
) -> Result<(),String> {
    let mut words = vec![approved.machine.as_str(),commit];
    if let Some(base) = base { words.extend(["desde",base]); }
    let mut r = propose(db,repo,project,&words,now())?;
    let saved = route(&r)?;
    // A pack has its own manifest and names the account's default agent, not
    // necessarily the requested one. Pin everything else, including the exact
    // machine revision checked at launch (except benign probe bumps on concurrent nodes).
    approved.wire_sha.clone_from(&saved.target.wire_sha);
    approved.profile.clone_from(&saved.target.profile);
    if concurrent_uploads(&db.conn, &approved.machine) && approved.manual_window.is_none() {
        approved.machine_revision = saved.target.machine_revision;
    }
    if saved.target != approved {
        db.request_stop(&r,now())?;
        return Err(CHANGED.into());
    }
    if (&saved.manifest.sha256,saved.manifest.bytes,saved.commits) != (&shown.sha256,shown.bytes,shown.commits) {
        db.request_stop(&r,now())?;
        return Err("lo que habría que enviar ya no es lo que mostraba la tarjeta; pídelo otra vez".into());
    }
    let id = r.id().to_owned();
    let _lock = exclusive(db,&r)?;
    let mut last = Ok(());
    for attempt in 0..4 {
        if attempt > 0 && !retry() { break; }
        let (key,resume) = (r.challenge().to_owned(),r.phase!=Phase::Proposed);
        last = send(db,repo,r,resume,&saved.target.user,&key,now,request).map(|_| ());
        r = db.lookup(project,&id)?;
        match (r.phase,r.outcome) {
            (Phase::Ended,Some(Outcome::Passed)) => return Ok(()),
            (Phase::Ended,_) => return Err(refusal(&r)),
            (Phase::Proposed,_) => break, // Nothing left this PC, and asking again would say the same.
            _ => {}
        }
    }
    close(db,&r,now())?;
    Err(last.err().unwrap_or_else(|| "se cortó el envío del código y no se pudo retomar; no se inició nada".into()))
}

/// Keep the proposal's pinned account valid through confirmation or resumption.
pub(super) fn before_probe(db:&mut Store, machine:&str, now:u64) -> Result<UploadLock,String> {
    let guard = probe_lock(db, machine)?;
    let concurrent = concurrent_uploads(&db.conn, machine);
    for r in db.history(None,super::store::History::Transfer)? {
        if r.phase == Phase::Ended || r.plan.run.destination != machine { continue; }
        let _lock = match exclusive(db, &r) {
            Ok(lock) => lock,
            Err(_) if concurrent => continue,
            Err(err) => return Err(err),
        };
        // A pending proposal could have been confirmed while we waited for the snapshot.
        let current = db.lookup(&r.plan.run.project, r.id())?;
        if current.phase == Phase::Ended { continue; }
        let deadline = current.plan.run.permit.deadline_ms;
        if current.phase == Phase::Proposed && now >= current.plan.expires_ms.min(deadline) { continue; }
        if now < deadline {
            if concurrent { continue; }
            return Err(format!("«{machine}» tiene un envío pendiente. Revisa /equipos enviar lista en el proyecto del envío."));
        }
        // Only an expired, already admitted upload can leave a stale occupied slot.
        close(db, &current, now)?;
    }
    Ok(guard)
}

fn close(db:&mut Store, r:&Record, now:u64) -> Result<Record,String> {
    if r.phase==Phase::Proposed { return db.request_stop(r,now); }
    db.observe(r,Observation::Finished(Outcome::Incomplete,&json!({"local_only":true})),now)
}

pub(super) struct UploadLock(std::fs::File);

/// Serialize publishing an upload target with the chat's probe, not with the full transfer.
fn probe_lock(db:&Store, machine:&str) -> Result<UploadLock,String> {
    let path = db.dir.join(format!(".upload-probe-{}.lock", sha256(machine.as_bytes())));
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path).map_err(|_| "no se pudo bloquear el envío")?;
    let attempts = if concurrent_uploads(&db.conn, machine) { 60 } else { 1 };
    for attempt in 0..attempts {
        if lock.try_lock().is_ok() {
            return Ok(UploadLock(lock));
        }
        if attempt + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    Err("otra ventana está comprobando el equipo; inténtalo de nuevo".into())
}

impl Drop for UploadLock {
    fn drop(&mut self) {
        // A concurrent fork may still hold the same open file description
        // until exec. Closing only our descriptor would delay the next resume.
        let _ = self.0.unlock();
    }
}

/// A second process must not resume or close the same upload mid-frame.
fn exclusive(db:&Store, r:&Record) -> Result<UploadLock,String> {
    let path = db.dir.join(format!(".upload-{}.lock",r.id()));
    let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path).map_err(|_| "no se pudo bloquear el envío")?;
    lock.try_lock().map_err(|_| "otra ventana está enviando este paquete")?;
    Ok(UploadLock(lock))
}

fn refusal(r:&Record) -> String {
    r.receipt.as_ref().and_then(|v| v["reason"].as_str()).and_then(super::controller::explanation)
        .unwrap_or("la máquina no admite recibir el código de este proyecto; ejecuta otra vez el instalador en ella").into()
}

fn propose(db:&mut Store, repo:&Checkout<'_>, project:&str, words:&[&str], now:u64) -> Result<Record,String> {
    let (machine,tip,base) = match words {
        [id] => (*id,None,None),
        [id,sha] => (*id,Some(*sha),None),
        [id,"desde",base] => (*id,None,Some(*base)),
        [id,sha,"desde",base] => (*id,Some(*sha),Some(*base)),
        _ => return Err(HELP.into()),
    };
    if !machines::alias_ok(machine) || matches!(machine,"github"|"pc"|"local"|"aqui")
        || base.is_some_and(|s| !source::sha(s)) { return Err(HELP.into()); }
    db.writable()?;
    machines::initialize(&db.conn)?;
    let role = machines::role(&db.conn,machine)?.ok_or("no se ha comprobado la función de este equipo")?;
    let commit = repo.select(tip)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let recipe = Recipe::parse(r#"{"recipe":1,"name":"source-pack","title":"Transferencia de Git",
        "kind":"task","source":"project","steps":[{"run":["aether-node","put"],"cwd":"."}],
        "limits":{"timeSecs":2700,"logMb":1},"effects":"external"}"#)?;
    let permit = Permit { version:1,run:id.clone(),limits:recipe.limits.clone(),
        retries:RetryBudget::default(),effects:Effects::External,
        deadline_ms:remote::deadline(&db.conn,machine,now,now.saturating_add(2_700_000),20)? };
    let run = Run::new(&id,project,&commit,machine,"pc",recipe,permit)?;
    // Reject missing permissions before inspecting a potentially large history.
    Target::bind(&db.conn,&run,role,"")?;
    let pack = pack::prepare_detailed(repo.runner, repo.root, &commit, base).map_err(|err| match err {
        pack::PackError::Safety(failure) => format!("no puedo enviar el código: {}", failure.compute_message(base.is_some())),
        pack::PackError::Lfs => "no puedo enviar el código: el proyecto usa Git LFS, que la nube todavía no admite".into(),
        pack::PackError::TooLarge => "no puedo enviar el código: el código que falta allí ocupa más de 100 MB".into(),
        pack::PackError::InvalidBase => "no puedo crear el paquete: la base indicada no es un ancestro válido del commit".into(),
        pack::PackError::NoNewCommits => "no hay commits nuevos que enviar desde esa base".into(),
        pack::PackError::InvalidIdentity | pack::PackError::Git(_) => {
            "no puedo comprobar el historial o crear el paquete; revisa la base, los límites, los archivos sensibles y Git LFS".into()
        }
    })?;
    let manifest = Manifest {
        run:id, machine:machine.into(), role, project:project.into(), commit,
        base:base.map(str::to_owned),sha256:pack.sha256,bytes:pack.bytes.len() as u64,
        expires_ms:run.permit.deadline_ms,
    };
    let _guard = probe_lock(db, machine)?;
    let target = Target::bind(&db.conn,&run,role,&remote::encode(&manifest)?)?;
    let saved = Route { target, manifest, commits:pack.commits };
    db.propose(run,json!(saved),now,now.saturating_add(remote::EXPIRY))
}

fn show(r:&Record,now:u64) -> Result<String,String> {
    let saved = route(r)?;
    let m = &saved.manifest;
    let id = &m.run;
    let key = r.challenge();
    let mut out = format!("Envío {id} · {}\nRol: {} · proyecto: {}\nCommit: {}\nBase ya presente: {}\n{} commits · {} bytes · SHA-256 {}",
        saved.target.describe(), if m.role==Role::Build {"build"} else {"agent"}, m.project, m.commit,
        m.base.as_deref().unwrap_or("ninguna: incluye todo el historial alcanzable"),saved.commits,m.bytes,m.sha256);
    if r.phase == Phase::Ended {
        if r.outcome == Some(Outcome::Refused) {
            if let Some(hint) = r.receipt.as_ref().and_then(|v| v["reason"].as_str()).and_then(super::controller::explanation) {
                return Ok(format!("{out}\n{hint}"));
            }
        }
        out.push_str(match r.outcome {
            Some(Outcome::Passed) => "\nPaquete recibido y validado por el nodo. No se ha iniciado ningún trabajo.",
            Some(Outcome::Cancelled) => "\nPropuesta descartada. No se inició el envío.",
            Some(Outcome::Refused) => "\nEl nodo no admite la importación de este proyecto. Comprueba allowImport.",
            _ => "\nSeguimiento cerrado aquí. Podría quedar una copia en el equipo; no se borró nada allí.",
        });
        return Ok(out);
    }
    let (verb,until) = if r.phase==Phase::Proposed {
        ("confirmar",r.plan.expires_ms)
    } else {
        if let Some(offset) = r.receipt.as_ref().and_then(|v| v["next_offset"].as_u64()).filter(|n| *n <= m.bytes) {
            let _ = write!(out, "\nÚltimo acuse: {offset} de {} bytes.", m.bytes);
        }
        out.push_str("\nEnvío sin confirmar; se consultará el desplazamiento antes de continuar.");
        ("reanudar",m.expires_ms)
    };
    if until > now {
        let _ = write!(out,"\nRevisa el historial, incluidos los archivos borrados. La inspección no garantiza que no haya secretos.\nNo se enviarán cambios sin commit. Vence en {} s.\n/equipos enviar {verb} {id} {key} {} historial",
            (until-now).div_ceil(1000),saved.target.user);
    } else {
        out.push_str("\nPlazo vencido. Cierra el seguimiento antes de preparar otra solicitud.");
    }
    let _ = write!(out,"\n/equipos enviar cancelar {id} {key}");
    Ok(out)
}

fn frame(m:&Manifest,rid:u64,offset:usize,chunk:&[u8]) -> Value {
    let mut upload = json!(m);
    let mut encoded = machines::b64_encode(chunk);
    while encoded.len() % 4 != 0 { encoded.push('='); }
    upload["offset"]=json!(offset);
    upload["chunk_sha256"]=json!(sha256(chunk));
    upload["data"]=Value::String(encoded);
    json!({"op":"put","rid":rid,"v":1,"upload":upload})
}

fn acknowledged(m:&Manifest, rid:u64, reply:&Value) -> Option<usize> {
    let result = &reply["result"];
    let next = result["next_offset"].as_u64()?;
    if reply["ok"] != true || reply["rid"] != rid || result["run"] != m.run
        || result["commit"] != m.commit || result["sha256"] != m.sha256
        || result["project"] != m.project || result["bytes"] != m.bytes || next > m.bytes
        || result["complete"].as_bool()? != (next==m.bytes) { return None; }
    usize::try_from(next).ok()
}

/// The first message carries no object bytes. In particular, a machine without
/// an import grant or with a different protocol never receives an initial chunk.
fn transmit(db:&mut Store, mut r:Record, saved:Route, pack:pack::Package,
    now:impl Fn()->u64, request:&Transport<'_>) -> Result<String,String>
{
    let m = &saved.manifest;
    let mut probe = true;
    let mut offset = 0;
    loop {
        let chunk = if probe { &[][..] } else { &pack.bytes[offset..(offset+CHUNK).min(pack.bytes.len())] };
        let rid = r.revision;
        let message = frame(m,rid,offset,chunk);
        let machine = saved.target.for_upload(&db.conn,&r.plan.run)?;
        let rev_changed = machine.revision != saved.target.machine_revision
            && (!concurrent_uploads(&db.conn, &m.machine) || saved.target.manual_window.is_some());
        if rev_changed || machine.state!="active"
            || now()>=m.expires_ms || db.lookup(&m.project,&m.run)?.revision!=rid { return Err(CHANGED.into()); }
        let reply = match request(&db.dir,&machine,&message) {
            Ok(v) => v,
            Err(e) if e.starts_with("host_key_rejected:") => {
                machines::block_pin(&db.conn,&machine.id,machine.revision,now())?;
                db.observe(&r,Observation::Unknown,now())?;
                return Err("SSH rechazó la huella del servidor. Equipo bloqueado; revisa /equipos.".into());
            }
            Err(_) => Value::Null,
        };
        if let Some((reason, hint)) = super::controller::denial(&reply).filter(|_| reply["rid"] == rid) {
            if probe && r.phase == Phase::Offered {
                let receipt = json!({"import":false, "reason":reason});
                let result = db.observe(&r, Observation::Finished(Outcome::Refused, &receipt), now())?;
                return show(&result, now());
            }
            db.observe(&r, Observation::Unknown, now())?;
            return Err(hint.into());
        }
        if probe && r.phase == Phase::Offered && reply["rid"] == rid && reply["ok"] == false
            && reply["error"]["code"] == "denied" && reply["error"]["reason"] == "import_not_allowed"
        {
            let result = db.observe(&r,Observation::Finished(Outcome::Refused,&json!({"import":false})),now())?;
            return show(&result,now());
        }
        let Some(next) = acknowledged(m,rid,&reply).filter(|n|probe || *n==offset+chunk.len()) else {
            let unknown = db.observe(&r,Observation::Unknown,now())?;
            return Ok(format!("{CUT}.\n{}",show(&unknown,now())?));
        };
        let progress = json!({"next_offset":next,"sha256":m.sha256,"commit":m.commit});
        if next == pack.bytes.len() {
            let result = remote::finish(db,&r,Outcome::Passed,&progress,now())?;
            return show(&result,now());
        }
        r = db.observe(&r,Observation::Progress(&m.run,&progress),now())?;
        probe = false;
        offset = next;
    }
}

fn send(db:&mut Store, repo:&Checkout<'_>, r:Record, resume:bool, user:&str, key:&str,
    now:impl Fn()->u64, request:&Transport<'_>) -> Result<String,String>
{
    let saved = route(&r)?;
    let m = &saved.manifest;
    let target = &saved.target;
    if user!=target.user || key!=r.challenge() || r.stop_requested || r.phase==Phase::Ended
        || resume==(r.phase==Phase::Proposed) || now()>=m.expires_ms
        || (!resume && now()>=r.plan.expires_ms)
    { return Err(CHANGED.into()); }
    let wire = remote::encode(m)?;
    let account = sha256(remote::encode(target)?.as_bytes());
    if resume && r.account.as_ref()!=Some(&account) { return Err(CHANGED.into()); }
    target.for_upload(&db.conn,&r.plan.run)?;
    let pack = pack::prepare(repo.runner,repo.root,&m.commit,m.base.as_deref()).map_err(|_| CHANGED)?;
    if pack.sha256!=m.sha256 || pack.bytes.len() as u64!=m.bytes || pack.commits!=saved.commits {
        return Err(CHANGED.into());
    }
    let r = if resume { r } else {
        db.claim_checked(&r,key,&account,now(),|tx| target.reserve(tx,&r.plan.run,&wire))?
    };
    transmit(db,r,saved,pack,now,request)
}

pub(super) fn command(
    db:&mut Store, repo:&Checkout<'_>, project:&str, args:&str, now:impl Fn()->u64, request:&Transport<'_>,
) -> Result<String,String> {
    if args.len()>320 || args.chars().any(char::is_control) { return Err(HELP.into()); }
    let words: Vec<_> = args.split_whitespace().collect();
    let (id,key) = match words.as_slice() {
        [] | ["ayuda"|"help"] => return Ok(HELP.into()),
        ["lista"] => {
            let mut out = String::from("Envíos de código · /equipos enviar ver <id>");
            for r in db.history(Some(project),super::store::History::Transfer)? {
                if r.plan.run.recipe.name == RECIPE {
                    let state = match r.phase {
                        Phase::Proposed if r.plan.expires_ms <= now() => "propuesta vencida",
                        Phase::Proposed => "propuesta",
                        Phase::Active => "transferencia pendiente",
                        Phase::Offered | Phase::Uncertain => "sin acuse confirmado",
                        Phase::Ended => match r.outcome {
                            Some(Outcome::Passed) => "recibido",
                            Some(Outcome::Refused) => "rechazado",
                            Some(Outcome::Cancelled) => "cancelado",
                            _ => "cerrado aquí",
                        },
                    };
                    let _ = write!(out,"\n{:.12} · {:.12} · {} · {state}",r.id(),r.plan.run.source_sha,r.plan.run.destination);
                }
            }
            return Ok(out);
        }
        ["ver",id] => return show(&db.lookup(project,id)?,now()),
        ["cancelar",id,key] | ["confirmar"|"reanudar",id,key,_,"historial"] => (*id,*key),
        ["confirmar"|"reanudar"|"ver"|"cancelar",..] => return Err(HELP.into()),
        _ => return show(&propose(db,repo,project,&words,now())?,now()),
    };
    let r = db.lookup(project,id)?;
    if r.plan.run.recipe.name!=RECIPE || r.challenge()!=key || r.phase==Phase::Ended { return Err(CHANGED.into()); }
    db.writable()?;
    let _lock = exclusive(db,&r)?;
    if words[0]=="cancelar" {
        let _ = route(&r)?;
        let result = close(db,&r,now())?;
        return show(&result,now());
    }
    send(db,repo,r,words[0]=="reanudar",words[3],key,now,request)
}
