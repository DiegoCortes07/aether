//! Refreshes are read-only on GitHub. Only a separate confirmation fetches
//! bytes, always into a new private directory and never into the checkout.
use super::*;
use super::super::{
    download::{download, SPACE}, evidence::{compatible_glibc, CheckStatus, ExpectedIdentity, Platform, ValidatedEvidence, MAX_ARCHIVE_BYTES},
    store::Outcome,
};

#[cfg(test)]
mod tests;
mod progress;
use progress::Progress;

const PLATFORMS: [Platform; 2] = [Platform::WindowsX64, Platform::LinuxX64];
const ARCHIVE: &str = "el archivo no corresponde al intento aprobado o cambió desde la consulta anterior";
const WAIT: &str = "GitHub aún no permite identificar cada trabajo y su resultado con seguridad";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::aether::compute) struct Artifact {
    pub id: u64,
    pub digest: String,
    pub bytes: u64,
    pub expired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(in crate::aether::compute) struct Part {
    pub platform: Platform,
    pub job: Option<Remote>,
    #[serde(default, skip_serializing_if = "Progress::empty")]
    progress: Progress,
    pub artifact: Option<Artifact>,
    pub evidence: Option<ValidatedEvidence>,
}

impl Part {
    pub(in crate::aether::compute) fn step_summary(&self) -> String { self.progress.summary() }

    fn valid(&self) -> bool {
        self.job == Some(Remote::Success) && self.artifact.is_some() && self.evidence.as_ref().is_some_and(|e|
            e.platform == self.platform && e.suite == CheckStatus::Passed && e.build == CheckStatus::Passed
            && e.dependencies == CheckStatus::Passed && e.failures.is_empty()
            && (self.platform != Platform::LinuxX64 || compatible_glibc(&e.versions).is_some())
            && e.failed_tests_complete && e.failed_tests.as_ref().is_some_and(Vec::is_empty)
            && e.all_outputs_present && e.outputs.len() == 5 && e.missing_outputs.is_empty()
            && e.outputs.iter().all(|f| f.smoke == CheckStatus::Passed && f.tested_on == Some(self.platform)))
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(in crate::aether::compute) struct Report {
    pub state: Remote,
    pub prepare: Option<Remote>,
    pub parts: [Part; 2],
}

impl Report {
    pub(in crate::aether::compute) fn read(r: &Record) -> Result<Option<Self>, String> {
        let Some(data) = r.receipt.as_ref() else { return Ok(None) };
        let report: Self = serde_json::from_value(data.clone()).map_err(|_| MISMATCH)?;
        for (part, platform) in report.parts.iter().zip(PLATFORMS) {
            if part.platform != platform || part.evidence.as_ref().is_some_and(|e|
                e.run != r.id() || e.attempt != "1" || e.commit != r.plan.run.source_sha
                || e.platform != platform || part.artifact.is_none()) {
                return Err(ARCHIVE.into());
            }
        }
        Ok(Some(report))
    }

    pub(in crate::aether::compute) fn conclusion(&self) -> Option<Outcome> {
        if !self.state.complete() { return None; }
        if self.state == Remote::Cancelled { return Some(Outcome::Cancelled); }
        if self.parts.iter().any(|p| p.evidence.is_none() && p.artifact.as_ref().is_some_and(|a| !a.expired)) {
            return None;
        }
        if self.state == Remote::Failure || self.prepare == Some(Remote::Failure)
            || self.parts.iter().any(|p| p.job == Some(Remote::Failure)) {
            return Some(Outcome::Failed);
        }
        // Artifacts may lag the completed status. A missing one is not a
        // terminal result. Let the user query again or explicitly close it.
        if self.parts.iter().any(|p| p.artifact.is_none() || !p.job.is_some_and(Remote::complete))
            || !self.prepare.is_some_and(Remote::complete) { return None; }
        if self.prepare == Some(Remote::Success) && self.parts.iter().all(Part::valid) {
            Some(Outcome::Passed)
        } else { Some(Outcome::Incomplete) }
    }
}

fn rows(page: &Value) -> Result<&[Value], String> {
    let data = page["rows"].as_array().ok_or(WAIT)?;
    if page["total"].as_u64() != Some(data.len() as u64) || data.len() > 100 { return Err(WAIT.into()); }
    Ok(data)
}

fn unique<'a>(data: &'a Value, name: &str) -> Result<Option<&'a Value>, String> {
    let mut found = rows(data)?.iter().filter(|row| row["name"] == name);
    let first = found.next();
    if found.next().is_some() { return Err(WAIT.into()); }
    Ok(first)
}

fn artifact(
    files: &Value, name: &str, id: u64, repo: u64, control: &str, previous: Option<Artifact>,
) -> Result<Option<Artifact>, String> {
    let Some(file) = unique(files, name)? else {
        // Never download an ID that is no longer in this run's manifest.
        return Ok(previous.map(|a| Artifact { expired: true, ..a }));
    };
    if file["run"] != id || file["repo"] != repo || file["head"] != control { return Err(ARCHIVE.into()); }
    let digest = file["digest"].as_str().ok_or(ARCHIVE)?;
    if !digest.strip_prefix("sha256:").is_some_and(|s|
        s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
        return Err(ARCHIVE.into());
    }
    let new = Artifact { id: number(file,"id")?, digest: digest.into(), bytes: number(file,"bytes")?,
        expired: file["expired"].as_bool().ok_or(ARCHIVE)?,
        expires_ms: progress::expires_ms(&file["expires_at"]) };
    if previous.is_some_and(|old| old.id != new.id || old.bytes != new.bytes || old.digest != new.digest) {
        return Err(ARCHIVE.into());
    }
    Ok(Some(new))
}

impl Client<'_> {
    fn report(&self, r: &Record, state: Remote, account: &Account, id: u64) -> Result<Report, String> {
        let jobs = self.get(&format!("actions/runs/{id}/attempts/1/jobs?per_page=100"),
            "{total:.total_count,rows:[.jobs[]|{name,run_id,run_attempt,head_sha,status,conclusion,steps:[.steps[]?|{name,status,conclusion}]}]}")?;
        let files = self.get(&format!("actions/runs/{id}/artifacts?per_page=100"),
            "{total:.total_count,rows:[.artifacts[]|{name,id,bytes:.size_in_bytes,digest,expired,expires_at,repo:.workflow_run.repository_id,run:.workflow_run.id,head:.workflow_run.head_sha}]}")?;
        let job = |name: &str| -> Result<(Option<Remote>, Progress), String> {
            let Some(row) = unique(&jobs, name)? else { return Ok((None, Progress::default())) };
            if row["run_id"] != id || row["run_attempt"] != 1 || row["head_sha"] != self.src.control {
                return Err(WAIT.into());
            }
            Ok((Some(Remote::read(row)?), Progress::read(row)))
        };
        let mut report = Report::read(r)?.unwrap_or_else(|| Report {
            state, prepare: None, parts: PLATFORMS.map(|platform| Part {
                platform, job: None, progress: Progress::default(), artifact: None, evidence: None,
            }),
        });
        report.state = state;
        report.prepare = job("prepare")?.0;
        for part in &mut report.parts {
            let os = part.platform.id();
            (part.job, part.progress) = job(&format!("Validate {os} @ {}", r.plan.run.source_sha))?;
            part.artifact = artifact(&files, &format!("compute-{}-1-{os}",r.id()), id,
                account.repo, &self.src.control, part.artifact.take())?;
        }
        if let (Some(a), Some(b)) = (&report.parts[0].artifact, &report.parts[1].artifact) {
            if a.id == b.id { return Err(ARCHIVE.into()); }
        }
        Ok(report)
    }
}

