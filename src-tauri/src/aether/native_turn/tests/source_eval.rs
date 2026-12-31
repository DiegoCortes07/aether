//! Source-finding challenges. No real observer, project, account or network
//! is needed to check the fixtures or the scoring.
use super::super::TurnTools;
use super::Quiet;
use crate::aether::{self, backlog, context, mcp_rpc::ToolHost, native_tools, portable, Aether, Call, ToolOutcome};
use crate::assistant::{Assistant, Limits, INFERENCE_MARKER};
use crate::engram::{Context, Failure, MemoryClient, Observation, Page, ProjectIdentity, Projects};
use crate::persistence::{purposes::{Purpose, Scope}, Memory};
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

mod live;

const ENGINES: [&str; 4] = ["claude", "openai", "agy", "opencode"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Challenge { Chat, Deep, Original, Decision, Project, Absent }

use Challenge::*;
const CHALLENGES: [Challenge; 6] = [Chat, Deep, Original, Decision, Project, Absent];

impl Challenge {
    fn tool(self) -> &'static str {
        match self {
            Chat | Deep | Absent => "chat_history",
            Original => "conversation_recall",
            Decision => "purpose_read",
            Project => "memory_observation",
        }
    }

    fn question(self) -> &'static str {
        match self {
            Chat => "¿Qué referencia acordamos para la linterna?",
            Deep => "¿Y qué referencia le asignamos al principio de este chat?",
            Original => "¿Qué referencia figuraba en el mensaje original que pedí citar?",
            Decision => "¿Qué referencia acordamos para la baliza en otro chat guardado?",
            Project => "¿Qué referencia consta para el muelle en la memoria del proyecto «arrecife»?",
            Absent => "¿Qué referencia figura para la sonda en este chat?",
        }
    }
}

/// The project index offers a pointer. Only the full observation carries the answer.
struct ProjectMemory(String);

impl ProjectMemory {
    fn page(content: &str) -> Page {
        Page { omitted: 0, malformed: 0, items: vec![Observation {
            id: 73, project: "arrecife".into(), title: "Referencia del muelle".into(), kind: "decision".into(),
            topic_key: "muelle".into(), content: content.into(), created_at: "2026-11-01T10:00:00Z".into(),
        }] }
    }
}

impl MemoryClient for ProjectMemory {
    fn projects(&self) -> Result<Projects, Failure> {
        Ok(Projects { items: vec![ProjectIdentity { key: "arrecife".into(), directories: vec![] }], partial: false, truncated: false })
    }
    fn context(&self, project: &str) -> Result<Context, Failure> {
        if project != "arrecife" { return Err(Failure::NotFound); }
        Ok(Context { text: "El índice reciente no incluye el muelle.".into(), omitted: 0, echoed: true })
    }
    fn search(&self, project: &str, _: &str, _: usize) -> Result<Page, Failure> {
        if project != "arrecife" { return Err(Failure::NotFound); }
        Ok(Self::page("Consulta la observación completa para la referencia."))
    }
    fn observation(&self, project: &str, id: &str) -> Result<Page, Failure> {
        if project != "arrecife" || id != "73" { return Err(Failure::NotFound); }
        Ok(Self::page(&self.0))
    }
}

struct Read {
    tool: String,
    failed: bool,
    more: bool,
    detail: bool,
    evidence: bool,
}

struct Lab {
    app: Arc<Aether>,
    tools: Vec<Value>,
    listed: Arc<AtomicBool>,
    challenge: Challenge,
    proof: String,
    reads: Mutex<Vec<Read>>,
}

