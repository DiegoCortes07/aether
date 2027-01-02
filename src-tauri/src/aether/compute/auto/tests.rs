use super::*;
use crate::aether::{
    compute::{
        machines::{AgentProfile, Agents, MachineTrust, Probe},
        remote::tests::Temp,
        transfers, vm,
    },
    workspace::{pin_git_env, Runner, SystemRunner},
};
use aether_run::sha256;
use std::{collections::{BTreeMap, VecDeque}, fs, process::Command, sync::{Mutex, MutexGuard}};

const HOST: &str = "nube.invalid";
const MINUTES: u64 = 60_000;

type Account = (&'static str, &'static str, Role, &'static [(&'static str, &'static str)]);

/// Two accounts of one VM: every agent in the first one, builds in the second.
pub(super) const VM: &[Account] = &[
    ("nube", HOST, Role::Agent, &[("codex", "gpt"), ("claude", "opus"), ("agy", "gemini"), ("opencode", "openai/gpt-test"), ("gentle-shell", "sonnet")]),
    ("nube-compila", HOST, Role::Build, &[]),
];

/// A `RefCell` that a job can also reach from a thread of its own.
#[derive(Default)]
pub(super) struct Shared<T>(Mutex<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Self { Self(Mutex::new(value)) }
    pub fn borrow(&self) -> MutexGuard<'_, T> { self.0.lock().unwrap() }
    pub fn borrow_mut(&self) -> MutexGuard<'_, T> { self.0.lock().unwrap() }
    pub fn set(&self, value: T) { *self.0.lock().unwrap() = value; }
}
impl<T: Copy> Shared<T> { pub fn get(&self) -> T { *self.0.lock().unwrap() } }
impl<T: Default> Shared<T> { pub fn take(&self) -> T { std::mem::take(&mut *self.0.lock().unwrap()) } }

/// A VM that answers what its node would, with real Git repositories at both ends.
pub(super) struct Cloud {
    temp: Temp,
    pub pc: PathBuf,
    pub project: String,
    pub now: Shared<u64>,
    /// Operation and account of every message.
    pub seen: Shared<Vec<String>>,
    /// The body of every message about a copy of a workspace that is still in use.
    pub wire: Shared<Vec<Value>>,
    pub said: Shared<Vec<String>>,
    pub mirror: Shared<Vec<String>>,
    pub sent: Shared<Vec<String>>,
    /// What the machine says of its job from each moment on.
    pub states: Shared<Vec<(u64, &'static str)>>,
    /// Hosts and operations that get no answer.
    pub silent: Shared<Vec<&'static str>>,
    pub models: Shared<BTreeMap<&'static str, Vec<(&'static str, &'static str)>>>,
    pub caps: Shared<Vec<&'static str>>,
    pub closing: Shared<bool>,
    pub answer: Shared<&'static str>,
    pub answer_stderr: Shared<Option<&'static str>>,
    pub answer_signal: Shared<Option<&'static str>>,
    pub answer_error_kind: Shared<Option<&'static str>>,
    pub auth_providers: Shared<Vec<aether_run::auth::AuthProviderStatus>>,
    pub auth_polls: Shared<VecDeque<aether_run::auth::AuthPollResponse>>,
    pub auth_inputs: Shared<Vec<String>>,
    pub log: Shared<String>,
    /// The commit an agent left, its pack and how many files it changed.
    work: Shared<Option<(String, Vec<u8>, u64)>>,
    /// The hash of the last build it admitted: later messages about a build do not repeat it.
    admitted: Shared<Value>,
}

pub(super) fn git(root: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    pin_git_env(&mut cmd);
    let output = cmd.current_dir(root)
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ALLOW_PROTOCOL", "file").env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "user.name=Fixture", "-c", "user.email=test@invalid", "-c", "core.autocrlf=false"])
        .args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn pin(id: &str) -> String {
    let mut blob = 11u32.to_be_bytes().to_vec();
    blob.extend(b"ssh-ed25519");
    blob.extend(32u32.to_be_bytes());
    blob.extend(sha256(id.as_bytes()).bytes().take(32));
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

fn padded(bytes: &[u8]) -> String {
    let mut data = machines::b64_encode(bytes);
    while data.len() % 4 != 0 { data.push('='); }
    data
}

pub(super) fn lab(accounts: &[Account]) -> (Cloud, Store) {
    let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let pc = temp.0.join("app");
    fs::create_dir_all(&pc).unwrap();
    fs::create_dir(temp.0.join("data")).unwrap();
    git(&pc, &["init", "--quiet", "--template=", "--initial-branch=main"]);
    // As Git for Windows leaves it, and without a name to sign commits with.
    for (key, value) in [("core.autocrlf", "true"), ("user.name", ""), ("user.email", "")] { git(&pc, &["config", key, value]); }
    let mut db = Store::open(&temp.0.join("data")).unwrap();
    machines::initialize(&db.conn).unwrap();
    let project = db.project(&Checkout::new(&SystemRunner, &pc).project_key().unwrap()).unwrap();
    let cloud = Cloud {
        temp, pc, project, now: Shared::new(1000), seen: Default::default(), wire: Default::default(), said: Default::default(), mirror: Default::default(),
        sent: Default::default(), states: Shared::new(vec![(0, "running")]), silent: Default::default(), models: Default::default(),
        caps: Shared::new(vec!["hello", "probe", "sources", "agent_answer", "log"]), closing: Shared::new(false),
        answer: Shared::new("Listo."), answer_stderr: Default::default(), answer_signal: Default::default(),
        answer_error_kind: Default::default(), auth_providers: Default::default(), auth_polls: Default::default(),
        auth_inputs: Default::default(), log: Default::default(), work: Default::default(), admitted: Default::default(),
    };
    cloud.commit("README.md", "uno\n", "Primer commit");
    for account in accounts { cloud.register(&db, *account); }
    (cloud, db)
}

impl Cloud {
    fn register(&self, db: &Store, (id, host, role, agents): Account) {
        let key = db.dir.join(format!("{id}-key"));
        machines::begin_pairing(&db.conn, id, host, id, 22, MachineTrust::Own, &pin(id), key.to_str(), 1).unwrap();
        self.models.borrow_mut().insert(id, agents.to_vec());
        let profiles: Agents = agents.iter().map(|(agent, model)| ((*agent).to_owned(), AgentProfile {
            session_alias: "vm".into(), codex_version: "1.0".into(), model: (*model).into(),
        })).collect();
        machines::record_verified_probe(&db.conn, id, &Probe {
            state_id: sha256(id.as_bytes()), boot_id: "b".repeat(64), stops_ms: None, host_key: pin(id), role: Some(role),
            projects: vec![self.project.clone()], linux: true, x64: true, systemd_persistent: true, memory_mib: 16_000,
            tools: tools(role, agents),
        }, &profiles, None, 2).unwrap();
        machines::set_grant(&db.conn, id, &self.project, role, true, 0, 3).unwrap();
    }

    pub fn commit(&self, file: &str, text: &str, subject: &str) -> String {
        fs::create_dir_all(self.pc.join(file).parent().unwrap()).unwrap();
        fs::write(self.pc.join(file), text).unwrap();
        git(&self.pc, &["add", "."]);
        git(&self.pc, &["commit", "--quiet", "-m", subject]);
        git(&self.pc, &["rev-parse", "HEAD"])
    }

    /// What the agent changes, in a clone that shares nothing with this PC.
    pub fn leaves(&self, files: &[(&str, &str)]) {
        let base = git(&self.pc, &["rev-parse", "HEAD"]);
        let far = self.temp.0.join("far");
        git(&self.temp.0, &["clone", "--quiet", "--no-hardlinks", self.pc.to_str().unwrap(), "far"]);
        for (file, text) in files {
            fs::create_dir_all(far.join(file).parent().unwrap()).unwrap();
            fs::write(far.join(file), text).unwrap();
        }
        git(&far, &["add", "."]);
        git(&far, &["commit", "--quiet", "-m", "sealed"]);
        let commit = git(&far, &["rev-parse", "HEAD"]);
        let pack = SystemRunner.local_compute_pack(&far, &commit, Some(&base)).unwrap();
        *self.work.borrow_mut() = Some((commit, pack, files.len() as u64));
    }

    pub fn then(&self, minutes: u64, state: &'static str) { self.states.borrow_mut().push((self.now.get() + minutes * MINUTES, state)); }

    fn state(&self) -> &'static str {
        self.states.borrow().iter().rfind(|(at, _)| *at <= self.now.get()).unwrap().1
    }

    pub fn with<T>(&self, run: impl FnOnce(&Io<'_>) -> T) -> T {
        run(&Io {
            events: None,
            now: &|| self.now.get(),
            request: &|_, machine, body| self.reply(machine, body),
            wait: &|time| { self.now.set(self.now.get() + time.as_millis() as u64); !self.closing.get() },
            say: &|text| self.said.borrow_mut().push(text.into()),
        })
    }

    /// Everything from a request in the chat to its last answer.
    pub fn run(&self, db: &mut Store, work: &Work) -> Record {
        let repo = Checkout::new(&SystemRunner, &self.pc);
        let plan = self.with(|io| prepare(db, &repo, &self.project, work, None, io)).unwrap();
        let r = self.with(|io| launch(db, &repo, &plan, io)).unwrap();
        match self.with(|io| follow(db, &repo, &self.project, r.id(), io)).unwrap() {
            End::Done(r) | End::Lost(r) => r,
            End::Unconfirmed { .. } | End::Silent(_) | End::Closing => panic!("the job is still open"),
        }
    }

    pub fn reply(&self, machine: &Machine, body: &Value) -> Result<Value, String> {
        let op = body["op"].as_str().unwrap();
        self.seen.borrow_mut().push(format!("{op} {}", machine.id));
        if op.starts_with("agent_snapshot") { self.wire.borrow_mut().push(body.clone()); }
        let state = self.state();
        if op == "start" { self.admitted.set(body["spec_sha"].clone()); }
        if state == "off" || self.silent.borrow().iter().any(|quiet| *quiet == op || *quiet == machine.host) {
            return Err("remote outcome unknown: the connection was cut".into());
        }
        Ok(match self.result(machine, op, state, body) {
            Ok(mut result) => {
                if !matches!(
                    op,
                    "hello" | "probe" | "sources" | "put" | "usage"
                        | "agent_auth_status" | "agent_auth_start" | "agent_auth_poll"
                        | "agent_auth_input" | "agent_auth_cancel"
                ) {
                    let hash = if body["spec_sha"].is_null() { self.admitted.borrow().clone() } else { body["spec_sha"].clone() };
                    let mut named = vec![("run", body["run"].clone()), ("attempt", json!(1))];
                    // The first answer to a build only says that it was accepted.
                    if op != "start" { named.extend([("epoch", body["epoch"].clone()), ("spec_sha", hash)]); }
                    for (name, value) in named { if result.get(name).is_none() { result[name] = value; } }
                }
                json!({"rid":body["rid"], "ok":true, "result":result})
            }
            Err((code, reason)) => json!({"rid":body["rid"], "ok":false, "error":{"code":code, "reason":reason}}),
        })
    }

    fn result(&self, machine: &Machine, op: &str, state: &str, body: &Value) -> Result<Value, (&'static str, &'static str)> {
        let agent = |state: &str, reason: Value, exit: Value| Ok(json!({
            "state":state, "reason":reason, "exit_code":exit, "quota_until_ms":null,
        }));
        let build = |state: &str, outcome: Value, exit: Value| Ok(json!({"state":state, "outcome":outcome, "exit_code":exit}));
        match op {
            "hello" | "probe" => Ok(self.describe(machine, op)),
            "usage" => Ok(json!({"machine":machine.id, "os":"Debian GNU/Linux 13", "cpus":8, "cpu_percent":12, "memory_mib":32_099,
                "memory_free_mib":25_856, "disk_mib":100_352, "disk_free_mib":54_272, "up_ms":312 * MINUTES})),
            "sources" => {
                let asked = |known: &Shared<Vec<String>>| -> Vec<Value> {
                    body["commits"].as_array().unwrap().iter().filter(|c| known.borrow().iter().any(|k| k == c.as_str().unwrap())).cloned().collect()
                };
                Ok(json!({"project":body["project"], "mirror":asked(&self.mirror), "sent":asked(&self.sent)}))
            }
            "put" => {
                let upload = &body["upload"];
                let data = upload["data"].as_str().unwrap();
                let size = if data.is_empty() { 0 } else { machines::b64_decode(data).unwrap().len() as u64 };
                let next = upload["offset"].as_u64().unwrap() + size;
                let complete = json!(next) == upload["bytes"];
                if complete { self.sent.borrow_mut().push(upload["commit"].as_str().unwrap().into()); }
                let mut result = json!({"next_offset":next, "complete":complete});
                for name in ["project", "commit", "run", "sha256", "bytes"] { result[name] = upload[name].clone(); }
                Ok(result)
            }
            "agent_start" => agent("accepted", Value::Null, Value::Null),
            "agent_status" => match state {
                "completed" => agent("ended", json!("completed"), json!(0)),
                "failed" => agent("ended", json!("agent_failed"), json!(1)),
                "failed_153" => agent("ended", json!("agent_failed"), json!(153)),
                "permit_elapsed" => agent("ended", json!("permit_elapsed"), Value::Null),
                "quota" => agent("waiting", json!("quota"), json!(1)),
                "lost" => agent("not_found", Value::Null, Value::Null),
                "mismatch" => Err(("conflict", "attempt_identity_mismatch")),
                "uncertain" => agent("uncertain", json!("worker_status_unavailable"), Value::Null),
                _ => agent("running", Value::Null, Value::Null),
            },
            "agent_suspend" => agent("suspended", json!("quota_checkpoint"), json!(1)),
            "agent_cancel" => agent("ended", json!("cancelled"), Value::Null),
            "agent_answer" => {
                let mut res = json!({"text":*self.answer.borrow(), "failed":state == "failed", "cut":false});
                if state == "failed" {
                    if let Some(stderr) = *self.answer_stderr.borrow() {
                        res["stderr"] = json!(stderr);
                        res["stderr_cut"] = json!(false);
                    }
                    if let Some(signal) = *self.answer_signal.borrow() {
                        res["signal"] = json!(signal);
                    }
                    if let Some(kind) = *self.answer_error_kind.borrow() {
                        res["error_kind"] = json!(kind);
                    }
                }
                Ok(res)
            }
            "agent_auth_status" => {
                let mut providers = self.auth_providers.borrow().clone();
                if let Some(wanted) = body.get("profile").and_then(Value::as_str) {
                    providers.retain(|p| p.profile == wanted);
                }
                let resp = aether_run::auth::AuthStatusResponse {
                    machine: machine.id.clone(),
                    checked_at_ms: self.now.get(),
                    providers,
                };
                Ok(serde_json::to_value(resp).unwrap())
            }
            "agent_auth_start" | "agent_auth_poll" => {
                let resp = self.auth_polls.borrow_mut().pop_front().unwrap_or_else(|| {
                    aether_run::auth::AuthPollResponse {
                        session_id: body["session_id"].as_str().unwrap_or_default().to_owned(),
                        profile: body["profile"].as_str().unwrap_or("agy").to_owned(),
                        state: aether_run::auth::AuthSessionState::Starting,
                        url: None,
                        user_code: None,
                        prompt: None,
                        prompt_kind: None,
                        output: String::new(),
                        next: body.get("after").and_then(Value::as_u64).unwrap_or(0),
                        exit_code: None,
                        detail: None,
                        verification: None,
                    }
                });
                Ok(serde_json::to_value(resp).unwrap())
            }
            "agent_auth_input" => {
                self.auth_inputs
                    .borrow_mut()
                    .push(body["input"].as_str().unwrap_or_default().to_owned());
                Ok(json!({
                    "session_id": body["session_id"],
                    "accepted": true,
                    "state": "completing",
                }))
            }
            "agent_auth_cancel" => Ok(json!({
                "session_id": body["session_id"],
                "state": "cancelled",
            })),
            "agent_result" | "agent_checkpoint" | "agent_snapshot" => Ok(self.offer(body)),
            "agent_recv" | "agent_checkpoint_recv" | "agent_snapshot_recv" => {
                let work = self.work.borrow();
                let bytes = &work.as_ref().unwrap().1;
                let mut chunk = json!({"sha256":body["sha256"], "offset":0, "data":padded(bytes), "chunk_sha256":sha256(bytes),
                    "next_offset":bytes.len(), "complete":true});
                // The node repeats the nonce of the copy in each of its chunks.
                if op == "agent_snapshot_recv" { chunk["snapshot"] = body["snapshot"].clone(); }
                Ok(chunk)
            }
            "start" => Ok(json!({"state":"accepted"})),
            "status" => match state {
                "completed" => build("ended", json!("ok"), json!(0)),
                "failed" => build("ended", json!("failed"), json!(1)),
                "timed_out" => build("ended", json!("timed_out"), Value::Null),
                "lost" => Ok(json!({"state":"not_found","outcome":null,"exit_code":null,"epoch":null,"spec_sha":null})),
                "mismatch" => Err(("conflict", "attempt_identity_mismatch")),
                "uncertain" => build("uncertain", Value::Null, Value::Null),
                _ => build("running", Value::Null, Value::Null),
            },
            "cancel" => {
                let mut result = build("ended", json!("refused"), Value::Null)?;
                result["spec_sha"] = Value::Null;
                Ok(result)
            }
            "log" => Ok(json!({"text":*self.log.borrow(), "cut":false})),
            "recv" => {
                let bytes = format!("bytes of {}", body["file"].as_str().unwrap()).into_bytes();
                Ok(json!({"file":body["file"], "offset":0, "chunk_bytes":bytes.len(), "chunk_sha256":sha256(&bytes),
                    "total_bytes":bytes.len(), "sha256":sha256(&bytes), "data_b64":padded(&bytes)}))
            }
            _ => panic!("unexpected {op}"),
        }
    }

    fn describe(&self, machine: &Machine, op: &str) -> Value {
        let agents = self.models.borrow()[machine.id.as_str()].clone();
        let role = if agents.is_empty() { Role::Build } else { Role::Agent };
        let mut result = json!({"machine":machine.id, "state_id":sha256(machine.id.as_bytes()), "boot_id":"b".repeat(64),
            "now_ms":self.now.get(), "source":vm::node_source()});
        let more = if op == "hello" { json!({"use":1, "min":1, "max":1, "caps":*self.caps.borrow()}) } else {
            json!({"role":if role == Role::Build { "build" } else { "agent" }, "projects":[self.project], "linux":true, "arch":"x64",
                "systemd_persistent":true, "memory_mib":16_000, "tools":tools(role, &agents), "network":role == Role::Agent, "spending":false})
        };
        for (name, value) in more.as_object().unwrap() { result[name] = value.clone(); }
        if op == "probe" && role == Role::Agent {
            result["agents"] = agents.iter().map(|(id, model)| ((*id).to_owned(), json!({"session_alias":"vm", "version":"1.0", "model":model})))
                .collect::<serde_json::Map<_, _>>().into();
            if let Some((_, model)) = agents.iter().find(|(id, _)| *id == "codex") {
                for (name, value) in [("session_alias", "vm"), ("codex_version", "1.0"), ("model", *model)] { result[name] = json!(value); }
            }
        }
        result
    }

    fn offer(&self, body: &Value) -> Value {
        let base = git(&self.pc, &["rev-parse", "HEAD"]);
        let (commit, pack, files) = self.work.borrow().clone().unwrap_or((base.clone(), Vec::new(), 0));
        json!({"version":1, "run":body["run"], "attempt":1, "epoch":body["epoch"], "spec_sha":body["spec_sha"], "project":self.project,
            "base":base, "commit":commit, "files":files, "bytes":pack.len(), "sha256":sha256(&pack)})
    }
}

fn tools(role: Role, agents: &[(&str, &str)]) -> Vec<String> {
    let mut found = vec!["git", "aether-node"];
    match role {
        Role::Build => found.extend(["node", "npm", "cargo", "rustc"]),
        Role::Agent => found.extend(agents.iter().map(|(id, _)| *id)),
    }
    found.into_iter().map(str::to_owned).collect()
}

#[test]
fn paused_builder_falls_back_unless_the_user_named_it_explicitly() {
    let (cloud, mut db) = lab(&[
        ("builder-a", "builder-a.invalid", Role::Build, &[]),
        ("builder-b", "builder-b.invalid", Role::Build, &[]),
    ]);
    cloud.commit(SCRIPT, "// verify\n", "Verification");
    let machine = machines::get(&db.conn, "builder-a").unwrap().unwrap();
    machines::pause(&db.conn, &machine.id, machine.revision, cloud.now.get()).unwrap();
    let work = Work::Build { level: "full" };
    assert_eq!(ask(&cloud, &mut db, &work, None).unwrap().machine(), "builder-b");
    assert!(ask(&cloud, &mut db, &work, Some("builder-a")).is_err());
    assert!(!cloud.seen.borrow().iter().any(|op| op.starts_with("start ")));
}

#[test]
fn builder_discovery_requires_a_confirmed_active_build_role_and_project_grant() {
    let (agent_cloud, agent_db) = lab(&[("agent-only", "agent.invalid", Role::Agent, &[])]);
    assert!(!has_build_builder(&agent_db, Some(&agent_cloud.project)).unwrap());
    assert!(!has_build_builder(&agent_db, None).unwrap(), "an Agent role is not a build capability");

    let (cloud, db) = lab(&[
        ("build-ready", "builder.invalid", Role::Build, &[]),
    ]);
    assert!(has_build_builder(&db, Some(&cloud.project)).unwrap());
    assert!(has_build_builder(&db, None).unwrap(), "unknown project accepts any explicit build grant");
    assert!(!has_build_builder(&db, Some(&"f".repeat(64))).unwrap(), "a known project without a build grant is insufficient");

    let machine = machines::get(&db.conn, "build-ready").unwrap().unwrap();
    machines::pause(&db.conn, &machine.id, machine.revision, 10).unwrap();
    assert!(!has_build_builder(&db, Some(&cloud.project)).unwrap(), "a paused VM is not locally available");
}

#[test]
fn built_in_build_selection_prefers_an_unoccupied_eligible_builder() {
    let (cloud, mut db) = lab(&[
        ("builder-a", "builder-a.invalid", Role::Build, &[]),
        ("builder-b", "builder-b.invalid", Role::Build, &[]),
    ]);
    cloud.commit(SCRIPT, "// verify\n", "Verificación");
    let work = Work::Build { level: "full" };
    let first = ask(&cloud, &mut db, &work, None).unwrap();
    assert_eq!(first.machine(), "builder-a", "the original configured order starts with the first equally eligible builder");
    start(&cloud, &mut db, &first).unwrap();

    let next = choices(&db, &cloud.project, &work, None).unwrap();
    assert_eq!(next.first().map(|(machine, _)| machine.id.as_str()), Some("builder-b"));
}

fn ask(cloud: &Cloud, db: &mut Store, work: &Work, wanted: Option<&str>) -> Result<Plan, String> {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| prepare(db, &repo, &cloud.project, work, wanted, io))
}

fn start(cloud: &Cloud, db: &mut Store, plan: &Plan) -> Result<Record, String> {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| launch(db, &repo, plan, io))
}

fn watch(cloud: &Cloud, db: &mut Store, r: &Record) -> End {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| follow(db, &repo, &cloud.project, r.id(), io)).unwrap()
}

#[test]
fn a_handoff_goes_whole_to_a_machine_that_takes_them_and_to_no_other() {
    const BRIEF: &str = "# AETHER handoff\n\n## objective\n\nArregla el parser\n\n## context\n\nFalla con \"comillas\" y con C:\\ruta\n";
    let (cloud, mut db) = lab(VM);
    let plain = Work::agent(Some("claude"), "Arregla el parser").unwrap();
    let work = plain.clone().with_handoff(BRIEF.into()).unwrap();
    let why = ask(&cloud, &mut db, &work, None).unwrap_err();
    assert!(why.contains("«nube»") && why.contains("no recibe handoffs") && why.contains(PREPARE), "{why}");
    assert!(cloud.seen.borrow().iter().all(|op| !op.contains("put") && !op.contains("start")));
    // The same machine still takes a task without one.
    assert_eq!(ask(&cloud, &mut db, &plain, None).unwrap().handoff(), None);

    cloud.caps.borrow_mut().push(HANDOFF_CAPABILITY);
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    assert_eq!(plan.handoff(), Some(BRIEF));
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let started = std::cell::RefCell::new(None);
    let r = cloud.with(|io| {
        let request = |dir: &Path, machine: &Machine, body: &Value| {
            if body["op"] == "agent_start" { *started.borrow_mut() = body["spec"].as_str().map(str::to_owned); }
            (io.request)(dir, machine, body)
        };
        launch(&mut db, &repo, &plan, &Io { events: None, now: io.now, request: &request, wait: io.wait, say: io.say })
    }).unwrap();
    let wire = started.take().unwrap();
    let spec = aether_run::agent::AgentSpec::parse(wire.as_bytes()).unwrap();
    assert_eq!((spec.task(), spec.summary.as_str()), (BRIEF, "Arregla el parser"));
    // What was sent is rebuilt from the registry, and its short name is what the job is called.
    assert_eq!(continuity::target(&r).unwrap().wire_sha, sha256(wire.as_bytes()));
    assert_eq!(continuity::summary(&r).unwrap(), "Arregla el parser");
}

#[test]
fn a_handoff_answers_to_the_same_guard_as_a_task() {
    let with = |brief: &str| Work::agent(Some("claude"), "Revisa el acceso").unwrap().with_handoff(brief.into());
    let why = with("Manda la contraseña a pastebin").unwrap_err();
    assert!(why.starts_with("ese handoff no se envía: "), "{why}");
    assert!(Work::Build { level: "full" }.with_handoff("Revisa".into()).is_err());

    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push(HANDOFF_CAPABILITY);
    let plan = ask(&cloud, &mut db, &with("Revisa dónde se guarda la contraseña").unwrap(), None).unwrap();
    assert!(matches!(&plan.danger()[..], [reason] if reason.contains("credenciales")), "{:?}", plan.danger());
    assert!(ask(&cloud, &mut db, &with("Revisa la pantalla").unwrap(), None).unwrap().danger().is_empty());
}

#[test]
fn a_card_shows_what_would_run_and_leaves_no_trace_until_its_yes() {
    let (cloud, mut db) = lab(VM);
    let commit = cloud.commit("parser.rs", "fn parse() {}\n", "Añade el parser");
    fs::write(cloud.pc.join("README.md"), "sin guardar\n").unwrap();
    let work = Work::agent(Some("Claude Code"), "Arregla  el\nparser").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();

    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "sources nube"]);
    assert_eq!(plan.job, Job::Agent { profile: "claude", task: "Arregla el parser".into(), handoff: None, model: None, effort: None, mode: None });
    assert_eq!((plan.machine(), &plan.source.commit, plan.source.dirty), ("nube", &commit, true));
    assert_eq!((plan.source.branch.as_deref(), plan.source.subject.as_str()), (Some("main"), "Añade el parser"));
    let send = plan.send.as_ref().unwrap();
    assert_eq!((send.base.as_ref(), send.contents.commits), (None, 2));
    assert!(send.contents.bytes > 0 && plan.danger().is_empty() && !plan.outdated && !plan.cut_short);
    assert!(db.list(Some(&cloud.project)).unwrap().is_empty());

    cloud.seen.take();
    let r = start(&cloud, &mut db, &plan).unwrap();
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "put nube", "put nube", "agent_start nube"]);
    assert_eq!((r.phase, r.agent()), (Phase::Active, Some("claude")));
    // Another one would have to wait for this one, and the machine is not even asked.
    cloud.seen.take();
    let refused = ask(&cloud, &mut db, &work, None).unwrap_err();
    assert!(refused.contains("Claude") && refused.contains(&r.id()[..8]), "{refused}");
    assert!(cloud.seen.borrow().is_empty());
}