#[derive(Clone, Copy)]
pub(in crate::aether::compute) enum Request<'a> {
    Status,
    Collect(&'a str, Option<Platform>),
}

pub(in crate::aether::compute) fn refresh(
    runner: &dyn Runner, store: &mut Store, old: &Record, request: Request<'_>, now: impl Fn() -> u64,
) -> Result<(Record, String), String> {
    refresh_with(runner, store, old, request, now, download)
}

/// Preserve completed platforms across windows without holding a SQLite
/// transaction over provider I/O. Cancellation must not wait on this guard.
fn collection_guard(store: &Store, record: &Record) -> Result<super::super::private::PrivateLock, String> {
    use super::super::private;
    store.writable()?;
    if record.phase == Phase::Proposed || record.digest.len() != 64
        || !record.digest.bytes().all(|b| b.is_ascii_hexdigit()) || !private::safe_dir(&store.dir) {
        return Err(EXPIRED.into());
    }
    let lock = store.dir.join(format!(".actions-{}.lock", record.digest));
    private::lock(&lock).map_err(|_| format!(
        "No se obtuvo acceso exclusivo. Comprueba si otra ventana está consultando o recogiendo resultados. Si no, revisa los permisos de la carpeta de Compute. Estado local: /compilar ver {}",
        record.id()))
}