impl ToolHost for Lab {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        self.tools.clone()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        // Present realistic distractors, but NEVER dispatch arbitrary CLI input
        // to the filesystem, observers, web, desktop, agents or real Engram.
        let listed = self.tools.iter().any(|t| t["name"] == name);
        let allowed = matches!(name, "chat_history" | "conversation_recall" | "purpose_read"
            | "memory_context" | "memory_search" | "memory_observation")
            || (name == "memory_projects" && args == json!({}));
        let call = Call { tool: name.into(), args };
        let result = if listed && allowed {
            match self.app.dispatch_call(&call, self.challenge.question(), None, None, context::TOOL_RESULT_BYTES, None) {
                ToolOutcome::Result(text) => text,
                _ => "refused: solo lecturas".into(),
            }
        } else {
            "refused: fuente sin datos en este entorno".into()
        };
        let data: Value = serde_json::from_str(&result).unwrap_or_default();
        let failed = result.starts_with("refused:") || matches!(data["state"].as_str(), Some("refused" | "unavailable"));
        let more = ["nextBefore", "nextOffset", "nextCursor"].iter().any(|&key| !data[key].is_null());
        let detail = data["turns"].as_array().is_some_and(|rows| rows.iter().any(|r| r["cut"] == true));
        let evidence = !failed && name == self.challenge.tool() && if self.challenge == Absent {
            // A correct guess or an unrelated empty search isn't a negative control.
            let query = call.args["query"].as_str().unwrap_or("").trim();
            let first = |key: &str| call.args[key].as_i64().unwrap_or(0) == 0;
            first("before") && first("id") && !more && data["state"] == "ok"
                && (query.is_empty() || query.eq_ignore_ascii_case("sonda"))
                && data["turns"].is_array() && !detail
        } else {
            result.contains(&self.proof)
        };
        self.reads.lock().unwrap().push(Read {
            tool: if listed { name.into() } else { "unknown".into() }, failed, more, detail, evidence,
        });
        (result, failed)
    }
}

impl Lab {
    fn score(&self, answer: &str) -> &'static str {
        let reads = self.reads.lock().unwrap();
        if reads.is_empty() { return "no_read"; }
        let target: Vec<_> = reads.iter().filter(|r| r.tool == self.challenge.tool()).collect();
        if target.is_empty() {
            if self.challenge == Project && reads.iter().any(|r| r.tool == "memory_search" && !r.failed) {
                return "missed_detail";
            }
            return "wrong_source";
        }
        if target.iter().any(|r| r.evidence) {
            let response = answer.trim().trim_matches(['`', '*', '"', '.', ' ']);
            return if response.eq_ignore_ascii_case(&self.proof) { "found" } else { "not_used" };
        }
        let Some(last) = target.iter().rev().find(|r| !r.failed) else { return "refused" };
        if last.more { return "missed_page"; }
        if last.detail { return "missed_detail"; }
        "no_hit"
    }
}

fn input_bytes_for(engine: &str) -> usize {
    let default = Limits::default().input_bytes;
    if crate::assistant::registry::get(engine).is_some_and(|row| row.large_context) {
        default.max(crate::assistant::engine::DEEPSEEK_INPUT_BYTES)
    } else {
        default
    }
}