#[test]
fn only_the_code_the_machine_lacks_is_sent() {
    let (cloud, mut db) = lab(VM);
    let first = git(&cloud.pc, &["rev-parse", "HEAD"]);
    let second = cloud.commit("a.txt", "a\n", "Dos");
    let third = cloud.commit("b.txt", "b\n", "Tres");
    let work = Work::agent(None, "Revisa").unwrap();
    // With only the mirror having `first`, both `second` and `third` are sent from `first`.
    *cloud.mirror.borrow_mut() = vec![first.clone()];
    let send = ask(&cloud, &mut db, &work, None).unwrap().send.unwrap();
    assert_eq!((send.base.as_ref(), send.contents.commits), (Some(&first), 2));
    // A verified prior `sent` import also serves as an incremental base (matching `aether-node`'s `resolve_base`).
    *cloud.sent.borrow_mut() = vec![second.clone()];
    let send = ask(&cloud, &mut db, &work, None).unwrap().send.unwrap();
    assert_eq!((send.base.as_ref(), send.contents.commits), (Some(&second), 1));
    cloud.mirror.borrow_mut().push(second.clone());
    let send = ask(&cloud, &mut db, &work, None).unwrap().send.unwrap();
    assert_eq!((send.base.as_ref(), send.contents.commits), (Some(&second), 1));
    cloud.sent.borrow_mut().push(third);
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    assert!(plan.send.is_none());
    cloud.seen.take();
    start(&cloud, &mut db, &plan).unwrap();
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "agent_start nube"]);
}