fn refresh_with(
    runner: &dyn Runner, store: &mut Store, old: &Record, request: Request<'_>, now: impl Fn() -> u64,
    mut fetch: impl FnMut(&Path, &str, u64, &str, &ExpectedIdentity, Option<&Path>) -> Result<ValidatedEvidence, String>,
) -> Result<(Record, String), String> {
    match request {
        Request::Collect(challenge, _) if challenge != old.challenge() => return Err(EXPIRED.into()),
        Request::Status if old.phase == Phase::Ended => return Err("la ejecución ya está cerrada; usa ver".into()),
        _ => {}
    }
    let _guard = collection_guard(store, old)?;
    let (mut r, state) = resolve(runner, store, old, now())?;
    let account = Account::parse(r.account.as_deref().ok_or(ACCOUNT)?)?;
    let src = source(&r)?;
    let root = store.dir.clone();
    let client = Client { runner, dir: &root, src: &src };
    let id = positive(r.handle.as_deref().ok_or(MISMATCH)?)?;
    let mut report = client.report(&r, state, &account, id)?;
    let mut notes = Vec::new();
    let persist = |store: &mut Store, r: &Record, report: &Report, final_step: bool| {
        let data = serde_json::to_value(report).map_err(|_| MISMATCH.to_string())?;
        let obs = match report.conclusion().filter(|_| final_step) {
            Some(outcome) => Observation::Finished(outcome, &data),
            None => Observation::Progress(r.handle.as_deref().ok_or(MISMATCH)?, &data),
        };
        store.observe(r, obs, now())
    };
    if let Request::Collect(_, selection) = request {
        for index in 0..report.parts.len() {
            let part = &mut report.parts[index];
            let os = part.platform.id();
            if selection.is_some_and(|want| want != part.platform) { continue; }
            let Some(file) = &part.artifact else {
                notes.push(format!("{os}: aún no hay archivo disponible."));
                continue;
            };
            if file.expired || file.bytes > MAX_ARCHIVE_BYTES {
                notes.push(format!("{os}: archivo no disponible o mayor de 100 MiB."));
                continue;
            }
            if !part.job.is_some_and(Remote::complete) {
                notes.push(format!("{os}: espera a que se confirme el final del trabajo."));
                continue;
            }
            // For an artifact that arrived after closure the first retained
            // copy may be the only durable binding to its provider ID.
            let latest = copies::latest(store, &r, part)?;
            if client.user(&account.login)? != account.user { return Err(ACCOUNT.into()); }
            if selection.is_none() {
                let retained = latest.or_else(|| part.evidence.clone());
                if retained.as_ref().is_some_and(|evidence| retained_copy(store, &r, part, evidence)) {
                    notes.push(format!("{os}: copia local completa revalidada; se reutiliza sin descargar otra vez."));
                    continue;
                }
            }
            let want = ExpectedIdentity { run: r.id().into(), attempt:"1".into(), spec_sha:r.digest.clone(),
                commit:r.plan.run.source_sha.clone(), control_sha:src.control.clone(), platform:part.platform,
                provider_run_id:id.to_string(), provider_run_attempt:"1".into() };
            let path = root.join(format!("{}-{os}-{}", r.id().get(..12).ok_or(MISMATCH)?, uuid::Uuid::new_v4().simple()));
            match fetch(&root, &src.slug, file.id, &file.digest, &want, Some(&path)) {
                Ok(evidence) => {
                    notes.push(format!("{os}: {} archivos comprobados en {}", evidence.outputs.len(), path.display()));
                    if r.phase == Phase::Ended {
                        copies::remember(store,&r,part,&evidence).map_err(|_| format!(
                            "copia en {} sin registrar. El cierre no cambió; conserva esa carpeta y revisa el registro local", path.display()))?;
                        notes.push(format!("{os}: copia posterior al cierre; no cambia el veredicto."));
                    } else {
                        part.evidence = Some(evidence);
                        r = persist(store, &r, &report, false).map_err(|_| format!(
                            "no se pudo guardar el recibo; conserva los archivos en {} y vuelve a consultar", path.display()))?;
                    }
                }
                Err(reason) if reason == SPACE => {
                    let target = match part.platform {
                        Platform::WindowsX64 => "windows",
                        Platform::LinuxX64 => "linux",
                    };
                    notes.push(format!("{os}: {SPACE} Para recuperar solo esta plataforma: /compilar recoger {} {} {target}",
                        r.id(), r.challenge()));
                }
                Err(_) => notes.push(format!("{os}: no se pudo descargar o comprobar; no se certificó ninguna copia nueva.")),
            }
        }
    }
    if r.phase != Phase::Ended { r = persist(store, &r, &report, true)?; }
    Ok((r, notes.join("\n")))
}

fn retained_copy(store: &Store, record: &Record, part: &Part, evidence: &ValidatedEvidence) -> bool {
    if evidence.run != record.id() || evidence.attempt != "1" || evidence.platform != part.platform
        || evidence.commit != record.plan.run.source_sha || !evidence.all_outputs_present
        || !evidence.missing_outputs.is_empty() || evidence.outputs.len() != 5
        || part.artifact.is_none()
    {
        return false;
    }
    let Some(binding) = evidence.destination.as_deref() else { return false; };
    let Ok(folder) = copies::folder(store, record, part.platform, binding) else { return false; };
    super::super::local_files::complete_private_copy(&store.dir, &folder, part.platform, &evidence.outputs)
}

/// A provider that already finished may never return an artifact. Explicit
/// local closure releases the duplicate guard but can never manufacture a pass.
pub(in crate::aether::compute) fn close_incomplete(
    store: &mut Store, old: &Record, challenge: &str, now: u64,
) -> Result<Record, String> {
    if challenge != old.challenge() || !Report::read(old)?.is_some_and(|v| v.state.complete()) {
        return Err("primero confirma en GitHub que el trabajo terminó y revisa la huella".into());
    }
    let _guard = collection_guard(store, old)?;
    store.observe(old, Observation::Finished(Outcome::Incomplete, old.receipt.as_ref().ok_or(WAIT)?), now)
}
