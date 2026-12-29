//! Capture the actual request sent by `say_scoped`. Scripted replies are fixtures, not model evaluations.
use super::super::*;
use crate::assistant::{Limits, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::Memory;
use crate::store::EventStore;
use serde_json::json;
use std::collections::VecDeque;

const RESEARCHER: &str = "research-4729";
const VISUAL: &str = "visual-8351";
const PROJECT: &str = "investigar-modelos-integrables";
const DOCUMENT: &str = "docs/perf/integracion-de-modelos-externos.md";
const INTRO: &str = "¿Qué investigó el agente inactivo de Gentle Shell de investigar-modelos-integrables?";
const COMPARISON: &str = "¿Implementarlo chocaría con la integración nativa de AGY?";
const CORRECTION: &str = "me refiero al modelo de gentle shell, el que hizo la investigacion";

struct Script {
    replies: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "fixture".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let response = self.replies.lock().unwrap().pop_front().expect("unexpected model step");
        Ok(ProviderReply { response, model: self.model(), usage: None })
    }
}

struct Fixture {
    root: PathBuf,
    aether: Arc<Aether>,
    script: Arc<Script>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for file in ["research.jsonl", "visual.jsonl"] { let _ = std::fs::remove_file(self.root.join(file)); }
        let _ = std::fs::remove_dir(&self.root);
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with_sessions(false)
    }

    fn with_sessions(active: bool) -> Self {
        let root = std::env::temp_dir().join(format!("aether-continuity-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let store = Arc::new(EventStore::new(16));
        for (id, file, project, task) in [
            (RESEARCHER, "research.jsonl", PROJECT, format!("Investiga integrar modelos externos; entrega {DOCUMENT}")),
            (VISUAL, "visual.jsonl", "propuestas-visuales", "Propón diseños para el panel".into()),
        ] {
            let cwd = root.join(project).to_string_lossy().into_owned();
            let records = [
                json!({"type":"session", "id":id, "cwd":cwd}),
                json!({"type":"message", "id":"m1", "message":{"role":"user", "timestamp":1000, "content":[{"type":"text", "text":task}]}}),
            ];
            std::fs::write(root.join(file), format!("{}\n{}\n", records[0], records[1])).unwrap();
            let now = crate::collector::now_ms();
            let start = if active { now - u64::from(id == RESEARCHER) * 1000 } else { 1_000 };
            for (ts, kind) in [(start, Kind::Prompt), (2_000, Kind::SessionEnd)] {
                if active && kind == Kind::SessionEnd { continue; }
                let mut event = AgentEvent::new(Agent::Claude, id, ts, kind);
                event.source = Some("gentle-shell".into());
                event.project = Some(cwd.clone());
                if kind == Kind::Prompt {
                    event.text = Some(task.clone());
                    event.model = Some(if id == RESEARCHER { "fixture-research-model" } else { "fixture-visual-model" }.into());
                }
                store.push(event);
            }
        }
        let script = Arc::new(Script { replies: Mutex::default(), prompts: Mutex::default() });
        let assistant = Arc::new(Assistant::new(store, script.clone(), None, Limits::default()));
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        memory.aether_add_root(root.to_str().unwrap(), 1).unwrap();
        assistant.set_memory(memory);
        let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}), Arc::new(workspace::SystemRunner), Duration::from_millis(100));
        *aether.transcript_roots.lock().unwrap() = Some(vec![root.clone()]);
        Self { root, aether, script }
    }

    fn turn(&self, user: &str, read: Option<&str>, say: &str, selected: Option<&str>) -> Vec<String> {
        let before = self.script.prompts.lock().unwrap().len();
        let mut replies = self.script.replies.lock().unwrap();
        assert!(replies.is_empty());
        if let Some(id) = read {
            replies.push_back(json!({"say":"Leo la sesión.", "calls":[{"tool":"session_read", "args":{"source":"pi", "sessionId":id, "view":"index"}}]}).to_string());
        }
        replies.push_back(json!({"say":say}).to_string());
        drop(replies);
        self.aether.say_scoped(user, false, selected).unwrap();
        let prompts = self.script.prompts.lock().unwrap()[before..].to_vec();
        assert_eq!(prompts.len(), if read.is_some() { 2 } else { 1 });
        prompts
    }

    fn establish_research(&self) {
        let prompts = self.turn(INTRO, Some(RESEARCHER), &format!("Investigó la integración de modelos externos en {DOCUMENT}."), None);
        assert!(prompts[1].contains(DOCUMENT));
    }
}

fn world(prompt: &str) -> &str { super::section(prompt, "world") }
fn history(prompt: &str) -> &str { super::section(prompt, "history") }
fn rules(prompt: &str) -> &str { prompt.split_once("<history>\n").unwrap().0 }