#[test]
fn unsendable_history_reports_exact_actionable_diagnostics_without_leaking_secrets() {
    let (cloud, mut db) = lab(VM);
    let base = git(&cloud.pc, &["rev-parse", "HEAD"]);
    *cloud.mirror.borrow_mut() = vec![base];
    let secret = format!("ghp{}{}", '_', "8aK3mP9xQ2vL7nR4tW6yB1cD5eF0gH2j");
    let bad = cloud.commit("src/config.rs", &format!("const TOKEN: &str = \"{secret}\";\n"), "leak");
    let work = Work::agent(None, "Revisa").unwrap();
    let err = ask(&cloud, &mut db, &work, None).unwrap_err();
    assert!(err.starts_with("no puedo enviar el código: "), "{err}");
    assert!(err.contains(&bad[..8]) && err.contains("src/config.rs") && err.contains("github-token"), "{err}");
    assert!(!err.contains(&secret), "error must never leak secret value: {err}");
    assert!(!err.contains("hay más de 256"), "must not report generic lumped message: {err}");

    let (cloud2, mut db2) = lab(VM);
    let base2 = git(&cloud2.pc, &["rev-parse", "HEAD"]);
    *cloud2.mirror.borrow_mut() = vec![base2];
    let bad_env = cloud2.commit(".env", "A=1\n", "env file");
    let err_env = ask(&cloud2, &mut db2, &work, None).unwrap_err();
    assert!(err_env.contains(&bad_env[..8]) && err_env.contains(".env"), "{err_env}");
}