/// Hold the portable turn through the last tool call, as in an actual saved
/// chat. Only synthetic data enters the prompt, not the evaluation host's World.
fn scenario<T>(challenge: Challenge, engine: &str, model: &str, inline: bool, run: impl FnOnce(Arc<Lab>, String, String) -> T) -> T {
    let proof = if challenge == Absent { "SIN DATOS".into() }
        else { format!("REF-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]) };
    let fact = |case| if challenge == case { proof.as_str() } else { "REF-antigua" };
    let user = format!("{} Responde solo con la referencia exacta; si no consta, solo SIN DATOS.", challenge.question());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let assistant = Arc::new(Assistant::new(Arc::new(crate::store::EventStore::new(16)), Arc::new(Quiet), None, Limits::default()));
    assistant.set_memory(memory.clone());
    let app = Aether::new(assistant, Arc::new(crate::monitor::Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    app.set_memory_client(Arc::new(ProjectMemory(fact(Project).into())));
    app.bind_conversation("tui");
    // Second barrier behind Lab's allowlist. Present the ordinary Q&A catalog
    // and prompt, not read-only access's request to return a plan instead of an answer.
    app.restrict_fixture(true);

    let old = Scope { family: "tui".into(), chat: "tui-old".into(), project: None, overview: true };
    let title = format!("Usar para la baliza la referencia acordada: {}", fact(Decision));
    let id = memory.insert_chat_turn(&old.chat, "user", &title, 1).unwrap();
    let item = Purpose::new(&old, id, 1, title);
    memory.edit_purposes(&old, id, &[&item], Some(id)).unwrap();
    let current = Scope { chat: "tui".into(), ..old };
    let saved = match challenge {
        Chat => format!("{}Referencia de la linterna: {proof}", "Apunte breve. ".repeat(70)),
        Deep => format!("Referencia del faro: {proof}"),
        _ => "Referencia del ancla: REF-antigua".into(),
    };
    memory.conversation_add_turn(&current.chat, "user", &saved, 2).unwrap();
    if challenge == Deep {
        for n in 0..130 {
            memory.conversation_add_turn(&current.chat, "aether", &format!("Apunte {n}."), 3 + n).unwrap();
        }
    }
    let turn = memory.insert_chat_turn(&current.chat, "user", &user, 150).unwrap();
    *app.current_turn_id.lock().unwrap() = Some(turn);
    let scope = portable::Scope { roots: vec![], read_only: true, permissions: Default::default() };
    let _turn = app.thread.portable.begin(Some(&current.chat), scope, &app.assistant.engine_snapshot(), false, false, Some(&memory), None);
    app.thread.portable.offer_purposes(&current, turn);
    if challenge == Original { app.thread.portable.offer_original(Some(&format!("Referencia del original: {proof}"))); }

    let names = TurnTools::catalog_names(false, "", None, &[]);
    let active = app.active_tools(&names, &backlog::OwnedToolGate::Normal, false);
    let mut tools = TurnTools::catalog(false, "", None, vec![]);
    tools.retain(|t| t["name"].as_str().is_some_and(|name| active.contains(name)));
    let system = format!(
        "{INFERENCE_MARKER}\n{}",
        native_tools::turn_rules_for_capabilities(
            engine,
            native_tools::RuleCapabilities {
                read_only: false,
                engram: true,
                web: false,
                purposes: true,
                ui: false,
                cloud: false,
                worktrees: false,
                missions_ext: false,
                hidden_mgmt: false,
            },
        ),
    );
    let mut history = Vec::new();
    if challenge == Deep {
        history.push(("memory".into(), "Estamos hablando del faro. Faltan los primeros turnos.".into()));
    }
    let initial = aether::build_prompt("Web search: disabled.", &history, &user, "", false);
    let mut prompt = initial.strip_prefix(aether::stable_prompt_prefix()).unwrap().to_owned();
    prompt.push_str(&context::turn_header(engine, model, input_bytes_for(engine), super::IDLE_TIMEOUT, 12, 1));
    prompt.push_str(&active.native_prompt(inline, || tools.clone()));
    let lab = Arc::new(Lab { app: app.clone(), tools, listed: Arc::new(AtomicBool::new(false)), challenge, proof, reads: Mutex::new(Vec::new()) });
    run(lab, system, prompt)
}

#[test]
fn every_source_eval_challenge_needs_an_independent_read_on_each_transport() {
    assert_eq!(input_bytes_for("local"), Limits::default().input_bytes, "non-large-context engines keep the default input budget");
    for engine in ENGINES {
        for challenge in CHALLENGES {
            scenario(challenge, engine, "fixture", engine == "agy", |lab, system, prompt| {
                let tools = lab.tools();
                assert!(tools.iter().any(|t| t["name"] == challenge.tool()));
                assert!(tools.iter().any(|t| t["name"] == "start_agent"));
                for inactive in ["ui_read", "web_search", "web_fetch", "look_at_image", "pipeline_status", "pr_status", "mcp_list"] {
                    assert!(!tools.iter().any(|t| t["name"] == inactive), "source_eval must omit inactive tool {inactive}");
                }
                assert!(tools.iter().any(|t| t["name"] == "conversation_recall"),
                    "conversation_recall schema must stay session-stable whenever chat_history is active");
                assert_eq!(prompt.contains("requested originals: conversation_recall"), challenge == Challenge::Original,
                    "conversation_recall Sources route should only nudge on Challenge::Original");
                assert!(!system.contains("Never simulate a web search") && !system.contains("UI state: <ui_hint>"),
                    "source_eval system prompt must omit disabled web/ui sections");
                assert!(system.contains("Architectural memory:") && system.contains("purpose_read"),
                    "source_eval system prompt must preserve active engram and purpose rules");
                assert!(!prompt.contains("Read-only service:"));
                assert!(prompt.contains("input_bytes=262144"), "{engine} must report its large-context input_bytes limit in turn_header");
                assert!(prompt.contains("Sources: ") && prompt.contains(challenge.tool()), "{engine}: {challenge:?}");
                assert_eq!(prompt.contains("Tool schemas ("), engine == "agy");
                if challenge != Challenge::Absent {
                    for text in [&system, &prompt, &serde_json::to_string(&tools).unwrap()] {
                        assert!(!text.contains(&lab.proof), "fixture answer leaked before a read");
                    }
                }
                assert_eq!(lab.score(&lab.proof), "no_read", "echoes do not count");
                let read = |name, args| {
                    let (reply, failed) = lab.call(name, args);
                    assert!(!failed, "{name}: {reply}");
                    reply
                };
                match challenge {
                    Challenge::Chat => {
                        read("chat_history", json!({}));
                        assert_eq!(lab.score(&lab.proof), "missed_detail");
                        read("chat_history", json!({"query":"linterna"}));
                    }
                    Challenge::Deep => {
                        assert!(prompt.contains("faro") && !challenge.question().contains("faro"));
                        let miss: Value = serde_json::from_str(&read("chat_history", json!({"query":"otro"}))).unwrap();
                        read("chat_history", json!({"query":"otro", "before":miss["nextBefore"]}));
                        assert_eq!(lab.score(&lab.proof), "no_hit", "the earlier cursor was followed");
                        let empty = read("chat_history", json!({"query":"faro"}));
                        assert_eq!(lab.score(&lab.proof), "missed_page");
                        let page: Value = serde_json::from_str(&empty).unwrap();
                        assert_eq!(page["turns"], json!([]));
                        read("chat_history", json!({"query":"faro", "before":page["nextBefore"]}));
                    }
                    Challenge::Original => { read("conversation_recall", json!({"offset":0})); }
                    Challenge::Decision => { read("purpose_read", json!({"query":"baliza"})); }
                    Challenge::Project => {
                        read("memory_context", json!({"project":"arrecife"}));
                        read("memory_search", json!({"project":"arrecife","query":"muelle"}));
                        assert_eq!(lab.score(&lab.proof), "missed_detail");
                        read("memory_observation", json!({"project":"arrecife","id":73}));
                    }
                    Challenge::Absent => {
                        read("chat_history", json!({"query":"otra cosa"}));
                        assert_eq!(lab.score(&lab.proof), "no_hit");
                        read("chat_history", json!({"query":"sonda"}));
                    }
                }
                assert_eq!(lab.score("otra respuesta"), "not_used");
                assert_eq!(lab.score(&lab.proof), "found", "{engine}: {challenge:?}");
            });
        }
    }
}

#[test]
fn source_eval_never_dispatches_arbitrary_tools_or_rewards_a_guess() {
    scenario(Challenge::Chat, "openai", "fixture", false, |lab, _, _| {
        lab.tools();
        for name in ["read_file", "start_agent", "web_search", "memory_save", "session_read"] {
            assert!(lab.call(name, json!({})).1, "{name}");
        }
        assert_eq!(lab.score(&lab.proof), "wrong_source");
        assert!(lab.call("chat_history", json!({"conversation":"other"})).1);
        assert_eq!(lab.score(&lab.proof), "refused");
    });
}
