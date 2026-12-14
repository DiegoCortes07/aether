//! Cooperative machine-wide admission. Existing live slot files are authoritative:
//! a queue entry without a matching slot is waiting, never proof of execution.
use super::{
    acquire_for, default_dir, inspect_slot, is_pid_alive, owner_pid, unique_id, Admission, Guard,
    LockState, Options, WaitEvent, DEFAULT_CORRUPT_GRACE, DEFAULT_POLL_INTERVAL,
};
use crate::resources::{capacity, profile, sample, Profile, Sample};
use serde_json::{json, Value};
use std::{
    env, fs, io,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod cli;
pub use cli::command;

// Separate from normal build indexes; inherited markers still use the v2 lease protocol.
const LIGHT: usize = 1_000_000;
const MAX_WAIT_MS: u64 = 10_000;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.into())
}

fn publish(path: &Path, data: &Value) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", unique_id()));
    let result = fs::write(&tmp, data.to_string()).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn settings(dir: &Path) -> io::Result<Profile> {
    let data = match fs::read(dir.join("profile.json")) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return profile("Equilibrado", None).map_err(invalid)
        }
        Err(error) => return Err(error),
    };
    let (name, custom): (String, Option<[u64; 4]>) = serde_json::from_slice(&data)?;
    profile(&name, custom).map_err(invalid)
}

pub fn mark_activity() {
    let dir = default_dir();
    if dir.is_dir() {
        let _ = fs::write(dir.join("activity"), b"");
    }
}

fn display_name(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

pub(super) struct Job {
    project: String,
    agent: String,
    light: bool,
    replace: Option<String>,
}

impl Job {
    fn new(root: &Path, light: bool, replace: Option<&str>) -> io::Result<Self> {
        let agent = env::var("AETHER_AGENT_ID")
            .or_else(|_| env::var("AETHER_MISSION_ID"))
            .ok()
            .filter(|s| !s.trim().is_empty());
        let scope = if let Some(group) = replace {
            if !light || group.trim().is_empty() || group.len() > 64 || agent.is_none() {
                return Err(invalid(
                    "--replace requiere --light, AETHER_AGENT_ID y un grupo de 1–64 bytes",
                ));
            }
            // Never write the absolute project path or the command into a queue record.
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            (root.canonicalize()?, &agent, group).hash(&mut hash);
            Some(format!("{:016x}", hash.finish()))
        } else {
            None
        };
        Ok(Self {
            project: display_name(&root.file_name().unwrap_or_default().to_string_lossy()),
            agent: agent
                .map(|s| display_name(&s))
                .unwrap_or_else(|| format!("PID {}", std::process::id())),
            light,
            replace: scope,
        })
    }
}

pub fn heavy(
    options: &Options,
    root: &Path,
    event: &mut dyn FnMut(WaitEvent<'_>),
) -> io::Result<Guard> {
    acquire_for(options, Some(Job::new(root, false, None)?), event)
}

struct Row {
    record: Value,
    running: bool,
    path: PathBuf,
}

impl Row {
    fn light(&self) -> bool {
        self.record["kind"] == "light"
    }
    fn age(&self, at: u64) -> u64 {
        at.saturating_sub(self.record["at"].as_u64().unwrap_or(at))
    }

    fn public(&self, at: u64) -> Value {
        json!({"agent":self.record["agent"],"project":self.record["project"],"kind":self.record["kind"],
            "state":if self.running {"running"} else {"waiting"},"waitMs":self.age(at)})
    }
}

// Mutating scans run exclusively inside Admission. A status refresh never reaps a peer.
fn rows(dir: &Path, reap: bool, grace: Duration) -> io::Result<Vec<Row>> {
    let mut result: Vec<Row> = Vec::new();
    let mut slots = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with("request-") && name.ends_with(".json") {
            let raw = match fs::read(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                other => other?,
            };
            let Ok(record) = serde_json::from_slice::<Value>(&raw) else {
                continue;
            };
            if owner_pid(&record).is_some_and(is_pid_alive) {
                result.push(Row {
                    record,
                    running: false,
                    path,
                });
            } else if reap {
                let _ = fs::remove_file(path);
            }
        } else if let Some(index) = name
            .strip_prefix("slot-")
            .and_then(|s| s.strip_suffix(".lock"))
            .and_then(|s| s.parse::<usize>().ok())
        {
            slots.push((path, index));
        }
    }
    for (path, index) in slots {
        let LockState::Busy(holder) = inspect_slot(&path, grace) else {
            continue;
        };
        let data: Value = fs::read(&path)
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        if let Some(row) = result.iter_mut().find(|r| {
            data["lease"].is_string()
                && r.record["lease"] == data["lease"]
                && r.record["pid"] == data["pid"]
        }) {
            row.running = true;
            row.record["slot"] = json!(index);
        } else {
            // A legacy Rust/Node owner uses the same budget. Do not display its raw label.
            let agent = holder
                .map(|(id, _)| format!("PID {id}"))
                .unwrap_or_else(|| "—".into());
            result.push(Row {record:json!({"agent":agent,"project":"—","kind":if index >= LIGHT {"light"} else {"heavy"},
                "slot":index,"pid":data["pid"],"at":data["startedAt"].as_u64().unwrap_or_default().saturating_mul(1000)}),
                path,running:true});
        }
    }
    result.sort_by(|a, b| {
        a.record["at"]
            .as_u64()
            .cmp(&b.record["at"].as_u64())
            .then(a.path.cmp(&b.path))
    });
    Ok(result)
}

pub fn snapshot() -> io::Result<Value> {
    let dir = default_dir();
    let policy = settings(&dir)?;
    let exists = dir.is_dir();
    let system = sample(if exists {
        &dir
    } else {
        dir.ancestors().find(|p| p.is_dir()).unwrap_or(&dir)
    });
    let at = now();
    let queue = if exists {
        rows(&dir, false, DEFAULT_CORRUPT_GRACE)?
    } else {
        vec![]
    };
    Ok(json!({
        "profile":policy.name,"jobs":policy.jobs,"capacity":capacity(&policy, &system),
        "cpuReserve":policy.cpu,"ramReserveMb":policy.ram_mb,"diskReserveMb":policy.disk_mb,
        "cpu":system.cpu,"availableMb":system.available_mb,"diskFreeMb":system.disk_free_mb,
        "active":system.active,"queue":queue.iter().map(|row| row.public(at)).collect::<Vec<_>>(),
    }))
}

fn next<'a>(queue: &'a [Row], policy: &Profile, resources: &Sample, at: u64) -> Option<&'a Row> {
    let running = queue.iter().filter(|r| r.running).count();
    let heavy = queue.iter().filter(|r| r.running && !r.light()).count();
    if running >= capacity(policy, resources) {
        return None;
    }
    let boost = if resources.active == Some(true) {
        8_000
    } else {
        3_000
    };
    // An old eligible request wins outright. If all its heavy slots are busy,
    // allow useful light backfill until one becomes available.
    queue
        .iter()
        .filter(|r| {
            !r.running && (r.light() || heavy < r.record["slots"].as_u64().unwrap_or(1) as usize)
        })
        .min_by_key(|r| {
            let age = r.age(at);
            let score = age.saturating_add(if r.light() { boost } else { 0 });
            (
                age < MAX_WAIT_MS,
                std::cmp::Reverse(if age >= MAX_WAIT_MS { age } else { score }),
            )
        })
}