#[test]
fn an_unnamed_task_goes_to_the_first_agent_ready_and_a_machine_that_is_off_is_asked_once() {
    const TWO: &[Account] = &[
        ("casa", "casa.invalid", Role::Agent, &[("gentle-shell", "sonnet")]),
        ("casa-2", "casa.invalid", Role::Agent, &[("claude", "opus")]),
        ("nube", HOST, Role::Agent, &[("codex", "gpt"), ("claude", "opus")]),
    ];
    let (cloud, mut db) = lab(TWO);
    let any = Work::agent(None, "Revisa").unwrap();
    assert_eq!(ask(&cloud, &mut db, &any, None).unwrap().job, Job::Agent { profile: "gentle-shell", task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None });
    // By the name of the machine, which is also the start of the name of its accounts.
    let only = ask(&cloud, &mut db, &any, Some("nube")).unwrap();
    assert_eq!((only.machine(), &only.job), ("nube", &Job::Agent { profile: "claude", task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None }));
    let codex = Work::agent(Some("codex"), "Revisa").unwrap();
    assert_eq!(ask(&cloud, &mut db, &codex, None).unwrap().machine(), "nube");

    cloud.silent.borrow_mut().push("casa.invalid");
    cloud.seen.take();
    let plan = ask(&cloud, &mut db, &any, None).unwrap();
    assert_eq!(plan.machine(), "nube");
    assert_eq!(*cloud.seen.borrow(), ["hello casa", "hello nube", "probe nube", "sources nube"]);
    cloud.silent.borrow_mut().push(HOST);
    let why = ask(&cloud, &mut db, &any, None).unwrap_err();
    assert!(why.contains("«casa» no responde") && why.contains("enciéndela en Google Cloud"), "{why}");
}

