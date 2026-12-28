//! Actions may accept a dispatch even when the client saw no response. Find
//! the one original attempt; no operation in this module dispatches a run.
use super::*;

const FIND: &str = "no se pudo identificar un único intento de GitHub; vuelve a consultar, no lo lances otra vez";
const FIELDS: &str = "{id,path,workflow_id,repo:.repository.id,actor:.actor.id,head_branch,head_sha,event,run_attempt,display_title,status,conclusion}";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::aether::compute) enum Remote {
    Queued,
    Running,
    Success,
    Cancelled,
    Failure,
}

impl Remote {
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        match (value["status"].as_str(), value["conclusion"].as_str()) {
            (Some("queued" | "requested" | "pending" | "waiting"), None) => Ok(Self::Queued),
            (Some("in_progress"), None) => Ok(Self::Running),
            (Some("completed"), Some("success")) => Ok(Self::Success),
            (Some("completed"), Some("cancelled")) => Ok(Self::Cancelled),
            (Some("completed"), Some("failure" | "timed_out" | "action_required" | "stale" |
                "startup_failure" | "neutral" | "skipped")) => Ok(Self::Failure),
            _ => Err(MISMATCH.into()),
        }
    }

    pub(in crate::aether::compute) fn complete(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

pub(in crate::aether::compute) fn run_title(record: &Record) -> String {
    format!("Aether Compute {}.1 {}", record.id(), record.plan.run.source_sha)
}

impl Client<'_> {
    fn find(&self, account: &Account, title: &str) -> Result<Value, String> {
        let title = serde_json::to_string(title).map_err(|_| FIND)?;
        let jq = format!("{{total:.total_count,count:(.workflow_runs|length),rows:[.workflow_runs[]|select(.display_title=={title})|{FIELDS}]}}");
        let mut result = None;
        let mut total = None;
        for page in 1..=10 {
            let route = format!("actions/workflows/{}/runs?event=workflow_dispatch&head_sha={}&per_page=100&page={page}",
                account.workflow, self.src.control);
            let body = self.get(&route, &jq)?;
            let count = body["total"].as_u64().ok_or(FIND)?;
            let listed = body["count"].as_u64().ok_or(FIND)?;
            if total.is_some_and(|n| n != count) || count > 1000 || listed != count.saturating_sub((page - 1) * 100).min(100) {
                return Err(FIND.into());
            }
            total = Some(count);
            for item in body["rows"].as_array().ok_or(FIND)? {
                if result.replace(item.clone()).is_some() { return Err(FIND.into()); }
            }
            if count <= page * 100 { break; }
        }
        result.ok_or_else(|| FIND.into())
    }

    fn identify(&self, record: &Record, account: &Account) -> Result<(String, Remote), String> {
        if self.user(&account.login)? != account.user || self.repository(false)? != account.repo {
            return Err(ACCOUNT.into());
        }
        let title = run_title(record);
        let run = match record.handle.as_deref() {
            Some(id) => self.get(&format!("actions/runs/{}", positive(id)?), FIELDS)?,
            None => self.find(account, &title)?,
        };
        let id = number(&run, "id")?.to_string();
        if record.handle.as_ref().is_some_and(|bound| bound != &id)
            || run["display_title"] != title || run["event"] != "workflow_dispatch"
            || run["head_branch"] != self.src.default || run["head_sha"] != self.src.control
            || run["path"] != WORKFLOW_PATH || run["run_attempt"] != 1
            || run["workflow_id"] != account.workflow || run["repo"] != account.repo
            || run["actor"] != account.user {
            return Err(FIND.into());
        }
        Ok((id, Remote::read(&run)?))
    }
}

/// Re-read the persisted identity and reject stale views before using any account.
pub(super) fn resolve(
    runner: &dyn Runner, db: &mut Store, old: &Record, now: u64,
) -> Result<(Record, Remote), String> {
    db.writable()?;
    let fresh = db.lookup(&old.plan.run.project, old.id())?;
    if fresh.revision != old.revision || fresh.digest != old.digest || fresh.phase == Phase::Proposed {
        return Err(EXPIRED.into());
    }
    let src = source(&fresh)?;
    let account = Account::parse(fresh.account.as_deref().ok_or(ACCOUNT)?)?;
    let (id, state) = Client { runner, dir: &db.dir, src: &src }.identify(&fresh, &account)?;
    let bound = if fresh.handle.is_none() || matches!(fresh.phase, Phase::Offered | Phase::Uncertain) {
        db.observe(&fresh, Observation::Active(&id), now)?
    } else {
        fresh
    };
    Ok((bound, state))
}

pub(in crate::aether::compute) fn cancel(
    runner: &dyn Runner, db: &mut Store, old: &Record, challenge: &str, now: impl Fn() -> u64,
) -> Result<Record, String> {
    if old.challenge() != challenge || old.phase == Phase::Ended { return Err(EXPIRED.into()); }
    if old.phase == Phase::Proposed { return db.request_stop(old, now()); }
    let (record, state) = resolve(runner, db, old, now())?;
    if state.complete() { return Err("GitHub ya terminó; consulta o recoge los resultados".into()); }
    let account = Account::parse(record.account.as_deref().ok_or(ACCOUNT)?)?;
    let src = source(&record)?;
    let id = positive(record.handle.as_deref().ok_or(FIND)?)?;
    let intent = if record.stop_requested { record } else { db.request_stop(&record, now())? };
    let client = Client { runner, dir: &db.dir, src: &src };
    if client.user(&account.login)? != account.user { return Err(ACCOUNT.into()); }
    // Acknowledgement is not proof that the cancellation won the race.
    match client.api("POST", &format!("actions/runs/{id}/cancel"), &[]) {
        Ok(_) => Ok(intent),
        Err(_) => db.observe(&intent, Observation::Unknown, now()),
    }
}