pub(super) struct Ticket {
    path: PathBuf,
    resources: Sample,
    sampled: Instant,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Ticket {
    pub(super) fn register(opts: &Options, lease: &str, job: Job) -> io::Result<Self> {
        let dir = &opts.dir;
        let path = dir.join(format!("request-{lease}.json"));
        // A single heavy lane needs no CPU probe before reporting its occupied
        // slot. The first job always fits, and an unknown sample admits no extras.
        let resources = if !job.light && opts.slots == 1 && dir.join("slot-0.lock").is_file() {
            Sample { cpu: None, available_mb: None, disk_free_mb: None, active: None }
        } else {
            sample(dir)
        };
        let gate = Admission::enter(dir, opts.poll_interval)?;
        let ticket = Self {
            path,
            resources,
            sampled: Instant::now(),
        };
        let result = (|| {
            let record = json!({"pid":std::process::id(),"lease":lease,"at":now(),"agent":job.agent,
                "project":job.project,"kind":if job.light {"light"} else {"heavy"},
                "replace":job.replace,"slots":opts.slots.max(1)});
            let older = if job.replace.is_some() {
                rows(dir, true, opts.corrupt_grace)?
            } else {
                vec![]
            };
            publish(&ticket.path, &record)?;
            for row in older {
                if !row.running && row.record["replace"] == record["replace"] {
                    // Only withdraw the matching opt-in ticket. Its owner observes
                    // the withdrawal under the same gate; never signal another PID.
                    fs::remove_file(row.path)?;
                }
            }
            Ok(ticket)
        })();
        gate.finish(result)
    }

    pub(super) fn refresh(&mut self) {
        if self.sampled.elapsed() >= Duration::from_secs(1) {
            self.resources = sample(self.path.parent().unwrap());
            self.sampled = Instant::now();
        }
    }

    pub(super) fn turn(
        &self,
        opts: &Options,
        holder: &mut Option<(u32, Option<String>)>,
    ) -> io::Result<Option<Range<usize>>> {
        let policy = settings(&opts.dir)?;
        let queue = rows(&opts.dir, true, opts.corrupt_grace)?;
        if !queue.iter().any(|r| r.path == self.path) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "verificación en espera sustituida",
            ));
        }
        if let Some((_, path)) = queue
            .iter()
            .filter(|r| r.running)
            .filter_map(|r| {
                r.record["slot"]
                    .as_u64()
                    .map(|slot| (slot, opts.dir.join(format!("slot-{slot}.lock"))))
            })
            .min_by_key(|(slot, _)| *slot)
        {
            if let LockState::Busy(owner) = inspect_slot(&path, opts.corrupt_grace) {
                *holder = owner;
            }
        }
        let Some(chosen) = next(&queue, &policy, &self.resources, now()) else {
            return Ok(None);
        };
        if chosen.path != self.path {
            return Ok(None);
        }
        Ok(Some(if chosen.light() {
            LIGHT..LIGHT + policy.jobs
        } else {
            0..opts.slots.max(1)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_backfills_but_never_jumps_an_aged_eligible_build() {
        let policy = profile("Equilibrado", None).unwrap();
        let mut sample = Sample {
            cpu: Some(1),
            available_mb: Some(32_000),
            disk_free_mb: Some(50_000),
            active: Some(false),
        };
        let mut queue = [
            Row {
                record: json!({"kind":"heavy","at":1,"slots":1}),
                running: false,
                path: "build".into(),
            },
            Row {
                record: json!({"kind":"light","at":2}),
                running: false,
                path: "test".into(),
            },
        ];
        assert!(next(&queue, &policy, &sample, 3).unwrap().light());
        assert!(!next(&queue, &policy, &sample, MAX_WAIT_MS + 1)
            .unwrap()
            .light());
        queue[0].running = true;
        assert!(next(&queue, &policy, &sample, MAX_WAIT_MS + 2)
            .unwrap()
            .light());
        sample.available_mb = Some(20);
        assert!(next(&queue, &policy, &sample, MAX_WAIT_MS + 2).is_none());
    }
}
