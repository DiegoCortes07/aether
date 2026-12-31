//! Explicit, user-only command surface for the local Compute machine registry.

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json,Value};
    use std::{cell::Cell,path::PathBuf};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path=std::env::temp_dir().join(format!("aether-equipos-{}",uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap(); Self(path)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.0); } }
    fn key() -> String {
        let mut blob=Vec::new(); blob.extend_from_slice(&11u32.to_be_bytes()); blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32u32.to_be_bytes()); blob.extend(std::iter::repeat(7u8).take(32));
        let encoded = machines::b64_encode(&blob);
        format!("ssh-ed25519 {encoded}")
    }

    #[test]
    fn quoted_identity_paths_keep_spaces_and_windows_backslashes() {
        assert_eq!(parse_words(r#"agregar lab diego host 22 own ssh-ed25519 AAA "C:\Users\Diego\ssh keys\compute""#).unwrap().last().unwrap(), r"C:\Users\Diego\ssh keys\compute");
        assert!(parse_words("agregar lab \"unfinished").is_err());
        assert_eq!(parse_words("agregar\nlab").unwrap(), vec!["agregar", "lab"]);
    }

    #[test]
    fn probe_contract_pins_machine_role_projects_and_platform_facts() {
        let answer=json!({"rid":9,"ok":true,"result":{"machine":"lab","role":"build","projects":["a".repeat(64)],"linux":true,"arch":"x64","systemd_persistent":true,"memory_mib":16384,"tools":["cargo","rustc"],"network":false,"spending":false,"state_id":"a".repeat(64),"boot_id":"b".repeat(64),"now_ms":1000}});
        let state = observation::parse(&answer["result"]).unwrap();
        let probe=parse_probe(&answer,9,"lab",&key(),&state,1_000).unwrap();
        assert_eq!(probe.role,Some(machines::Role::Build));
        assert_eq!(probe.projects,vec!["a".repeat(64)]);
        assert!(probe.linux && probe.x64 && probe.systemd_persistent);
        assert_eq!(probe.memory_mib,16384);
        let before_reboot = observation::StateEvidence {
            state_id: state.state_id.clone(), boot_id: "c".repeat(64), now_ms: state.now_ms,
        };
        assert_eq!(parse_probe(&answer,9,"lab",&key(),&before_reboot,1_000).unwrap().boot_id, "b".repeat(64));
        assert!(parse_probe(&answer,8,"lab",&key(),&state,1_000).is_err());
        assert!(parse_probe(&answer,9,"other",&key(),&state,1_000).is_err());
        let mut unsafe_facts=answer.clone(); unsafe_facts["result"]["spending"]=json!(true);
        assert!(parse_probe(&unsafe_facts,9,"lab",&key(),&state,1_000).is_err());
    }

    #[test]
    fn only_a_dedicated_agent_may_declare_model_network_and_the_profile_is_not_an_acl() {
        let temp = Temp::new();
        let store = Store::open(&temp.0).unwrap();
        let db = &store.conn;
        machines::initialize(db).unwrap();
        let project = "c".repeat(64);
        let first = machines::begin_pairing(db,"lab","linux.example","worker",22,
            machines::MachineTrust::Own,&key(),None,1).unwrap();
        let answer = json!({"rid":2,"ok":true,"result":{"machine":"lab","role":"agent","projects":[project],
            "linux":true,"arch":"x64","systemd_persistent":true,"memory_mib":8192,
            "tools":["aether-node","git","codex"],"network":true,"spending":false,
            "model":"codex-stable","session_alias":"work","codex_version":"codex-cli 1.2.3",
            "state_id":"a".repeat(64),"boot_id":"b".repeat(64),"now_ms":2}});
        for (field,value) in [("role",json!("build")),("network",json!(false)),
            ("spending",json!(true)),("session_alias",json!("")),("model",json!(null)),
            ("codex_version",json!("line\nnext")),("tools",json!(["git"]))] {
            let mut bad = answer.clone();
            bad["result"][field] = value;
            let state = observation::parse(&answer["result"]).unwrap();
            assert!(parse_probe(&bad,2,"lab",&key(),&state,2).is_err(),"{field}");
        }
        let state = observation::parse(&answer["result"]).unwrap();
        let facts = parse_probe(&answer,2,"lab",&key(),&state,2).unwrap();
        let agents = remote_agents(&answer["result"]).unwrap();
        let seen = machines::record_verified_probe(db,"lab",&facts,&agents,Some(first.revision),2).unwrap();
        assert_eq!(machines::agents(db,"lab").unwrap(),agents);
        assert!(!machines::get_grant(db,"lab",&project).unwrap().agent);
        assert!(detail(&store,"lab",9).unwrap().contains("codex-stable"));
        machines::set_grant(db,"lab",&project,machines::Role::Agent,true,0,3).unwrap();
        let mut changed = agents;
        changed.get_mut("codex").unwrap().session_alias = "other".into();
        assert!(machines::record_verified_probe(db,"lab",&facts,&changed,Some(first.revision),4).is_err());
        machines::record_verified_probe(db,"lab",&facts,&changed,Some(seen.revision),5).unwrap();
        assert!(!machines::get_grant(db,"lab",&project).unwrap().agent);
    }

    #[test]
    fn a_probe_reads_every_agent_and_only_another_account_or_model_revokes_the_permission() {
        let temp = Temp::new();
        let store = Store::open(&temp.0).unwrap();
        let db = &store.conn;
        machines::initialize(db).unwrap();
        let project = "c".repeat(64);
        machines::begin_pairing(db,"lab","linux.example","worker",22,machines::MachineTrust::Own,&key(),None,1).unwrap();
        let mut answer = json!({"rid":2,"ok":true,"result":{"machine":"lab","role":"agent","projects":[project],
            "linux":true,"arch":"x64","systemd_persistent":true,"memory_mib":8192,
            "tools":["aether-node","git","claude","gentle-shell"],"network":true,"spending":false,
            "agents":{"claude":{"session_alias":"work","version":"2.1.358 (Claude Code)","model":"opus[1m]"},
                "gentle-shell":{"session_alias":"work","version":"gentle-shell 5.5.0 pi 1.6.0","model":"claude-bridge/claude-opus-5-6"}},
            "state_id":"a".repeat(64),"boot_id":"b".repeat(64),"now_ms":2}});
        let probe = |answer: &Value| {
            let state = observation::parse(&answer["result"]).unwrap();
            let facts = parse_probe(answer,2,"lab",&key(),&state,2)?;
            machines::record_verified_probe(db,"lab",&facts,&remote_agents(&answer["result"])?,None,2)
        };
        for bad in [json!({}), json!([]), json!({"claude":{"session_alias":"work","version":"1","model":"a b"}}),
            json!({"claude":{"session_alias":"work","version":"1"}}), json!({"codex":{"session_alias":"work","version":"1","model":"m"}})] {
            let mut wrong = answer.clone();
            wrong["result"]["agents"] = bad.clone();
            assert!(probe(&wrong).is_err(), "{bad}");
        }
        probe(&answer).unwrap();
        assert_eq!(machines::agents(db,"lab").unwrap().into_keys().collect::<Vec<_>>(), ["claude","gentle-shell"]);
        let text = detail(&store,"lab",9).unwrap();
        assert!(text.contains("Claude · sesión work · modelo opus[1m]") && text.contains("Gentle Shell"), "{text}");
        machines::set_grant(db,"lab",&project,machines::Role::Agent,true,0,3).unwrap();
        let granted = || machines::get_grant(db,"lab",&project).unwrap().agent;

        answer["result"]["agents"]["claude"]["version"] = json!("2.1.360 (Claude Code)");
        probe(&answer).unwrap();
        assert!(granted(), "a program that updated itself is the same account");
        let whole = answer.clone();
        answer["result"]["agents"].as_object_mut().unwrap().remove("claude");
        probe(&answer).unwrap();
        assert!(granted());
        assert_eq!(machines::agents(db,"lab").unwrap().into_keys().collect::<Vec<_>>(), ["gentle-shell"]);
        assert!(machines::known_agents(db,"lab",false).unwrap().contains_key("claude"));
        // It comes back with another model: whoever allowed the first one did not allow this.
        let mut other = whole;
        other["result"]["agents"]["claude"]["model"] = json!("haiku");
        probe(&other).unwrap();
        assert!(!granted());
    }

    #[test]
    fn a_registry_that_only_knew_codex_keeps_its_agent() {
        let temp = Temp::new();
        let store = Store::open(&temp.0).unwrap();
        let db = &store.conn;
        machines::initialize(db).unwrap();
        machines::begin_pairing(db,"lab","linux.example","worker",22,machines::MachineTrust::Own,&key(),None,1).unwrap();
        db.execute_batch("DROP TABLE compute_machine_agents;
            INSERT INTO compute_machine_agent_profiles VALUES('lab','work','pinned','codex-cli 1.2');").unwrap();
        let before = machines::agents(db,"lab").unwrap();
        assert_eq!(before["codex"].model, "pinned");
        machines::initialize(db).unwrap();
        machines::initialize(db).unwrap();
        assert_eq!(machines::agents(db,"lab").unwrap(), before);
    }

    #[test]
    fn only_confirmed_probe_reaches_fake_transport_and_probe_never_grants_acl() {
        let temp=Temp::new(); let mut store=Store::open(&temp.0).unwrap(); machines::initialize(&store.conn).unwrap();
        let id="lab"; let host="linux.example"; let user="builder"; let port=2222; let key=key();
        let path=temp.0.join("identity with spaces").to_string_lossy().into_owned();
        machines::begin_pairing(&store.conn,id,host,user,port,machines::MachineTrust::Own,&key,Some(&path),1).unwrap();
        let calls=Cell::new(0);
        let boot_id = Cell::new("b");
        let transport=|_:&Path,machine:&machines::Machine,body:&Value| {
            calls.set(calls.get()+1); let rid=body["rid"].as_u64().unwrap();
            assert!(body.get("sent_ms").is_none());
            if body["op"]=="hello" { Ok(json!({"rid":rid,"ok":true,"result":{"use":1,"min":1,"max":1,"machine":machine.id,"caps":["hello","probe"],"state_id":"a".repeat(64),"boot_id":boot_id.get().repeat(64),"now_ms":10}})) }
            else {
                assert!(machine.state_id.as_ref().is_some_and(|state| state == &"a".repeat(64)));
                Ok(json!({"rid":rid,"ok":true,"result":{"machine":machine.id,"role":"build","projects":["a".repeat(64)],
                "linux":true,"arch":"x64","systemd_persistent":true,"memory_mib":16384,"tools":["cargo"],"network":false,"spending":false,
                "state_id":"a".repeat(64),"boot_id":boot_id.get().repeat(64),"now_ms":10}}))
            }
        };
        let preview=command_with_transport(&mut store,Some(&"a".repeat(64)),"probar lab",10,&transport).unwrap();
        assert!(preview.contains("No se conectó")); assert_eq!(calls.get(),0);
        let confirmed=format!("probar lab confirmar {user} {host} {port} {} \"{path}\"",machines::get(&store.conn,id).unwrap().unwrap().fingerprint);
        let rejected = command_with_transport(&mut store, Some(&"a".repeat(64)), &confirmed, 10,
            &|_, _, body| {
                assert_eq!(body["op"], "hello");
                Ok(json!({"rid":body["rid"],"ok":false,"error":{"code":"denied","reason":"other_registry"}}))
            }).unwrap_err();
        assert!(rejected.contains("otro registro"));
        assert_eq!(machines::role(&store.conn, id).unwrap(), None);
        let clock_denied = command_with_transport(&mut store, Some(&"a".repeat(64)), &confirmed, 10,
            &|_, _, body| Ok(json!({"rid":body["rid"],"ok":false,"error":{"code":"denied","reason":"clock_doubtful"}})))
            .unwrap_err();
        assert!(clock_denied.contains("denied/clock_doubtful"));
        let result=command_with_transport(&mut store,Some(&"a".repeat(64)),&confirmed,10,&transport).unwrap();
        assert_eq!(calls.get(),2); assert!(result.contains("No se concedieron permisos"));
        assert_eq!(machines::role(&store.conn,id).unwrap(),Some(machines::Role::Build));
        assert!(machines::has_cap(&store.conn, id, "probe").unwrap());
        let project = "a".repeat(64);
        assert_eq!(machines::get_grant(&store.conn,id,&project).unwrap(),machines::ProjectGrant::default());
        boot_id.set("c");
        let rebooted = command_with_transport(&mut store, Some(&project), &confirmed, 10, &transport).unwrap();
        assert!(rebooted.contains("arranque cambió"));
        store.conn.execute("UPDATE compute_machine_observations SET state_id=?1 WHERE machine_id=?2", rusqlite::params!["d".repeat(64), id]).unwrap();
        let calls_before_drift = calls.get();
        let drift = command_with_transport(&mut store, Some(&project), &confirmed, 10, &transport).unwrap_err();
        assert!(drift.contains("denied/state_changed"));
        assert_eq!(calls.get(), calls_before_drift + 1, "state drift must stop before probe");
        let preview = command(&mut store, Some(&project), "permiso lab build conceder",11).unwrap();
        let confirmation = preview.split_once("/equipos ").unwrap().1;
        command(&mut store, Some(&project), confirmation,12).unwrap();
        assert!(command(&mut store, Some(&project), confirmation,13).is_err());
        assert_eq!(machines::get_grant(&store.conn,id,&project).unwrap().revision, 1);
    }

    #[test]
    fn machine_job_matching_is_exact_and_does_not_block_other_destinations() {
        assert!(targets_machine("lab-1",&json!({}),"lab-1"));
        assert!(targets_machine("github",&json!({"machine_id":"lab-1"}),"lab-1"));
        assert!(!targets_machine("github",&json!({}),"lab-1"));
        assert!(!targets_machine("lab-10",&json!({}),"lab-1"));
    }
}

mod setup;
mod observation;

use super::{machines,ssh,store::{Phase,Store}};
use aether_run::agent::{profile_name,PROFILE_CODEX};
use serde_json::{json,Value};
use std::path::Path;
mod removal;

fn parse_words(input:&str)->Result<Vec<String>,String>{
    let (mut out, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);
    for c in input.chars() {
        // Backslashes are ordinary Windows path separators, not shell escapes.
        if let Some(q) = quote {
            if c == q { quote = None; } else { word.push(c); }
            started = true;
            continue;
        }
        if c == '\'' || c == '"' {
            quote = Some(c);
            started = true;
        } else if c.is_whitespace() {
            if started { out.push(std::mem::take(&mut word)); started = false; }
        } else {
            word.push(c);
            started = true;
        }
    }
    if quote.is_some() { return Err("Comillas sin cerrar.".into()); }
    if started { out.push(word); }
    Ok(out)
}
fn role(s:&str)->Result<machines::Role,String>{match s{"build"=>Ok(machines::Role::Build),"agent"=>Ok(machines::Role::Agent),_=>Err("Rol inválido; usa build o agent.".into())}}
fn trust(s:&str)->Result<machines::MachineTrust,String>{match s{"own"=>Ok(machines::MachineTrust::Own),"google"=>Ok(machines::MachineTrust::Google),_=>Err("Origen inválido; usa own o google.".into())}}
fn endpoint(m:&machines::Machine)->String{format!("{}@{}:{}",m.user,m.host,m.port)}
fn project_ok(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn targets_machine(destination:&str,route:&Value,id:&str)->bool{destination==id||["machine","machine_id","machineId"].iter().any(|k|route.get(*k).and_then(Value::as_str)==Some(id))}
fn response_result(v: &Value, rid: u64) -> Result<&Value, String> {
    if v.get("rid").and_then(Value::as_u64) != Some(rid) {
        return Err("rid inesperado; resultado desconocido, no repetir automáticamente.".into());
    }
    if let Some((reason, explanation)) = super::controller::denial(v) {
        return Err(format!("denied/{reason}: {explanation}"));
    }
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err("El nodo rechazó la solicitud. Comprueba su versión y la política del proyecto.".into());
    }
    v.get("result").ok_or_else(|| "Respuesta sin result.".into())
}
pub(super) fn check_hello(v: &Value, rid: u64, id: &str) -> Result<observation::StateEvidence, String> {
    let r = response_result(v, rid)?;
    if r.get("machine").and_then(Value::as_str) != Some(id)
        || r.get("use").and_then(Value::as_u64) != Some(1)
        || r.get("min").and_then(Value::as_u64) != Some(1)
        || r.get("max").and_then(Value::as_u64) != Some(1)
    { return Err("Contrato hello v1 incompatible.".into()); }
    let caps = r.get("caps").and_then(Value::as_array).ok_or("hello sin caps")?;
    if !caps.iter().any(|x| x.as_str() == Some("hello")) || !caps.iter().any(|x| x.as_str() == Some("probe")) {
        return Err("El nodo no anuncia hello y probe.".into());
    }
    observation::parse(r)
}
fn agent_profile(r: &Value, name: &str, version: &str) -> Result<machines::AgentProfile,String> {
    let label = |field: &str, extra: &[u8]| r[field].as_str().filter(|s| {
        !s.trim().is_empty() && s.len() <= 128
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-+".contains(&c) || extra.contains(&c))
    }).map(str::to_owned).ok_or_else(|| format!("Campo no válido del perfil {name}: {field}."));
    Ok(machines::AgentProfile {
        session_alias:label("session_alias",b"")?,
        codex_version:label(version,b" ()")?,
        // Gentle Shell names the provider too, and Claude the context size.
        model:label("model",b"/:[]")?,
    })
}

/// Codex comes in the fields of the first protocol, the only ones an older node
/// sends. The others come in `agents`; one this Aether does not know is left out.
fn remote_agents(r: &Value) -> Result<machines::Agents,String> {
    let mut found = machines::Agents::new();
    if ["codex_version","session_alias","model"].iter().any(|field| r.get(*field).is_some()) {
        found.insert(PROFILE_CODEX.into(), agent_profile(r,"Codex","codex_version")?);
    }
    if let Some(others) = r.get("agents") {
        let others = others.as_object().ok_or("El equipo describió mal sus agentes.")?;
        for (id, value) in others {
            let Some(name) = profile_name(id) else { continue };
            let info = agent_profile(value,name,"version")?;
            if id == PROFILE_CODEX && found.get(id) != Some(&info) {
                return Err("El equipo describió Codex de dos formas distintas.".into());
            }
            found.insert(id.clone(), info);
        }
    }
    if found.is_empty() { return Err("El equipo no confirmó ningún agente. Revisa que estén instalados y en su política.".into()); }
    Ok(found)
}

fn parse_probe(
    v: &Value,
    rid: u64,
    id: &str,
    key: &str,
    expected_state: &observation::StateEvidence,
    sent_ms: u64,
) -> Result<machines::Probe, String> {
    let r = response_result(v, rid)?;
    if r.get("machine").and_then(Value::as_str) != Some(id) { return Err("Alias remoto distinto.".into()); }
    let state = observation::parse(r)?;
    if !observation::clock_ok(state.now_ms, sent_ms) {
        return Err("denied/clock_doubtful: el reloj remoto quedó fuera de la tolerancia.".into());
    }
    if state.state_id != expected_state.state_id {
        return Err("denied/state_changed: hello y probe no describen el mismo estado persistente.".into());
    }
    let role = r.get("role").and_then(Value::as_str).and_then(|s| match s {
        "build" => Some(machines::Role::Build),
        "agent" => Some(machines::Role::Agent),
        _ => None,
    });
    if role.is_none() || r.get("network").and_then(Value::as_bool) != Some(role == Some(machines::Role::Agent))
        || r.get("spending").and_then(Value::as_bool) != Some(false) {
        return Err("El nodo declara rol, red o gasto incompatibles.".into());
    }
    let projects = r.get("projects").and_then(Value::as_array).ok_or("probe sin proyectos")?
        .iter().map(|v| v.as_str().filter(|s| project_ok(s)).map(str::to_owned)
            .ok_or_else(|| "Proyecto remoto inválido.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let tools = r.get("tools").and_then(Value::as_array).ok_or("probe sin tools")?
        .iter().map(|v| v.as_str()
            .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-+.".contains(&b)))
            .map(str::to_owned).ok_or_else(|| "Herramienta inválida.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    if role == Some(machines::Role::Agent) {
        let agents = remote_agents(r)?;
        if !["git","aether-node"].into_iter().chain(agents.keys().map(String::as_str)).all(|required| tools.iter().any(|t| t == required)) {
            return Err("El equipo no confirmó Git, aether-node y sus agentes.".into());
        }
    }
    Ok(machines::Probe {
        host_key: key.into(), role, projects,
        linux: r.get("linux").and_then(Value::as_bool) == Some(true),
        x64: r.get("arch").and_then(Value::as_str) == Some("x64"),
        systemd_persistent: r.get("systemd_persistent").and_then(Value::as_bool) == Some(true),
        memory_mib: r.get("memory_mib").and_then(Value::as_u64).ok_or("Memoria inválida")?,
        tools,
        stops_ms: r.get("stops_ms").and_then(Value::as_u64).filter(|at| *at > state.now_ms),
        state_id: state.state_id,
        boot_id: state.boot_id,
    })
}
type Transport<'a>=dyn Fn(&Path,&machines::Machine,&Value)->Result<Value,String>+'a;
pub(super) fn command(store:&mut Store,project:Option<&str>,args:&str,now:u64)->Result<String,String>{
    command_with_transport(store,project,args,now,&ssh::request)
}
fn command_with_transport(store:&mut Store,project:Option<&str>,args:&str,now:u64,t:&Transport<'_>)->Result<String,String>{
    if store.writable().is_ok() { machines::initialize(&store.conn)?; }
    let w=parse_words(args)?;
    if w.is_empty() { return list(store,now); }
    if w.as_slice()==["ayuda"] || w.as_slice()==["help"] { return Ok(HELP.into()); }
    if w.len()==1 && machines::get(&store.conn,&w[0])?.is_some() { return detail(store,&w[0],now); }
    match w[0].as_str() {
        "agregar"=>add(store,&w,now),
        "listar"=>list(store,now),
        "ver"=>detail(store,w.get(1).ok_or("Falta alias")?,now),
        "probar"=>probe(store,&w,now,t),
        "preparar"=>setup::command(store,project,&w),
        "permiso"=>permission(store,project,&w,now),
        "pausar"|"reanudar"=>state_change(store,&w,now),
        "baja"=>removal::command(store,&w,now),
        "perdida"=>super::loss::command(store,project,&w,now),
        "pin"=>replace_pin(store,&w,now),
        _=>Err(format!("Comando desconocido. {HELP}")),
    }
}
fn transport_error(store:&Store,id:&str,revision:u64,now:u64,error:String)->String {
    if error.contains("host_key_rejected:") {
        let _=machines::block_pin(&store.conn,id,revision,now);
        "Huella rechazada. No conectes hasta comprobar la clave pública del servidor por otra vía.".into()
    } else {
        format!("Resultado remoto desconocido; no repetir automáticamente. {error}")
    }
}
fn add(s:&mut Store,w:&[String],now:u64)->Result<String,String>{
    if w.len()!=9 { return Err(format!("Uso: {HELP}")); }
    s.writable()?;
    machines::initialize(&s.conn)?;
    let port=w[4].parse().map_err(|_|"Puerto inválido")?;
    if !machines::identity_ok(&w[8]) { return Err("Ruta de identidad absoluta insegura; nunca se lee aquí.".into()); }
    let (pin,fp)=machines::parse_pin(&format!("{} {}",w[6],w[7]))?;
    let m=machines::begin_pairing(&s.conn,&w[1],&w[3],&w[2],port,trust(&w[5])?,&pin,Some(&w[8]),now)?;
    Ok(format!("Registro local {} ({}), pin {fp}. No se conectó ni concedió permisos. Antes de probar, usa /equipos preparar {} build o agent para revisar la clave restringida.",m.id,endpoint(&m),m.id))
}
/// What this PC knows without asking anybody. `/nube` asks.
const LOCAL: &str = "Lo último que se supo, sin preguntar a nadie; /nube pregunta ahora si están encendidas y cuánto usan";

fn list(s: &Store, now: u64) -> Result<String, String> {
    let machines = machines::list(&s.conn)?;
    if machines.is_empty() {
        return Ok("No hay máquinas Linux registradas. Usa /equipos agregar; no habrá conexión.".into());
    }
    let account = |machine: &machines::Machine| -> Result<String, String> {
        let role = machines::role(&s.conn, &machine.id)?
            .map(|role| format!("/{role:?}"))
            .unwrap_or_default();
        Ok(format!("- {} {} {:?}{} · {} · {}", machine.id, endpoint(machine), machine.trust, role, machine.state, machine.fingerprint))
    };
    let (gone, here): (Vec<_>, Vec<_>) = machines.into_iter().partition(|m| m.state == "removed");
    let mut lines = vec![format!("{LOCAL} (coste externo no consultado):")];
    for sheet in super::vitals::last(s, &here, now) {
        lines.extend(sheet.lines);
        for machine in sheet.accounts { lines.push(account(machine)?); }
    }
    for machine in &gone { lines.push(account(machine)?); }
    Ok(lines.join("\n"))
}

fn described(agents: &machines::Agents) -> impl Iterator<Item = String> + '_ {
    agents.iter().map(|(profile, info)| info.describe(profile))
}

fn detail(s: &Store, id: &str, now: u64) -> Result<String, String> {
    let machine = machines::get(&s.conn, id)?.ok_or("Máquina no encontrada")?;
    let role = machines::role(&s.conn, id)?
        .map(|role| format!("{role:?}"))
        .unwrap_or_else(|| "sin rol verificado".into());
    let role = std::iter::once(role).chain(described(&machines::agents(&s.conn,id)?)).collect::<Vec<_>>().join(" · ");
    let projects = machines::projects(&s.conn, id)?.join(", ");
    let grants = machines::grants(&s.conn, id)?.into_iter()
        .map(|(project, grant)| format!("{project}: build={}, agent={}", grant.build, grant.agent))
        .collect::<Vec<_>>().join("; ");
    let known: String = super::vitals::last(s, std::slice::from_ref(&machine), now).into_iter()
        .flat_map(|sheet| sheet.lines).map(|line| line + "\n").collect();
    Ok(format!(
        "{LOCAL}:\n{known}{} {} · {:?} · {} · rol {} · Linux={} x64={} systemd={} RAM={} MiB · tools={:?}\nProyectos remotos declarados: {}\nACL local (deny por omisión): {}\nCoste: no consultado; la VM permanece en la cuenta del usuario.",
        machine.id, endpoint(&machine), machine.trust, machine.state, role,
        machine.linux.unwrap_or(false), machine.x64.unwrap_or(false),
        machine.systemd_persistent.unwrap_or(false), machine.memory_mib.unwrap_or(0),
        machine.tools, projects, grants,
    ))
}
fn probe(s:&mut Store,w:&[String],now:u64,t:&Transport<'_>)->Result<String,String>{
    if w.len() == 2 {
        let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
        return Ok(format!(
            "No se conectó. Podría enviar hello y probe a {} como {} con pin {}. Sin concesión ACL. Confirma: /equipos probar {} confirmar {} {} {} {} \"{}\"",
            endpoint(&machine), machine.user, machine.fingerprint, machine.id,
            machine.user, machine.host, machine.port, machine.fingerprint,
            machine.identity_file.as_deref().unwrap_or("<sin identidad>"),
        ));
    }
    if w.len() != 8 || w[2] != "confirmar" {
        return Err("Confirmación inválida; se requiere alias, usuario, host, puerto, huella e identidad exactos.".into());
    }
    s.writable()?;
    let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
    if w[3] != machine.user || w[4] != machine.host || w[5] != machine.port.to_string()
        || w[6] != machine.fingerprint || machine.identity_file.as_deref() != Some(w[7].as_str())
    {
        return Err("Confirmación no coincide exactamente con cuenta, endpoint, pin o referencia de identidad.".into());
    }
    if !matches!(machine.state.as_str(), "pairing" | "active") {
        return Err("Máquina pausada/bloqueada/removida: probe no permitido.".into());
    }
    let Checked { machine: updated, facts, agents, .. } = check(s, &machine, now, t)?;
    let stops = facts.stops_ms.map(|at| format!(" Se apaga sola a las {}.", s.clock(at))).unwrap_or_default();
    let label: String = described(&agents).map(|text| format!(" {text}.")).collect();
    let reboot = machine.boot_id.as_deref().filter(|previous| *previous != facts.boot_id)
        .map(|_| " El identificador de arranque cambió desde la prueba anterior; la identidad persistente coincide.")
        .unwrap_or("");
    Ok(format!(
        "Probe correcto: {} estado={} rol={} Linux={} x64={} systemd={} RAM={} MiB tools={:?}.{label}{reboot}{stops} No se concedieron permisos; cada proyecto requiere autorización explícita.",
        updated.id, updated.state, facts.role.map(|role| format!("{role:?}")).unwrap_or_else(|| "desconocido".into()),
        facts.linux, facts.x64, facts.systemd_persistent, facts.memory_mib, facts.tools,
    ))
}

#[derive(Clone)]
pub(super) struct Checked {
    pub machine: machines::Machine,
    pub facts: machines::Probe,
    pub agents: machines::Agents,
    /// The machine runs a program that this Aether did not make.
    pub outdated: bool,
    /// What that program can do, whatever its version.
    pub caps: Vec<String>,
}

fn caps(hello: &Value) -> Vec<String> {
    hello["result"]["caps"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Whether the machine answers. It records nothing, so it can be asked in the middle of an upload.
pub(super) fn answers(dir: &Path, machine: &machines::Machine, t: &Transport<'_>) -> Result<bool, String> {
    let hello = t(dir, machine, &json!({"op":"hello","v":1,"rid":1}))?;
    let state = check_hello(&hello, 1, &machine.id)?;
    Ok(machine.boot_id.as_ref() == Some(&state.boot_id))
}

/// Ask a machine who it is and what it can do, and record the answer. It never grants anything.
pub(super) fn check(s: &Store, machine: &machines::Machine, now: u64, t: &Transport<'_>) -> Result<Checked, String> {
    let started = std::time::Instant::now();
    let hello = t(&s.dir, machine, &json!({"op":"hello","v":1,"rid":1}))
        .map_err(|error| transport_error(s, &machine.id, machine.revision, now, error))?;
    let hello_state = check_hello(&hello, 1, &machine.id)?;
    if !observation::clock_ok(hello_state.now_ms, now) {
        return Err("denied/clock_doubtful: el reloj remoto quedó fuera de la tolerancia.".into());
    }
    if machine.state_id.as_deref().is_some_and(|pinned| pinned != hello_state.state_id) {
        return Err("denied/state_changed: cambió el directorio de estado remoto; vuelve a revisar la identidad fuera de banda.".into());
    }
    let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if !observation::latency_ok(elapsed) {
        return Err("denied/clock_doubtful: hello tardó más que el límite de prueba.".into());
    }
    let probe_sent_ms = now.checked_add(elapsed).ok_or("Reloj de envío inválido.")?;
    let mut probe_machine = machine.clone();
    probe_machine.state_id = Some(hello_state.state_id.clone());
    let answer = t(&s.dir, &probe_machine, &json!({"op":"probe","v":1,"rid":2}))
        .map_err(|error| transport_error(s, &machine.id, machine.revision, now, error))?;
    if !observation::latency_ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)) {
        return Err("denied/clock_doubtful: hello y probe excedieron el límite de latencia.".into());
    }
    let facts = parse_probe(&answer, 2, &machine.id, &machine.pinned_host_key, &hello_state, probe_sent_ms)?;
    let agents = if facts.role == Some(machines::Role::Agent) { remote_agents(&answer["result"])? } else { machines::Agents::new() };
    let hello_caps = caps(&hello);
    let updated = machines::record_verified_probe(&s.conn,&machine.id,&facts,&agents,Some(machine.revision),now)?;
    machines::record_caps(&s.conn, &machine.id, &hello_caps)?;
    let outdated = answer["result"]["source"].as_str() != Some(super::vm::node_source().as_str());
    Ok(Checked { machine: updated, facts, agents, outdated, caps: hello_caps })
}
fn permission(s:&mut Store,project:Option<&str>,w:&[String],now:u64)->Result<String,String>{
    if w.len() == 4 {
        let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
        let project_id = project.ok_or("No hay proyecto activo para autorizar.")?;
        if !project_ok(project_id) { return Err("Proyecto actual inválido.".into()); }
        let profile = if role(&w[2])? == machines::Role::Agent && w[3] == "conceder" {
            let agents = machines::agents(&s.conn,&machine.id)?;
            if agents.is_empty() { return Err("Prueba la cuenta de agente antes de conceder acceso.".into()); }
            format!(" Equipo de confianza: {}. Usa otra cuenta del sistema para compilar.",described(&agents).collect::<Vec<_>>().join("; "))
        } else { String::new() };
        if !matches!(w[3].as_str(), "conceder" | "revocar") { return Err("Usa conceder o revocar.".into()); }
        let acl = machines::get_grant(&s.conn, &machine.id, project_id)?;
        return Ok(format!(
            "Sin cambio. Revisa {} pin {} proyecto {}.{profile} Confirma exactamente: /equipos permiso {} {} {} confirmar {} {} {} {} {} {} {}",
            endpoint(&machine), machine.fingerprint, project_id, w[1], w[2], w[3],
            machine.user, machine.host, machine.port, machine.fingerprint, project_id, machine.revision, acl.revision,
        ));
    }
    if w.len() != 12 || w[4] != "confirmar" { return Err("Confirmación permiso inválida.".into()); }
    s.writable()?;
    let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
    let requested_role = role(&w[2])?;
    let allowed = match w[3].as_str() {
        "conceder" => true,
        "revocar" => false,
        _ => return Err("Usa conceder o revocar.".into()),
    };
    let project_id = project.ok_or("No hay proyecto activo para autorizar.")?;
    if !project_ok(project_id) || w[9] != project_id || w[5] != machine.user
        || w[6] != machine.host || w[7] != machine.port.to_string() || w[8] != machine.fingerprint
    {
        return Err("Confirmación no coincide con proyecto activo, cuenta, endpoint o pin.".into());
    }
    if allowed && ((requested_role == machines::Role::Agent && machines::agents(&s.conn,&machine.id)?.is_empty())
        || !machines::projects(&s.conn, &machine.id)?.iter().any(|id| id == project_id)
        || machines::role(&s.conn, &machine.id)? != Some(requested_role))
    {
        return Err("El probe no verificó este proyecto o rol; no se concede.".into());
    }
    let machine_revision = w[10].parse().map_err(|_| "Revisión de equipo no válida")?;
    let acl_revision = w[11].parse().map_err(|_| "Revisión de permiso no válida")?;
    let revision = machines::update_grant(&s.conn, &machine.id, project_id, requested_role,
        allowed, acl_revision, Some(machine_revision), now)?;
    Ok(format!(
        "Permiso {} para {} en proyecto {} (ACL rev {}).",
        if allowed { "concedido" } else { "revocado" }, w[2], project_id, revision,
    ))
}
fn state_change(s: &mut Store, w: &[String], now: u64) -> Result<String, String> {
    if w.len() == 2 {
        let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
        return Ok(format!("Sin cambio. Confirma escribiendo: {} {} confirmar {} {}", w[0], machine.id, machine.revision, machine.fingerprint));
    }
    if w.len() != 5 || w[2] != "confirmar" { return Err("Confirmación de estado inválida.".into()); }
    s.writable()?;
    let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
    if w[3] != machine.revision.to_string() || w[4] != machine.fingerprint {
        return Err("Revisión o huella obsoleta.".into());
    }
    let updated = if w[0] == "pausar" {
        machines::pause(&s.conn, &machine.id, machine.revision, now)?
    } else {
        machines::resume(&s.conn, &machine.id, machine.revision, now)?
    };
    Ok(format!("Estado local: {} (rev {}). No se detuvo ni inició una VM externa.", updated.state, updated.revision))
}
fn replace_pin(s: &mut Store, w: &[String], now: u64) -> Result<String, String> {
    if w.len() != 8 || w[2] != "ssh-ed25519" || w[4] != "confirmar" {
        return Err("Uso: pin <alias> ssh-ed25519 <base64> confirmar <revisión> <huella-anterior> <huella-nueva>".into());
    }
    s.writable()?;
    let machine = machines::get(&s.conn, &w[1])?.ok_or("Máquina no encontrada")?;
    let pin = format!("{} {}", w[2], w[3]);
    let (_, new_fingerprint) = machines::parse_pin(&pin)?;
    if w[5] != machine.revision.to_string() || w[6] != machine.fingerprint || w[7] != new_fingerprint {
        return Err("Revisión/huella confirmada no coincide con el nuevo pin.".into());
    }
    machines::confirm_new_pin(&s.conn, &machine.id, machine.revision, &pin, now)?;
    Ok(format!("Nuevo pin guardado localmente ({new_fingerprint}); permisos revocados. Repite la comprobación de identidad antes de otorgar permisos. No se conectó."))
}

const HELP:&str="/equipos | instalador [nuevo] | conectar <línea del instalador> | proyecto | instantanea [crear <huella>] | enviar ayuda | ver <alias> | agregar <alias> <usuario> <host> <puerto> <own|google> ssh-ed25519 <base64> <\"ruta absoluta de identidad\"> | probar <alias> [confirmar <usuario> <host> <puerto> <huella> <\"ruta\">] | preparar <alias> <build|agent> | permiso <alias> <build|agent> <conceder|revocar> [confirmar <usuario> <host> <puerto> <huella> <proyecto> <rev-equipo> <rev-permiso>] | pausar|reanudar <alias> [confirmar <revisión> <huella>] | perdida <alias> <id completo> | baja <alias> [confirmar <revisión> <huella>] | pin <alias> ssh-ed25519 <base64> confirmar <revisión> <huella-anterior> <huella-nueva>";