#[test]
fn shared_rules_choose_terminal_friendly_visual_answers_without_inventing_data() {
    let rules = super::super::stable_prompt_prefix();
    for guidance in [
        "proactively choose the clearest way to show this answer",
        "a compact Markdown table",
        "inventories, verifications, requirements, progress updates and compliance checklists",
        "one row per item with its status",
        "Elemento | Recibido",
        "Constelación de bienvenida | Sí",
        "only when the underlying values and labels are actually available",
        "exactly the observed agent, task and state",
        "Do not invent, infer or normalize missing values or states into facts",
        "When a visual format would add noise or data is insufficient, answer in concise prose instead",
    ] {
        assert!(rules.contains(guidance), "missing presentation guidance: {guidance}");
    }
}

#[test]
fn agent_progress_follows_the_last_mention_instead_of_the_newest_session_or_cursor() {
    for (question, answer) in [
        ("Háblame del agente de investigar-modelos-integrables.", "Está revisando opciones."),
        ("¿Quién está revisando opciones?", "El agente de investigar-modelos-integrables."),
    ] {
        let f = Fixture::with_sessions(true);
        f.turn("Háblame de propuestas-visuales.", Some(VISUAL), "Está diseñando el panel.", None);
        f.turn(question, None, answer, Some(VISUAL));
        f.aether.set_prefetch(true);
        let prompts = f.turn("¿Y cómo va?", Some(RESEARCHER), "Respuesta de prueba.", Some(VISUAL));
        assert!(!prompts[0].contains("already read"), "an ordinary question chooses its own reads: {}", prompts[0]);
        let evidence = super::section(&prompts[1], "tool_results");
        assert!(evidence.contains(DOCUMENT), "missing the requested agent's task: {evidence}");
        assert!(!evidence.contains("Propón diseños"), "the unrelated agent was read: {evidence}");
        let reference = world(&prompts[0]).split_once("## Agent status reference").unwrap().1.lines().nth(1).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(reference).unwrap(), json!({"source":"pi", "sessionId":RESEARCHER}));
    }
}

#[test]
fn agent_progress_does_not_inherit_a_comparison_or_override_a_new_subject() {
    for (prior, current) in [
        ("Compara investigar-modelos-integrables con propuestas-visuales.", "¿Cómo va ese agente?"),
        ("Háblame del agente de investigar-modelos-integrables.", "¿Cómo va el agente de propuestas-visuales?"),
    ] {
        let f = Fixture::with_sessions(true);
        f.turn(prior, None, "El de investigar-modelos-integrables investiga modelos.", None);
        let prompts = f.turn(current, None, "Respuesta de prueba.", Some(VISUAL));
        assert!(!world(&prompts[0]).contains("## Agent status reference"));
    }
}