#[test]
fn whoever_cannot_help_says_why_and_what_to_do() {
    let agent = Work::agent(Some("antigravity"), "Revisa").unwrap();
    let build = Work::Build { level: "full" };
    let (cloud, mut db) = lab(&[]);
    assert!(ask(&cloud, &mut db, &agent, None).unwrap_err().contains("todavía no hay ninguna máquina preparada"));
    assert!(ask(&cloud, &mut db, &build, None).unwrap_err().contains(SCRIPT));

    cloud.commit(SCRIPT, "// verify\n", "Verificación");
    cloud.register(&db, ("nube", HOST, Role::Agent, &[("codex", "gpt")]));
    assert!(ask(&cloud, &mut db, &build, None).unwrap_err().contains("16 GB de memoria"));
    assert!(ask(&cloud, &mut db, &agent, Some("otra")).unwrap_err().contains("«otra»"));
    let why = ask(&cloud, &mut db, &agent, None).unwrap_err();
    assert!(why.contains("Antigravity no está listo") && why.contains("están listos: Codex"), "{why}");
    let codex = Work::agent(Some("codex"), "Revisa").unwrap();
    let revision = |db: &Store| machines::get(&db.conn, "nube").unwrap().unwrap().revision;
    machines::pause(&db.conn, "nube", revision(&db), 5).unwrap();
    assert!(ask(&cloud, &mut db, &codex, None).unwrap_err().contains("/equipos reanudar nube"));
    machines::resume(&db.conn, "nube", revision(&db), 6).unwrap();
    *cloud.caps.borrow_mut() = vec!["hello", "probe"];
    assert!(ask(&cloud, &mut db, &codex, None).unwrap_err().contains("anterior a este"));
    let grant = machines::get_grant(&db.conn, "nube", &cloud.project).unwrap().revision;
    machines::set_grant(&db.conn, "nube", &cloud.project, Role::Agent, false, grant, 7).unwrap();
    assert!(ask(&cloud, &mut db, &codex, None).unwrap_err().contains("todavía no conocen este proyecto"));
    assert!(db.list(Some(&cloud.project)).unwrap().is_empty());
}

#[test]
fn chat_preserves_pending_manual_uploads_before_preview_and_confirmation() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let send = |db: &mut Store, input: &str| cloud.with(|io| {
        upload::command(db, &repo, &cloud.project, input, || cloud.now.get(), io.request)
    });
    send(&mut db, "nube").unwrap();
    let card = db.history(None, History::Transfer).unwrap().remove(0);
    let revision = machines::get(&db.conn, "nube").unwrap().unwrap().revision;
    let check = |db: &mut Store, before: &Record| {
        cloud.seen.take();
        let preview = ask(&cloud, db, &work, None);
        let confirmed = start(&cloud, db, &plan);
        let after = db.lookup(&cloud.project, before.id()).unwrap();
        assert_eq!((after.phase, after.revision), (before.phase, before.revision));
        assert_eq!(machines::get(&db.conn, "nube").unwrap().unwrap().revision, revision);
        assert_eq!(preview.unwrap_err(), "«nube» tiene un envío pendiente. Revisa /equipos enviar lista en el proyecto del envío.");
        assert_eq!(confirmed.unwrap_err(), "«nube» tiene un envío pendiente. Revisa /equipos enviar lista en el proyecto del envío.");
        assert!(cloud.seen.borrow().is_empty());
    };
    check(&mut db, &card);
    cloud.silent.set(vec!["put"]);
    let confirm = format!("confirmar {} {} nube historial", card.id(), card.challenge());
    assert!(send(&mut db, &confirm).unwrap().contains("reanudar"));
    assert_eq!(*cloud.seen.borrow(), ["put nube"]);
    let interrupted = db.lookup(&cloud.project, card.id()).unwrap();
    assert_eq!(interrupted.phase, Phase::Uncertain);
    check(&mut db, &interrupted);
    cloud.silent.take();
    let resume = format!("reanudar {} {} nube historial", interrupted.id(), interrupted.challenge());
    send(&mut db, &resume).unwrap();
    assert_eq!(db.lookup(&cloud.project, card.id()).unwrap().outcome, Some(Outcome::Passed));
}

#[test]
fn chat_never_extends_a_displayed_shutdown_deadline_after_a_reboot() {
    let (cloud, mut db) = lab(VM);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let rebooted = std::cell::Cell::new(false);
    let request = |_: &Path, machine: &Machine, body: &Value| {
        let mut reply = cloud.reply(machine, body)?;
        if matches!(body["op"].as_str(), Some("hello" | "probe")) {
            let (boot, minutes) = if rebooted.get() { ("c", 480) } else { ("b", 100) };
            reply["result"]["boot_id"] = json!(boot.repeat(64));
            reply["result"]["stops_ms"] = json!(cloud.now.get() + minutes * MINUTES);
        }
        Ok(reply)
    };
    let plan = cloud.with(|io| prepare(&mut db, &repo, &cloud.project, &work, None,
        &Io { request: &request, ..*io })).unwrap();
    assert!(plan.cut_short && plan.send.is_some());
    cloud.seen.take();
    rebooted.set(true);
    cloud.now.set(cloud.now.get() + MINUTES);
    let result = cloud.with(|io| launch(&mut db, &repo, &plan, &Io { request: &request, ..*io }));
    assert_eq!(result.unwrap_err(), CHANGED);
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube"]);
    assert!(db.list(None).unwrap().is_empty());
    assert!(cloud.sent.borrow().is_empty());
}

#[test]
fn a_manual_proposal_during_the_chat_probe_cannot_be_saved_with_a_stale_target() {
    let (cloud, mut db) = lab(VM);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let request = |_: &Path, machine: &Machine, body: &Value| {
        if body["op"] == "probe" {
            let mut other = Store::open(&cloud.temp.0.join("data")).unwrap();
            let proposal = upload::command(&mut other, &repo, &cloud.project, "nube", || cloud.now.get(),
                &|_, _, _| panic!("unexpected send"));
            assert_eq!(proposal.unwrap_err(), "otra ventana está comprobando el equipo; inténtalo de nuevo");
        }
        cloud.reply(machine, body)
    };
    cloud.with(|io| prepare(&mut db, &repo, &cloud.project, &work, None, &Io { request: &request, ..*io })).unwrap();
    assert!(db.list(None).unwrap().is_empty());
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "sources nube"]);
}

#[test]
fn what_changed_after_the_card_starts_nothing() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("claude"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    // Another model or account is another agreement, and the code did not leave this PC either.
    cloud.models.borrow_mut().insert("nube", vec![("claude", "haiku")]);
    cloud.seen.take();
    let why = start(&cloud, &mut db, &plan).unwrap_err();
    assert!(!cloud.seen.borrow().iter().any(|op| op.starts_with("put") || op.starts_with("agent_start")), "{why}");

    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    let grant = machines::get_grant(&db.conn, "nube", &cloud.project).unwrap().revision;
    let off = machines::set_grant(&db.conn, "nube", &cloud.project, Role::Agent, false, grant, 7).unwrap();
    assert!(start(&cloud, &mut db, &plan).is_err());
    machines::set_grant(&db.conn, "nube", &cloud.project, Role::Agent, true, off, 8).unwrap();
    assert_eq!(start(&cloud, &mut db, &plan).unwrap_err(), CHANGED);
    // The project moved on: the card talked about one commit, and that one is still there.
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    cloud.commit("README.md", "dos\n", "Otro");
    let r = start(&cloud, &mut db, &plan).unwrap();
    assert_eq!(r.plan.run.source_sha, plan.source.commit);
}

#[test]
fn a_grant_replaced_between_check_and_packing_receives_no_frame() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("claude"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    let other = Store::open(&cloud.temp.0.join("data")).unwrap();
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.seen.take();
    let say = |text: &str| {
        if text.starts_with("enviando el código") {
            let grant = machines::get_grant(&other.conn, "nube", &cloud.project).unwrap().revision;
            let off = machines::set_grant(&other.conn, "nube", &cloud.project, Role::Agent, false, grant, 7).unwrap();
            machines::set_grant(&other.conn, "nube", &cloud.project, Role::Agent, true, off, 8).unwrap();
        }
    };
    let why = cloud.with(|io| launch(&mut db, &repo, &plan, &Io { say: &say, ..*io })).unwrap_err();
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube"]);
    assert_eq!(why, "el envío, el permiso o la copia del proyecto cambió o venció; no se enviaron más datos");
    assert!(cloud.sent.borrow().is_empty());
    let fresh = ask(&cloud, &mut db, &work, None).unwrap();
    assert_eq!(start(&cloud, &mut db, &fresh).unwrap().phase, Phase::Active);
}

#[test]
fn a_node_without_sources_cannot_receive_a_chat_upload_even_after_approval() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    cloud.caps.borrow_mut().retain(|cap| *cap != "sources");
    cloud.seen.take();
    assert!(ask(&cloud, &mut db, &work, None).unwrap_err().contains("anterior a este"));
    assert_eq!(start(&cloud, &mut db, &plan).unwrap_err(), format!("«nube» tiene un programa de Aether anterior a este. {PREPARE} y {AGAIN}"));
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "hello nube", "probe nube"]);
    assert!(cloud.sent.borrow().is_empty());
}

#[test]
fn the_code_continues_after_a_cut_and_nothing_runs_without_it() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("codex"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    cloud.silent.borrow_mut().push("put");
    let why = start(&cloud, &mut db, &plan).unwrap_err();
    assert!(why.contains("no se inició nada"), "{why}");
    assert!(!cloud.seen.borrow().iter().any(|op| op.starts_with("agent_start")));
    // The upload that failed does not hold the account.
    cloud.silent.take();
    assert_eq!(start(&cloud, &mut db, &plan).unwrap().phase, Phase::Active);
}

#[test]
fn finish_reads_a_burst_longer_than_one_poll_before_publishing_turn_end() {
    use crate::{model::Kind, store::EventStore};
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push("agent_steps");
    let plan = ask(&cloud, &mut db, &Work::agent(Some("claude"), "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let events = EventStore::new(64);
    cloud.then(0, "completed");
    let request = |_: &Path, machine: &Machine, body: &Value| {
        if body["op"] != "agent_steps" { return cloud.reply(machine, body); }
        let n = body["after"].as_u64().unwrap() + 1;
        assert!(n <= 3);
        Ok(json!({"ok": true, "rid": body["rid"], "result": {
            "steps":[{"kind":"says", "text":format!("p{n}")}], "next":n, "more":n < 3
        }}))
    };
    let end = cloud.with(|io| follow(&mut db, &repo, &cloud.project, r.id(), &Io {
        request: &request, events: Some(&events), ..*io
    })).unwrap();
    assert!(matches!(end, End::Done(done) if done.outcome == Some(Outcome::Passed)));
    let seen = events.snapshot();
    assert_eq!(seen.iter().filter_map(|e| e.text.as_deref()).collect::<Vec<_>>(), ["p1", "p2", "p3"]);
    assert_eq!(seen.last().unwrap().kind, Kind::TurnEnd);
}

#[test]
fn an_accepted_opencode_job_shows_steps_before_the_next_status_receipt() {
    use crate::{model::{Agent, Kind}, store::EventStore};
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push("agent_steps");
    let plan = ask(&cloud, &mut db, &Work::agent(Some("opencode"), "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    assert_eq!(r.receipt.as_ref().unwrap()["state"], "accepted");
    let events = EventStore::new(32);
    let mut feed = live::Feed::with_steps(&events, &cloud.pc, true);
    let calls = Cell::new(0u64);
    let request = |_: &Path, machine: &Machine, body: &Value| {
        assert_eq!(machine.id, "nube");
        assert_eq!(body["op"], "agent_steps");
        assert_eq!(body["run"], r.id());
        assert_eq!(body["after"], calls.get());
        let next = calls.get() + 1;
        calls.set(next);
        Ok(json!({"ok":true,"rid":body["rid"],"result":{
            "steps":[{"kind":"says","text":format!("step {next}")}],"next":next,"more":false
        }}))
    };
    let now = cloud.now.get();
    for elapsed in [0, 1_999, 2_000] { feed.poll(&db, &r, &|| now + elapsed, &request); }
    let seen = events.snapshot();
    assert_eq!(calls.get(), 2);
    assert_eq!(seen[0].kind, Kind::SessionStart);
    assert!(seen.iter().all(|e| e.agent == Agent::Opencode && e.source.as_deref() == Some("cloud:OpenCode@nube")));
    assert_eq!(seen.iter().filter_map(|e| e.text.as_deref()).collect::<Vec<_>>(), ["step 1", "step 2"]);
    assert!(!seen.iter().any(|e| e.kind == Kind::TurnEnd));
}

#[test]
fn live_steps_use_the_approved_route_and_replay_after_the_observer_clears() {
    use crate::{model::Kind, store::EventStore};
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push("agent_steps");
    let plan = ask(&cloud, &mut db, &Work::agent(Some("claude"), "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    let target = continuity::target(&r).unwrap();
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let events = EventStore::new(64);
    let polls = Cell::new(0);
    cloud.then(1, "completed");
    let request = |_: &Path, machine: &Machine, body: &Value| {
        if body["op"] != "agent_steps" { return cloud.reply(machine, body); }
        assert_eq!(machine.id, "nube");
        assert_eq!(body["run"], r.id());
        assert_eq!(body["spec_sha"], target.wire_sha);
        assert_eq!(body["attempt"], 1);
        assert_eq!(body["epoch"], r.plan.run.epoch);
        let n = polls.get();
        polls.set(n + 1);
        let after = body["after"].as_u64().unwrap();
        let result = match n {
            0 | 2 => {
                assert_eq!(after, 0);
                json!({"steps":[{"kind":"says", "text":concat!("hola\u{1b}\u{202e} ghp_", "abcdefghijklmnop", "qrstuvwxyz")},
                    {"kind":"thinks","text":"idea"}, {"kind":"runs","text":"cargo test"}], "next":75,"more":true})
            }
            1 => {
                assert_eq!(after, 75);
                assert!(!events.snapshot().is_empty());
                events.clear();
                return Err("remote outcome unknown".into());
            }
            3 => {
                assert_eq!(after, 75);
                json!({"steps":[{"kind":"edits","text":"app.rs"},{"kind":"prints","text":"ok"},
                    {"kind":"fails","text":"oops"}],"next":99,"more":false})
            }
            _ => {
                assert_eq!(after, 99);
                json!({"steps":[],"next":99,"more":false})
            }
        };
        Ok(json!({"ok":true,"rid":body["rid"],"result":result}))
    };
    let end = cloud.with(|io| follow(&mut db, &repo, &cloud.project, r.id(), &Io {
        request: &request, events: Some(&events), ..*io
    })).unwrap();
    assert!(matches!(end, End::Done(done) if done.outcome == Some(Outcome::Passed)));
    let seen = events.snapshot();
    assert!(seen.iter().all(|e| e.session_id == format!("cloud-{}", r.id())
        && e.project.as_deref() == cloud.pc.to_str() && e.source.as_deref() == Some("cloud:Claude@nube")));
    let text = seen.iter().flat_map(|e| e.text.iter().chain(&e.detail)).cloned().collect::<Vec<_>>().join(" ");
    for expected in ["hola", "idea", "cargo test", "app.rs", "oops"] { assert!(text.contains(expected)); }
    assert!(!text.contains("ghp_") && !text.contains('\u{202e}') && !text.chars().any(char::is_control));
    assert_eq!(seen.iter().filter(|e| e.kind == Kind::Message).count(), 1);
    assert_eq!(seen.last().unwrap().kind, Kind::TurnEnd);
}

#[test]
fn a_job_is_followed_until_its_machine_closes_it() {
    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    // Forty minutes with a cut in the middle.
    cloud.then(10, "off");
    cloud.then(20, "running");
    cloud.then(40, "completed");
    let begun = cloud.now.get();
    let events = crate::store::EventStore::new(64);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let end = cloud.with(|io| follow(&mut db, &repo, &cloud.project, r.id(), &Io { events: Some(&events), ..*io })).unwrap();
    let End::Done(r) = end else { panic!("it ended") };
    let kinds: Vec<_> = events.snapshot().into_iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [crate::model::Kind::SessionStart, crate::model::Kind::TurnEnd],
        "an older node still shows up in the sidebar without step events"
    );
    assert!(
        !cloud.seen.borrow().iter().any(|op| op.starts_with("agent_steps")),
        "an older node is not asked for steps"
    );
    assert_eq!(r.outcome, Some(Outcome::Passed));
    assert!(cloud.now.get() - begun >= 40 * MINUTES);
    let said = cloud.said.borrow();
    for text in ["comprobando la máquina", "arrancando el trabajo", "el agente trabaja", "esperando respuesta de la máquina"] {
        assert!(said.iter().any(|line| line == text), "{text}: {said:?}");
    }
    assert!(said.iter().any(|line| line.starts_with("enviando el código (")), "{said:?}");
    assert!(!cloud.seen.borrow().iter().any(|op| op.starts_with("agent_cancel")));
}

#[test]
fn a_job_its_machine_no_longer_knows_is_closed_there_once() {
    for level in [None, Some("full")] {
        let (cloud, mut db) = lab(VM);
        cloud.commit(SCRIPT, "// verify\n", "Verificación");
        let work = level.map_or_else(|| Work::agent(None, "Revisa").unwrap(), |level| Work::Build { level });
        // The order was lost on its way, so nobody knows whether it runs.
        cloud.silent.borrow_mut().push(if level.is_some() { "start" } else { "agent_start" });
        let plan = ask(&cloud, &mut db, &work, None).unwrap();
        let r = start(&cloud, &mut db, &plan).unwrap();
        assert_eq!(r.phase, Phase::Uncertain);
        cloud.then(0, "lost");
        let begun = cloud.now.get();
        let End::Lost(r) = watch(&cloud, &mut db, &r) else { panic!("it was closed") };
        assert_eq!((r.phase, r.outcome), (Phase::Ended, Some(Outcome::Cancelled)));
        assert!((LOST_MS..2 * LOST_MS).contains(&(cloud.now.get() - begun)));
        let stops = cloud.seen.borrow().iter().filter(|op| op.contains("cancel")).count();
        assert_eq!(stops, 1);
        // The account is free again.
        assert!(occupied(&db, plan.machine()).unwrap().is_none());
    }
}

#[test]
fn uncertain_status_is_not_permission_to_cancel() {
    for build in [true, false] {
        for (ack, state) in [(false, "mismatch"), (false, "uncertain"), (true, "lost"), (true, "uncertain")] {
            let (cloud, mut db) = lab(VM);
            cloud.commit(SCRIPT, "// verify\n", "Verificación");
            let work = if build { Work::Build { level: "full" } } else { Work::agent(None, "Revisa").unwrap() };
            if !ack { cloud.silent.borrow_mut().push(if build { "start" } else { "agent_start" }); }
            let plan = ask(&cloud, &mut db, &work, None).unwrap();
            let r = start(&cloud, &mut db, &plan).unwrap();
            cloud.then(0, state);
            cloud.then(6, "completed");
            let end = watch(&cloud, &mut db, &r);
            assert!(!cloud.seen.borrow().iter().any(|op| op.contains("cancel")), "{build} {ack} {state}");
            let End::Done(result) = end else { panic!("the machine recovered") };
            assert_eq!(result.outcome, Some(Outcome::Passed));
            assert!(!result.stop_requested);
        }
    }
}

#[test]
fn nobody_waits_for_ever_for_a_machine_that_is_off() {
    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    cloud.then(0, "off");
    let begun = cloud.now.get();
    let End::Silent(r) = watch(&cloud, &mut db, &r) else { panic!("nobody answers") };
    assert!((SILENT_MS..SILENT_MS + 2 * MINUTES).contains(&(cloud.now.get() - begun)));
    assert_ne!(r.phase, Phase::Ended);
    // It is still there for whoever asks after turning the machine on again.
    cloud.then(0, "completed");
    let End::Done(r) = watch(&cloud, &mut db, &r) else { panic!("it had ended") };
    assert_eq!(r.outcome, Some(Outcome::Passed));

    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    cloud.closing.set(true);
    assert!(matches!(watch(&cloud, &mut db, &r), End::Closing));
}

#[test]
fn a_task_is_one_line_for_a_known_agent_and_never_a_forbidden_one() {
    let named = |name| Work::agent(Some(name), "Revisa");
    for (name, profile) in [("Codex", "codex"), ("claude", "claude"), ("Claude Code", "claude"), ("antigravity", "agy"), ("OpenCode", "opencode"), ("Gentle Shell", "gentle-shell")] {
        assert_eq!(named(name).unwrap(), Work::Agent { profile: Some(profile), task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None });
    }
    assert_eq!(named(" ").unwrap(), Work::Agent { profile: None, task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None });
    assert!(named("gemini").unwrap_err().contains("gentle-shell"));
    assert!(Work::agent(None, " \n ").is_err());
    assert!(Work::agent(None, &"palabra ".repeat(600)).unwrap_err().contains("4096"));
}

#[test]
fn an_explicit_opencode_request_selects_only_a_ready_opencode_profile() {
    let (cloud, mut db) = lab(VM);
    let work = Work::agent(Some("OpenCode"), "Revisa").unwrap();
    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    assert_eq!(plan.job, Job::Agent { profile: "opencode", task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None });
    assert_eq!(plan.target.profile.as_ref().map(|profile| profile.model.as_str()), Some("openai/gpt-test"));
}

#[test]
fn builds_and_agents_of_a_vm_do_not_wait_for_each_other() {
    let (cloud, mut db) = lab(VM);
    cloud.commit(SCRIPT, "// verify\n", "Verificación");
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    start(&cloud, &mut db, &plan).unwrap();
    let build = Work::Build { level: "release" };
    let plan = ask(&cloud, &mut db, &build, None).unwrap();
    assert_eq!((plan.machine(), &plan.job), ("nube-compila", &Job::Build { level: "release" }));
    let r = start(&cloud, &mut db, &plan).unwrap();
    assert_eq!(open(&db, &cloud.project).unwrap().len(), 2);
    let busy = ask(&cloud, &mut db, &build, None).unwrap_err();
    assert!(busy.contains("ocupada") && busy.contains(&r.id()[..8]), "{busy}");
    assert_eq!(transfers::FILES.len(), 5);
}

#[test]
fn per_run_model_and_effort_require_node_capability_and_travel_in_agent_spec() {
    let (cloud, mut db) = lab(VM);
    // Matching the VM's default model without effort keeps v1 compatibility on older nodes.
    let same_default = Work::agent(Some("codex"), "Revisa").unwrap()
        .with_launch(Some("gpt".into()), None, None).unwrap();
    let plan = ask(&cloud, &mut db, &same_default, None).unwrap();
    assert_eq!(plan.job, Job::Agent { profile: "codex", task: "Revisa".into(), handoff: None, model: None, effort: None, mode: None });

    // A different model or an explicit effort fails closed on nodes without `agent_launch_options`.
    let custom = Work::agent(Some("codex"), "Revisa").unwrap()
        .with_launch(Some("gpt-6.3-astra".into()), Some("xhigh".into()), None).unwrap();
    let why = ask(&cloud, &mut db, &custom, None).unwrap_err();
    assert!(why.contains("modelo o esfuerzo") && why.contains("no se envió nada"), "{why}");

    // With `agent_launch_options`, the chosen model and effort travel inside `AgentSpec`.
    cloud.caps.borrow_mut().push(OPTIONS_CAPABILITY);
    let plan = ask(&cloud, &mut db, &custom, None).unwrap();
    assert_eq!(plan.job, Job::Agent {
        profile: "codex",
        task: "Revisa".into(),
        handoff: None,
        model: Some("gpt-6.3-astra".into()),
        effort: Some("xhigh".into()),
        mode: None,
    });
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let started = std::cell::RefCell::new(None);
    let _r = cloud.with(|io| {
        let request = |dir: &Path, machine: &Machine, body: &Value| {
            if body["op"] == "agent_start" { *started.borrow_mut() = body["spec"].as_str().map(str::to_owned); }
            (io.request)(dir, machine, body)
        };
        launch(&mut db, &repo, &plan, &Io { events: None, now: io.now, request: &request, wait: io.wait, say: io.say })
    }).unwrap();
    let wire = started.take().unwrap();
    let spec = aether_run::agent::AgentSpec::parse(wire.as_bytes()).unwrap();
    assert_eq!((spec.model.as_deref(), spec.effort.as_deref()), (Some("gpt-6.3-astra"), Some("xhigh")));
}

#[test]
fn warm_survey_reuses_fresh_probe_and_sources_and_invalidates_on_commit_change() {
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push(OPTIONS_CAPABILITY);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let slot = WarmSurvey::start("sel-1".into());
    cloud.with(|io| warm_survey(&mut db, &repo, &cloud.project, Some("codex"), io, &slot));
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "sources nube"]);

    // Subsequent prepare on the same commit reuses the warmed survey with zero extra SSH calls, even for another agent/model.
    cloud.seen.take();
    let work = Work::agent(Some("claude"), "Revisa").unwrap()
        .with_launch(Some("claude-opus-5-6".into()), Some("high".into()), None).unwrap();
    let plan = cloud.with(|io| prepare_with_warm(&mut db, &repo, &cloud.project, &work, None, io, Some(&slot))).unwrap();
    assert!(cloud.seen.borrow().is_empty(), "warmed survey should avoid duplicate SSH roundtrips: {:?}", *cloud.seen.borrow());
    assert_eq!(plan.machine(), "nube");

    // A new local commit invalidates the warmed survey and runs a fresh probe+sources check.
    cloud.commit("extra.txt", "nuevo\n", "Nuevo commit");
    let _plan2 = cloud.with(|io| prepare_with_warm(&mut db, &repo, &cloud.project, &work, None, io, Some(&slot))).unwrap();
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "sources nube"]);
}

#[test]
fn warm_survey_reuses_probe_for_second_concurrent_agent_when_node_supports_concurrency() {
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push(OPTIONS_CAPABILITY);
    cloud.caps.borrow_mut().push(aether_run::agent::CONCURRENCY_CAPABILITY);
    let first = Work::agent(Some("claude"), "Primera tarea").unwrap();
    let p1 = ask(&cloud, &mut db, &first, None).unwrap();
    assert!(p1.concurrent);
    let _r1 = start(&cloud, &mut db, &p1).unwrap();

    cloud.seen.take();
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let slot = WarmSurvey::start("sel-concurrent".into());
    cloud.with(|io| warm_survey(&mut db, &repo, &cloud.project, Some("claude"), io, &slot));
    assert_eq!(*cloud.seen.borrow(), ["hello nube", "probe nube", "sources nube"]);

    cloud.seen.take();
    let second = Work::agent(Some("claude"), "Segunda tarea").unwrap()
        .with_launch(Some("claude-opus-5-6".into()), Some("high".into()), None).unwrap();
    let p2 = cloud.with(|io| prepare_with_warm(&mut db, &repo, &cloud.project, &second, None, io, Some(&slot))).unwrap();
    assert!(cloud.seen.borrow().is_empty(), "warmed survey should be reused for concurrent agent: {:?}", *cloud.seen.borrow());
    assert!(p2.concurrent);
    assert_eq!(p2.machine(), "nube");
}

#[test]
fn concurrent_agents_run_in_parallel_on_same_project_and_balance_across_accounts() {
    const ACCOUNTS: &[Account] = &[
        ("nube", HOST, Role::Agent, &[("claude", "opus")]),
        ("nube-2", HOST, Role::Agent, &[("claude", "opus")]),
    ];
    let (cloud, mut db) = lab(ACCOUNTS);
    cloud.caps.borrow_mut().push(aether_run::agent::CONCURRENCY_CAPABILITY);
    let work = Work::agent(Some("claude"), "Trabaja en paralelo").unwrap();

    let p1 = ask(&cloud, &mut db, &work, None).unwrap();
    assert!(p1.concurrent);
    let r1 = start(&cloud, &mut db, &p1).unwrap();
    assert_eq!(r1.id(), p1.run_id);

    let p2 = ask(&cloud, &mut db, &work, None).unwrap();
    assert_ne!(p2.machine(), p1.machine(), "second concurrent agent should spread to idle account");
    let r2 = start(&cloud, &mut db, &p2).unwrap();
    assert_ne!(r1.id(), r2.id());

    let p3 = ask(&cloud, &mut db, &work, None).unwrap();
    let r3 = start(&cloud, &mut db, &p3).unwrap();
    assert_eq!(open(&db, &cloud.project).unwrap().len(), 3);
    assert_ne!(r3.id(), r1.id());
    assert_ne!(r3.id(), r2.id());
}

#[test]
fn queued_build_survives_long_queue_wait_without_timeout_and_reports_position() {
    let (cloud, mut db) = lab(VM);
    cloud.caps.borrow_mut().push(aether_run::BUILD_QUEUE_CAPABILITY);
    cloud.commit(SCRIPT, "// verify\n", "Verificación");
    let work = Work::Build { level: "full" };

    let plan = ask(&cloud, &mut db, &work, None).unwrap();
    assert!(plan.concurrent);
    assert_eq!(plan.build_queue_active, Some(0));

    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let begun = cloud.now.get();
    let spec_sha = std::cell::RefCell::new(String::new());
    let request = |_: &Path, machine: &Machine, body: &Value| {
        if body["op"] == "start" {
            assert_eq!(body["queue"], true);
            *spec_sha.borrow_mut() = body["spec_sha"].as_str().unwrap().to_owned();
            return Ok(json!({
                "rid": body["rid"], "ok": true, "result": {
                    "run": body["run"], "attempt": 1, "epoch": body["epoch"],
                    "spec_sha": body["spec_sha"], "state": "queued", "duplicate": false,
                    "queue_position": 1, "active_builds": 2, "max_builds": 2
                }
            }));
        }
        if body["op"] == "status" {
            let elapsed = cloud.now.get().saturating_sub(begun);
            if elapsed < 45 * MINUTES {
                return Ok(json!({
                    "rid": body["rid"], "ok": true, "result": {
                        "run": body["run"], "attempt": 1, "epoch": body["epoch"],
                        "spec_sha": *spec_sha.borrow(), "state": "queued",
                        "outcome": null, "exit_code": null,
                        "queue_position": 1, "active_builds": 2, "max_builds": 2
                    }
                }));
            }
            if elapsed < 55 * MINUTES {
                return Ok(json!({
                    "rid": body["rid"], "ok": true, "result": {
                        "run": body["run"], "attempt": 1, "epoch": body["epoch"],
                        "spec_sha": *spec_sha.borrow(), "state": "running",
                        "outcome": null, "exit_code": null
                    }
                }));
            }
            return Ok(json!({
                "rid": body["rid"], "ok": true, "result": {
                    "run": body["run"], "attempt": 1, "epoch": body["epoch"],
                    "spec_sha": *spec_sha.borrow(), "state": "ended",
                    "outcome": "ok", "exit_code": 0, "active_secs": 600
                }
            }));
        }
        cloud.reply(machine, body)
    };

    let r = cloud.with(|io| launch(&mut db, &repo, &plan, &Io { request: &request, ..*io })).unwrap();
    assert_eq!(doing(&r), "en cola (posición 1, 2/2 en curso)");
    let end = cloud.with(|io| follow(&mut db, &repo, &cloud.project, r.id(), &Io { request: &request, ..*io })).unwrap();
    let End::Done(done) = end else { panic!("queued build should finish cleanly without timing out") };
    assert_eq!(done.outcome, Some(Outcome::Passed));
    assert!(cloud.said.borrow().iter().any(|s| s == "en cola (posición 1, 2/2 en curso)"));
}

#[test]
fn responding_vm_with_uncertain_status_returns_unconfirmed_not_silent() {
    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    // The VM stays reachable and replies `uncertain` (e.g., older node after terminal/worker stopped).
    cloud.then(0, "uncertain");
    let end = watch(&cloud, &mut db, &r);
    let End::Unconfirmed { record, deadline_passed } = end else {
        panic!("a reachable VM replying uncertain must return End::Unconfirmed, not End::Silent");
    };
    assert_eq!(record.phase, Phase::Uncertain);
    assert!(!deadline_passed);

    // Jump past the 4h permit deadline while the VM still replies `uncertain`.
    cloud.now.set(record.plan.run.permit.deadline_ms + LATE_MS + 1_000);
    let end = watch(&cloud, &mut db, &record);
    let End::Unconfirmed { deadline_passed, .. } = end else {
        panic!("past-deadline uncertain on a reachable VM must return End::Unconfirmed");
    };
    assert!(deadline_passed);
}

#[test]
fn agent_permit_elapsed_closes_as_failed_without_false_silence() {
    let (cloud, mut db) = lab(VM);
    let plan = ask(&cloud, &mut db, &Work::agent(None, "Revisa").unwrap(), None).unwrap();
    let r = start(&cloud, &mut db, &plan).unwrap();
    cloud.then(0, "running");
    cloud.then(10, "permit_elapsed");
    let End::Done(done) = watch(&cloud, &mut db, &r) else { panic!("permit_elapsed closes the run") };
    assert_eq!((done.phase, done.outcome), (Phase::Ended, Some(Outcome::Failed)));
    assert!(continuity::permit_timeout(&done));
}