#[test]
fn correction_preserves_the_research_and_pending_comparison() {
    let f = Fixture::new();
    f.turn(INTRO, Some(VISUAL), "El agente de propuestas visuales solo sugirió diseños.", Some(VISUAL));
    let comparison = f.turn(COMPARISON, None, "Ese agente solo hizo propuestas visuales.", Some(VISUAL));
    assert_eq!(focus(&comparison[0]), format!(r#"{{"sessionId":"{VISUAL}","source":"pi"}}"#));
    let prompts = f.turn(CORRECTION, Some(RESEARCHER), "Respuesta de prueba.", Some(VISUAL));
    let prompt = &prompts[0];
    for text in [INTRO, COMPARISON, "El agente de propuestas visuales"] {
        assert!(history(prompt).contains(text), "missing prior context: {text}");
    }
    assert!(prompt.contains(CORRECTION));
    assert!(focus(prompt).contains(VISUAL), "the incorrect first read still owns recorded focus before the repair read");
    let resolved = world(prompt).split_once("## Correction reference").unwrap().1.lines().nth(1).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(resolved).unwrap(), json!({"source":"pi", "sessionId":RESEARCHER}));
    assert!(world(prompt).contains("## Selected session"));
    assert!(rules(prompt).contains("verify any Correction reference with session_read, then resume the pending question with its project and task"));
    let results = super::section(&prompts[1], "tool_results");
    assert!(results.contains(DOCUMENT), "the real session read must return the research task: {results}");
    assert!(!results.contains("notThreadFocus") && !results.contains("actorMismatch"), "the verified researcher is wrongly marked as unrelated: {results}");
    let next = f.turn("¿Y qué entregó?", None, "Respuesta de prueba.", Some(VISUAL));
    assert!(focus(&next[0]).contains(RESEARCHER));
}

#[test]
fn a_literal_model_question_remains_a_model_question() {
    let f = Fixture::new();
    f.establish_research();
    let user = "¿Qué modelo usó el agente de investigar-modelos-integrables?";
    let prompts = f.turn(user, None, "Respuesta de prueba.", None);
    assert!(prompts[0].contains(user));
    let evidence = world(&prompts[0]).split_once("## First-turn observed agent evidence\n").unwrap().1.lines().next().unwrap();
    let evidence: serde_json::Value = serde_json::from_str(evidence).unwrap();
    assert!(evidence.get("agentTree").is_none());
    let researcher = evidence["live"].as_array().unwrap().iter()
        .find(|row| row["sessionId"] == RESEARCHER).unwrap();
    assert_eq!(researcher["model"], "fixture-research-model");
    assert!(rules(&prompts[0]).contains("For literal model questions, give the observed model, not advice"));
}

#[test]
fn an_explicit_topic_change_takes_precedence_over_prior_intent() {
    let f = Fixture::new();
    f.establish_research();
    f.turn(COMPARISON, None, "No pude comprobarlo.", None);
    let user = "Cambiando de tema: ¿qué propuso la sesión visual-8351?";
    let prompts = f.turn(user, Some(VISUAL), "Propuso diseños para el panel.", None);
    assert!(prompts[0].contains(user));
    assert!(history(&prompts[0]).contains(COMPARISON));
    assert!(!world(&prompts[0]).contains("a follow-up means it"), "the old research focus is presented as an instruction despite the explicitly new topic");
    assert!(rules(&prompts[0]).contains("A new topic drops old intent"));
    assert!(!super::section(&prompts[1], "tool_results").contains("notThreadFocus"));
    let next = f.turn("¿Y qué entregó?", None, "Respuesta de prueba.", None);
    let focus = world(&next[0]).split_once("## Thread focus").unwrap().1.lines().nth(1).unwrap();
    assert!(focus.contains(VISUAL) && !focus.contains(RESEARCHER), "{focus}");
}

#[test]
fn ambiguity_requires_clarification_not_a_cursor_guess() {
    let f = Fixture::new();
    f.turn("Hay dos agentes de Gentle Shell.", None, "Uno investigó modelos y el otro propuso diseños.", None);
    let prompts = f.turn("¿Qué modelo usó ese agente?", None, "Respuesta de prueba.", Some(VISUAL));
    let prompt = &prompts[0];
    assert!(history(prompt).contains("Uno investigó modelos y el otro propuso diseños."));
    assert!(world(prompt).contains(VISUAL) && world(prompt).contains("2 sessions observed"));
    assert!(world(prompt).contains("## Selected session"));
    assert!(rules(prompt).contains("If ambiguous, ask one clarifying question"));
    assert!(rules(prompt).contains("Use Selected and its known descendants only when the user refers to the selection"));
    assert!(!rules(prompt).contains("carries no Thread focus, focus on that session"), "the global cursor default contradicts the clarification rule");
    assert!(!rules(prompt).contains("that session (its source and id) is the one this conversation is investigating"), "the global focus rule contradicts user intent precedence");
}

fn focus(prompt: &str) -> &str {
    world(prompt).split_once("## Thread focus").unwrap().1.lines().nth(1).unwrap()
}

#[test]
fn a_model_read_cannot_promote_an_unverified_correction() {
    for prior in ["Háblame de un agente.", "Compara investigar-modelos-integrables con propuestas-visuales."] {
        let f = Fixture::new();
        f.turn(prior, Some(VISUAL), "El otro agente propuso diseños.", None);
        let prompts = f.turn(CORRECTION, Some(RESEARCHER), "Respuesta de prueba.", None);
        assert!(!world(&prompts[0]).contains("## Correction reference"));
        assert!(super::section(&prompts[1], "tool_results").contains("notThreadFocus"), "no unique user anchor: {prior}");
        let next = f.turn("¿Y qué entregó?", None, "Respuesta de prueba.", None);
        assert!(focus(&next[0]).contains(VISUAL));
    }
}

#[test]
fn an_ordinary_followup_keeps_the_verified_session_not_the_cursor() {
    let f = Fixture::new();
    f.establish_research();
    let prompts = f.turn("¿Y qué entregó?", Some(VISUAL), "Respuesta de prueba.", Some(VISUAL));
    let focus = world(&prompts[0]).split_once("## Thread focus").unwrap().1.lines().nth(1).unwrap();
    assert!(focus.contains(RESEARCHER) && !focus.contains(VISUAL), "{focus}");
    assert!(!world(&prompts[0]).contains("## Selected session"), "incidental Radar cursor must not leak into an ordinary follow-up");
    let results = super::section(&prompts[1], "tool_results");
    assert!(results.contains("notThreadFocus") && results.contains(RESEARCHER), "{results}");
    let next = f.turn("¿Y qué probó?", None, "Respuesta de prueba.", None);
    let focus = world(&next[0]).split_once("## Thread focus").unwrap().1.lines().nth(1).unwrap();
    assert!(focus.contains(RESEARCHER) && !focus.contains(VISUAL), "{focus}");
}
