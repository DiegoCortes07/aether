//! Which engine answers AETHER's turns, and its single fallback hop.
//!
//! The model of each engine is chosen apart (`models`, `/model`) and frozen with the snapshot of the turn.
//!
//! Choices are `auto`, `claude`, `openai`, `deepseek`, `agy` and `opencode`, with fallback on or off. Claude, OpenAI and
//! OpenCode (the Claude Code, Codex and OpenCode CLIs, T4) answer with the user's own session under the answer-only contract
//! of their providers.
//! `auto` means ready DeepSeek, otherwise AGY when its CLI is there, otherwise the ready one of Claude then OpenAI
//! (`auto_chain`; AGY again when none is). A failing engine hands the same prompt to the legacy fallback target at most
//! once per call, never on a cancel; `auto` on a CLI engine hops only to the next ready CLI engine. Direct APIs are explicit IDs; their fallback can only be the legacy auto target.
//! The caller keeps the engine that worked for the rest of the turn so a flaky
//! engine is not asked again after every step. Nothing changes silently: every call says which engine answered and
//! why it was not the first choice.

use super::*;
use crate::assistant::models;

/// Large prompt budget of every engine a turn can run on: DeepSeek, AGY, the direct APIs and the Claude Code and Codex
/// CLIs all serve large-context models. The CLIs kept 64 KiB until 2026-11-27: beside the rules that left room for about
/// one page of a file, so a question about how a project works could not be read across its files.
pub(crate) const DEEPSEEK_INPUT_BYTES: usize = 256 * 1024;
/// What a turn says when the chosen CLI engine was not wired into this client (the terminal wires both).
pub(crate) const NOT_WIRED: &str = "Proveedor no disponible en este cliente.";
const READINESS_UNCHECKED: &str = "Disponibilidad no comprobada.";

/// The effort AETHER's own turns use on `engine` when the user saved none (odd/tasks/aether-haiku-latency-live-detection.md
/// S6). Haiku is the fast model: at low effort its answers kept their coverage and took half the time (a final answer of
/// 2,300 output tokens at the CLI's own default came down to about 720). `None` leaves the provider's own default, as
/// before; the launch advice keeps the model table's default (`models::default_effort`), this is only for AETHER.
/// The table's spelling of `model` for `engine`, or the typed name itself for the free-text engine (`local`), when it is acceptable.
fn accepted_model<'a>(engine: &str, model: &'a str) -> Result<&'a str, String> {
    if models::is_free(engine) { return models::is_valid(engine, model).then_some(model).ok_or_else(|| "Modelo desconocido".to_owned()); }
    models::find(engine, model).ok_or_else(|| "Modelo desconocido".to_owned())
}

fn turn_effort(engine: &str, model: &str) -> Option<&'static str> {
    (registry::get(engine).is_some_and(|e| e.models == models::Catalogue::Claude) && model.starts_with("claude-haiku-")).then_some("low")
}

/// Adaptive reasoning effort for ordinary routine/action chat turns and scoped read-only observations
/// when the user did not save an explicit `/effort` for `engine` and the turn is neither `deep`
/// nor a file review (`EngineSnapshot::is_deeper`). Never overrides an explicit `/effort` and
/// never upgrades models whose own default is `none` (e.g. DeepSeek non-thinking).
pub(crate) fn routine_turn_effort(engine: &str, model: &str, _scoped_observation: bool) -> Option<&'static str> {
    if models::effort_is_in_model(engine) || models::default_effort(engine, model) == Some("none") {
        return None;
    }
    if let Some(level) = models::find_effort(engine, model, "low") {
        return Some(level);
    }
    // Codex models without an explicit effort table (empty default, `"default"`, `"gpt-6.3-astra"`,
    // or newly discovered `models_cache.json` entries whose levels were not enumerated) still step
    // down to `"low"` on routine turns unless they explicitly default to `"none"`.
    if engine == "openai" && (matches!(model, "" | "default" | "gpt-6.3-astra") || models::efforts_for(engine, model).is_empty()) {
        return Some("low");
    }
    // OpenCode checks effort support dynamically against the live ACP session's `configOptions`
    // (`supports_effort`), so models without `"low"` (e.g. non-thinking models) skip it cleanly.
    if engine == "opencode" && !model.is_empty() {
        return Some("low");
    }
    None
}

/// For engines whose effort is encoded in the model id (AGY), returns the `low`-effort sibling
/// model for routine/scoped turns when the user has not explicitly pinned a model/effort.
pub(crate) fn scoped_observation_model(engine: &str, model: &str) -> Option<&'static str> {
    if !models::effort_is_in_model(engine) { return None; }
    if let Some(sibling) = models::with_effort(engine, model, "low") {
        return (sibling != model).then_some(sibling);
    }
    // Fallback when live AGY discovery includes a sibling display format that suppresses
    // `agy_levels`: strictly validate against `models::find` so only a known listed/seeded
    // `-low` model id can ever be returned.
    let (base, level) = models::split_agy_model_effort(model)?;
    if level.eq_ignore_ascii_case("low") {
        return None;
    }
    let candidate = format!("{base}-low");
    let sibling = models::find(engine, &candidate)?;
    (sibling != model).then_some(sibling)
}

#[cfg(test)]
mod turn_effort_pins {
    use super::turn_effort;

    #[test]
    fn only_haiku_on_a_claude_engine_gets_a_default_effort() {
        for engine in ["claude", "anthropic-api"] {
            assert_eq!(turn_effort(engine, "claude-haiku-5-5"), Some("low"), "{engine}");
            assert_eq!(turn_effort(engine, "claude-sonnet-5-5"), None, "{engine}");
            assert_eq!(turn_effort(engine, "sonnet"), None, "{engine}");
        }
        for engine in ["auto", "openai", "deepseek", "agy", "openai-api", "", "Claude", "anthropic", "opencode"] {
            assert_eq!(turn_effort(engine, "claude-haiku-5-5"), None, "{engine}");
        }
    }
}

/// The level after `current` (or after the model's own default) in the levels the model offers, up to medium: DeepSeek's
/// `none` goes to `low`, Haiku's quick `low` to `medium`; a level already at medium or above stays (S7, L37: high made a
/// review slower than the baseline, 28-38 s with Codex, for the same answers).
fn deeper_level(engine: &str, model: &str, current: Option<&str>) -> Option<&'static str> {
    let levels = models::efforts_for(engine, model);
    let current = current.map(str::to_ascii_lowercase).or_else(|| models::default_effort(engine, model).map(str::to_owned))?;
    if matches!(current.as_str(), "medium" | "high" | "xhigh" | "max" | "ultra") { return None; }
    let at = levels.iter().position(|l| l.eq_ignore_ascii_case(&current))?;
    levels.get(at + 1).copied().filter(|next| !matches!(*next, "high" | "xhigh" | "max" | "ultra") || current == "none")
}

/// The model a file review asks Codex for, and its effort (S7, L47-L48): measured on Claude Code, Gentle Shell and
/// Antigravity hosted agents against the Claude Code Haiku baseline, 5/1 on quality and faster 5/6 with one tie
/// (median about 19.5 s against 27.5 s). GPT-6.2-Astra at medium won 8/4 but was faster only 9/13 (L43-L45).
pub(crate) const REVIEW_MODEL: &str = "gpt-6.2-sol";
pub(crate) const REVIEW_EFFORT: &str = "low";

/// Who answers a file review first: a CLI engine (`openai`, `claude` or `agy`), its model and, optionally, its effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reviewer { pub engine: &'static str, pub model: String, pub effort: Option<String> }

impl Default for Reviewer {
    fn default() -> Self { Self { engine: "openai", model: REVIEW_MODEL.to_owned(), effort: Some(REVIEW_EFFORT.to_owned()) } }
}

/// Who answered one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineUse {
    /// The attempted engine, including disabled choices when no fallback answered.
    pub engine: &'static str,
    /// The engine that failed first, when this answer (or error) is the hop to the other one.
    pub fell_back_from: Option<&'static str>,
    /// Why it failed, in the provider's own fixed sentence.
    pub reason: Option<String>,
}

/// What the settings screen needs: the choice, whether the fallback is on, who answers right now and whether DeepSeek has a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo { pub engine: String, pub fallback: bool, pub effective: &'static str, pub deepseek_ready: bool }

/// Additive passive capabilities for future clients; `None` readiness means unknown, not ready.
/// Kept separate so EngineInfo's existing serialized fields remain unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineCapability {
    pub engine: &'static str,
    pub supported: bool,
    pub ready: Option<bool>,
    pub reason: Option<&'static str>,
}

/// The capability table with nothing probed: AGY, Claude and OpenAI show no real state. `deepseek` is DeepSeek's
/// readiness when a caller knows it; `None` means unchecked (a client without providers), never a missing key.
pub(crate) fn capabilities(deepseek: Option<bool>) -> Vec<EngineCapability> {
    table(deepseek, None)
}

/// The same table with the passive availability of `host` (T2): `agy` is ready when its CLI is found, `auto` shows what
/// it resolves to (ready DeepSeek, otherwise AGY), and `claude`/`openai` are supported and say whether their CLI and
/// session exist. The shape (rows, fields) never changes. Only stats files: no spawn, no write, no secret read.
pub(crate) fn capabilities_for(deepseek: Option<bool>, host: &availability::Host) -> Vec<EngineCapability> {
    table(deepseek, Some(host))
}

/// The CLI engines `auto` goes on to when DeepSeek has no key (S1): none when AGY's CLI is there (the legacy target
/// answers), else the ready and wired ones of Claude then OpenAI. Only stats files, like the capability table.
fn auto_chain(host: &availability::Host, claude_wired: bool, openai_wired: bool) -> Vec<&'static str> {
    use availability::Availability::Ready;
    if availability::agy(host) == Ready { return vec![]; }
    let claude = (claude_wired && availability::claude(host) == Ready).then_some("claude");
    let openai = (openai_wired && availability::openai(host) == Ready).then_some("openai");
    claude.into_iter().chain(openai).collect()
}

/// Ready, or the passive reason (T2), of a CLI engine; `None` host means nothing was probed.
fn cli_state(state: Option<availability::Availability>) -> (Option<bool>, Option<&'static str>) {
    match state {
        None => (None, Some(READINESS_UNCHECKED)),
        Some(availability::Availability::Ready) => (Some(true), None),
        Some(availability::Availability::Missing(why)) => (Some(false), Some(why)),
    }
}

/// Passive: the OpenCode executable on the host's PATH (a stat, never a spawn). `availability` has no opencode probe,
/// so the engine reuses `assistant_opencode`'s candidate paths.
fn opencode_cli(host: &availability::Host) -> bool {
    crate::assistant_opencode::executable_on(&host.path)
}

fn table(deepseek: Option<bool>, host: Option<&availability::Host>) -> Vec<EngineCapability> {
    let (agy_ready, agy_reason) = cli_state(host.map(availability::agy));
    let (claude_ready, claude_reason) = cli_state(host.map(availability::claude));
    let (openai_ready, openai_reason) = cli_state(host.map(availability::openai));
    let opencode_avail = host.map(|h| if opencode_cli(h) { availability::Availability::Ready } else { availability::Availability::Missing(availability::CLI_MISSING) });
    let (opencode_ready, opencode_reason) = cli_state(opencode_avail);
    let cli_ready = claude_ready == Some(true) || openai_ready == Some(true);
    let (auto, ds) = match deepseek {
        Some(true) => ((Some(true), None), (Some(true), None)),
        Some(false) if agy_ready != Some(true) && cli_ready => ((Some(true), None), (Some(false), Some("Sin clave."))),
        Some(false) => ((agy_ready, agy_reason), (Some(false), Some("Sin clave."))),
        None => ((None, Some(READINESS_UNCHECKED)), (None, Some(READINESS_UNCHECKED))),
    };
    vec![
        EngineCapability { engine: "auto", supported: true, ready: auto.0, reason: auto.1 },
        EngineCapability { engine: "claude", supported: true, ready: claude_ready, reason: claude_reason },
        EngineCapability { engine: "openai", supported: true, ready: openai_ready, reason: openai_reason },
        EngineCapability { engine: "deepseek", supported: true, ready: ds.0, reason: ds.1 },
        EngineCapability { engine: "agy", supported: true, ready: agy_ready, reason: agy_reason },
        EngineCapability { engine: "opencode", supported: true, ready: opencode_ready, reason: opencode_reason },
    ]
}

impl Assistant {
    /// Passive: never calls AGY's `readiness()` (it prepares files), never spawns a CLI or attempts a login; the CLIs and
    /// session files are only stat-ed (see `availability`).
    /// DeepSeek uses its existing readiness contract; all displayed reasons are fixed.
    pub fn engine_capabilities(&self) -> Vec<EngineCapability> {
        let mut caps = capabilities_for(Some(self.deepseek_ready()), &availability::Host::current());
        // OpenCode is ready only when its executable is there AND a `provider/model` is configured (AETHER never picks one).
        if let Some(oc) = caps.iter_mut().find(|c| c.engine == "opencode") {
            if oc.ready == Some(true) && self.engine_model("opencode").is_empty() {
                oc.ready = Some(false);
                oc.reason = Some(crate::assistant_opencode::NO_MODEL);
            }
        }
        caps.extend(api::ENGINES.map(|engine| {
            let reason = match (self.api_provider(engine), engine.key_required()) {
                (None, _) => Some(engine.model_required()),
                // The keyless engine says what its own passive readiness says (a fixed text), never "needs a key".
                (Some(p), None) => p.readiness().err().map(|why| engine.refusal().filter(|refused| why == *refused).unwrap_or_else(|| engine.model_required())),
                // A keyed compat engine with its key but no model says the model is missing; any other failure of a keyed engine is its key.
                (Some(p), Some(key)) => p.readiness().err().map(|why| if engine.compat_row().is_some() && why == engine.model_required() { engine.model_required() } else { key }),
            };
            EngineCapability { engine: engine.id(), supported: true, ready: Some(reason.is_none()), reason }
        }));
        caps
    }

    /// The current choice and what it resolves to (not a readiness guarantee).
    pub fn engine_info(&self) -> EngineInfo {
        // One snapshot: DeepSeek's key (a credential-store read) is looked at once, not once per field.
        let snapshot = self.snapshot_with(false, true, Vec::new());
        let effective = snapshot.order(None).first().copied().unwrap_or("agy");
        EngineInfo { engine: snapshot.settings.engine.clone(), fallback: snapshot.settings.fallback, effective, deepseek_ready: snapshot.deepseek_ready }
    }

    /// Saves a new choice (audited) and returns what it resolves to. An unknown engine changes nothing.
    pub fn set_engine(&self, engine: &str, fallback: bool, now: u64) -> Result<EngineInfo, String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        memory.set_engine_settings(&crate::persistence::EngineSettings { engine: engine.to_owned(), fallback }, now)?;
        Ok(self.engine_info())
    }

    /// Saves the model of one engine (`/model`, T3): audited with the engine settings, one atomic write, engine and fallback
    /// kept. Applies from the next turn (a turn's snapshot is frozen). Returns the table's spelling of the model. A model that
    /// is not one of that engine's, or an engine without a model list (`auto` included), changes nothing.
    pub fn set_model(&self, engine: &str, model: &str, now: u64) -> Result<String, String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        if !models::has_models(engine) { return Err("Motor desconocido".into()); }
        let model = accepted_model(engine, model)?;
        memory.set_engine_model(engine, model, now)?;
        Ok(model.to_owned())
    }

    /// Saves the engine and its model together (the `/model` picker, T9): one audited, atomic write; returns what the engine now
    /// resolves to and the table's spelling of the model. A model that is not one of the engine's, or `auto`, changes nothing.
    pub fn set_engine_and_model(&self, engine: &str, model: &str, now: u64) -> Result<(EngineInfo, String), String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        if !models::has_models(engine) { return Err("Motor desconocido".into()); }
        let model = accepted_model(engine, model)?;
        memory.set_engine_and_model(engine, model, now)?;
        Ok((self.engine_info(), model.to_owned()))
    }

    /// Forgets the model saved for `engine` (`/model default`): audited, from the next turn the provider's own model applies again.
    pub fn clear_model(&self, engine: &str, now: u64) -> Result<(), String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        memory.clear_engine_model(engine, now)
    }

    /// Saves the reasoning effort of one engine (`/effort`, T2): audited with the engine settings, one atomic write. Applies from
    /// the next turn (a turn's snapshot is frozen). The effort must be one of the engine's current model's. Returns the table's
    /// spelling of the effort and the model now saved. AGY carries its effort in its model id, so there the sibling id is saved as
    /// the model. An effort the model lacks, or an engine without models (`auto` included), changes nothing.
    pub fn set_effort(&self, engine: &str, effort: &str, now: u64) -> Result<(String, String), String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        if !models::has_models(engine) { return Err("Motor desconocido".into()); }
        let model = self.engine_model(engine);
        let level = models::find_effort(engine, &model, effort).ok_or_else(|| "Esfuerzo desconocido".to_owned())?;
        if models::effort_is_in_model(engine) {
            let sibling = models::with_effort(engine, &model, level).ok_or_else(|| "Esfuerzo desconocido".to_owned())?;
            memory.set_engine_model(engine, sibling, now)?;
            return Ok((level.to_owned(), sibling.to_owned()));
        }
        memory.set_engine_effort(engine, level, now)?;
        Ok((level.to_owned(), model))
    }

    /// Forgets the effort saved for `engine` (`/effort default`): audited, from the next turn the model's own default applies
    /// again. AGY has none to forget (its effort is its model id), so it refuses and changes nothing.
    pub fn clear_effort(&self, engine: &str, now: u64) -> Result<(), String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        if !models::has_models(engine) { return Err("Motor desconocido".into()); }
        if models::effort_is_in_model(engine) { return Err("Antigravity lleva el esfuerzo en el modelo: elige otro nivel con /effort".into()); }
        memory.clear_engine_effort(engine, now)
    }

    /// The effort `engine` uses on its next turn: the saved one, else its model's default (for AGY, the suffix of the model id).
    pub fn engine_effort(&self, engine: &str) -> Option<String> {
        if let Some(saved) = self.memory.lock().unwrap().as_ref().and_then(|m| m.engine_efforts().remove(engine)) { return Some(saved); }
        let model = self.engine_model(engine);
        turn_effort(engine, &model).or_else(|| models::default_effort(engine, &model)).map(str::to_owned)
    }

    /// The model `engine` answers with on its next turn: the saved one, else the one its provider has (AGY's own default,
    /// `AGENT_RADAR_ASSISTANT_MODEL` included), else the table's default.
    pub fn engine_model(&self, engine: &str) -> String {
        if let Some(saved) = self.memory.lock().unwrap().as_ref().and_then(|m| m.engine_models().remove(engine)) { return saved; }
        let provider = match engine {
            "deepseek" => self.deepseek.lock().unwrap().clone(),
            "agy" => Some(self.primary.clone()),
            "claude" => self.claude.lock().unwrap().clone(),
            "openai" => self.openai.lock().unwrap().clone(),
            "opencode" => self.opencode.lock().unwrap().clone(),
            other => api::Engine::from_id(other).and_then(|api| self.api_provider(api)),
        };
        provider.map(|p| p.model()).or_else(|| models::default_model(engine).map(str::to_owned)).unwrap_or_default()
    }

    /// The engine that answers next (what `auto` resolves to) and its model: what the header of the panel shows.
    pub fn active_model(&self) -> (&'static str, String) {
        let engine = self.engine_info().effective;
        (engine, self.engine_model(engine))
    }

    /// Wires the DeepSeek provider in. Without it only AGY exists.
    pub fn set_deepseek(&self, provider: Arc<dyn Provider>) { *self.deepseek.lock().unwrap() = Some(provider); }

    /// Wires the Claude Code provider in (T4). A client without it answers a chosen `claude` with a fixed "not available here".
    pub fn set_claude(&self, provider: Arc<dyn Provider>) { *self.claude.lock().unwrap() = Some(provider); }

    /// Wires the Codex provider in (T4), like `set_claude`.
    pub fn set_openai(&self, provider: Arc<dyn Provider>) { *self.openai.lock().unwrap() = Some(provider); }

    /// Wires the OpenCode provider in (T4, S7), like `set_claude`/`set_openai`.
    pub fn set_opencode(&self, provider: Arc<dyn Provider>) { *self.opencode.lock().unwrap() = Some(provider); }

    /// Wires the direct OpenAI API provider in (like `set_claude`/`set_opencode`).
    pub fn set_openai_api(&self, provider: Arc<dyn Provider>) { self.set_api(api::Engine::OpenAi, provider); }

    /// Wires the direct Anthropic API provider in (like `set_claude`/`set_opencode`).
    pub fn set_anthropic_api(&self, provider: Arc<dyn Provider>) { self.set_api(api::Engine::Anthropic, provider); }

    pub(crate) fn set_api(&self, engine: api::Engine, provider: Arc<dyn Provider>) {
        self.direct_api.lock().unwrap().insert(engine, provider);
    }

    /// The provider of an engine that answers over its own HTTP API, whatever engine the chat uses; `None` when it is not
    /// wired here. Its key is not checked.
    pub(crate) fn direct_provider(&self, engine: &str) -> Option<Arc<dyn Provider>> {
        if engine == "deepseek" { return self.deepseek.lock().unwrap().clone(); }
        api::Engine::from_id(engine).and_then(|api| self.api_provider(api))
    }

    /// The provider of any engine wired here, a direct API or a program of a subscription, whatever engine the chat uses.
    pub(crate) fn wired_provider(&self, engine: &str) -> Option<Arc<dyn Provider>> {
        match engine {
            "agy" => Some(self.primary.clone()),
            "claude" => self.claude.lock().unwrap().clone(),
            "openai" => self.openai.lock().unwrap().clone(),
            "opencode" => self.opencode.lock().unwrap().clone(),
            _ => self.direct_provider(engine),
        }
    }

    fn api_provider(&self, engine: api::Engine) -> Option<Arc<dyn Provider>> {
        self.direct_api.lock().unwrap().get(&engine).cloned()
    }

    /// The saved engine choice (the default until the user picks one).
    pub fn engine_settings(&self) -> crate::persistence::EngineSettings {
        self.memory.lock().unwrap().as_ref().map(|m| m.engine_settings()).unwrap_or_default()
    }

    /// True when the DeepSeek provider exists and has a key to use.
    pub fn deepseek_ready(&self) -> bool {
        self.deepseek.lock().unwrap().as_ref().is_some_and(|p| p.readiness().is_ok())
    }

    /// Freeze selection/readiness, not secrets. Provider runs still use the live KeyStore.
    /// Providers have immutable models: the snapshot holds the providers already configured with the model saved or chosen
    /// for this chat when the turn started (`Provider::with_model`), so `/model` during the turn affects only the next one.
    /// The saved effort is applied the same way (`Provider::with_effort`), after the model, so a `/effort` is also for the next turn.
    pub(crate) fn engine_snapshot(&self) -> EngineSnapshot { self.snapshot_with(false, false, Vec::new()) }

    /// The snapshot for a turn that reviews a file (S7). With an engine chosen, that engine and its model answer, one effort
    /// level deeper where the user did not choose an effort (`deeper_level`): a quick read missed defects and said false ones
    /// (user decision L36). With `auto`, Codex with [`REVIEW_MODEL`] at [`REVIEW_EFFORT`] answers first when Codex is there
    /// (see [`REVIEW_MODEL`] for what was measured), and what `auto` resolves to answers if it fails; a chosen model is never
    /// replaced (user decision L50).
    pub(crate) fn engine_snapshot_deeper(&self) -> EngineSnapshot { self.snapshot_with(true, false, Vec::new()) }

    /// Freeze an optional chat-only model into this turn's snapshot, before effort is applied. It does not alter routing,
    /// readiness, fallback or the persisted model settings.
    pub(crate) fn chat_snapshot(&self, deeper: bool, models: Vec<(String, String)>) -> EngineSnapshot {
        if models.is_empty() {
            return if deeper { self.engine_snapshot_deeper() } else { self.engine_snapshot() };
        }
        self.snapshot_with(deeper, false, models)
    }

    fn snapshot_with(&self, deeper: bool, always_probe_deepseek: bool, overrides: Vec<(String, String)>) -> EngineSnapshot {
        let settings = self.engine_settings();
        let mut saved = self.memory.lock().unwrap().as_ref().map(|m| m.engine_models()).unwrap_or_default();
        saved.extend(overrides);
        let efforts = self.memory.lock().unwrap().as_ref().map(|m| m.engine_efforts()).unwrap_or_default();
        let configured = |engine: &str, provider: Arc<dyn Provider>| {
            let provider = match saved.get(engine) {
                Some(model) if *model != provider.model() => provider.with_model(model).unwrap_or(provider),
                _ => provider,
            };
            let chosen = efforts.get(engine).map(String::as_str);
            let mut level = chosen.or_else(|| turn_effort(engine, &provider.model())).map(str::to_owned);
            if deeper && chosen.is_none() {
                if let Some(up) = deeper_level(engine, &provider.model(), level.clone().or_else(|| provider.effort()).as_deref()) { level = Some(up.to_owned()); }
            }
            match level {
                Some(level) if Some(level.as_str()) != provider.effort().as_deref() => provider.with_effort(&level).unwrap_or(provider),
                _ => provider,
            }
        };
        let direct_api = api::Engine::from_id(&settings.engine).map(|e| (e, self.api_provider(e).map(|p| configured(e.id(), p))));
        let need_deepseek = always_probe_deepseek
            || matches!(settings.engine.as_str(), "auto" | "deepseek")
            || (settings.fallback && direct_api.as_ref().is_none_or(|(e, _)| e.keyed()));
        let deepseek = self.deepseek.lock().unwrap().clone().map(|p| configured("deepseek", p));
        let deepseek_ready = need_deepseek && deepseek.as_ref().is_some_and(|p| p.readiness().is_ok());
        let mut claude = self.claude.lock().unwrap().clone().map(|p| configured("claude", p));
        let mut openai = self.openai.lock().unwrap().clone().map(|p| configured("openai", p));
        let opencode = self.opencode.lock().unwrap().clone().map(|p| configured("opencode", p));
        let mut primary = configured("agy", self.primary.clone());
        // A file review asks its reviewer first only when no engine is chosen (`auto`): a chosen engine and its model always
        // answer (user decision L50). The reviewer is that engine's own provider, on the reviewer's model and effort. AGY is
        // never probed (its readiness prepares files); the CLI engines are only stat-ed.
        let review = self.review.lock().unwrap().clone();
        let base = match review.engine { "openai" => self.openai.lock().unwrap().clone(), "claude" => self.claude.lock().unwrap().clone(), "agy" => Some(self.primary.clone()), _ => None };
        let reviewer = base.filter(|_| deeper && settings.engine == "auto").filter(|p| review.engine == "agy" || p.readiness().is_ok()).and_then(|p| p.with_model(&review.model))
            .map(|p| review.effort.as_deref().and_then(|e| p.with_effort(e)).unwrap_or(p));
        let review_first = reviewer.as_ref().map(|_| review.engine);
        match (review.engine, reviewer) {
            ("openai", Some(p)) => openai = Some(p),
            ("claude", Some(p)) => claude = Some(p),
            ("agy", Some(p)) => primary = p,
            _ => {}
        }
        // `local` never falls back: a prompt meant to stay on this machine must not reach a cloud engine (D4).
        let api_fallback = (direct_api.as_ref().is_some_and(|(e, _)| e.keyed()) && settings.fallback).then_some(if deepseek_ready { "deepseek" } else { "agy" });
        let auto_cli = if settings.engine == "auto" && !deepseek_ready { auto_chain(&availability::Host::current(), claude.is_some(), openai.is_some()) } else { vec![] };
        EngineSnapshot { settings, deeper, deepseek, deepseek_ready, claude, openai, opencode, direct_api, api_fallback, auto_cli, review_first, primary, limits: self.limits.clone(), images: Arc::from([]), image_text: None, #[cfg(test)] test_input_cap: self.test_input_cap.load(Ordering::SeqCst) }
    }

    /// Changes the engine, model and effort a file review asks first (default [`Reviewer::default`]); the live eval uses it
    /// to measure other reviewers. Takes effect from the next turn's snapshot.
    pub(crate) fn set_reviewer(&self, reviewer: Reviewer) { *self.review.lock().unwrap() = reviewer; }

    /// The engines to try for the next call, in order: the first choice (or the one the turn already settled on)
    /// and, when the fallback is on and the other one is usable, that one. Never more than two.
    pub fn engine_order(&self, sticky: Option<&'static str>) -> Vec<&'static str> {
        self.engine_snapshot().order(sticky)
    }

    /// How much prompt the first engine of the order takes.
    pub fn engine_input_limit(&self, sticky: Option<&'static str>) -> usize {
        self.engine_snapshot().input_limit(sticky)
    }

    /// Legacy callers get the same dispatcher, with a fresh snapshot for this call.
    pub fn complete_engine(&self, prompt: &str, stop: &AtomicBool, sticky: Option<&'static str>) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        self.engine_snapshot().complete(prompt, stop, sticky)
    }

    /// Computes the exact Turn 1 routine `(engine, model, effort)` parameters for the active CLI
    /// engine (`openai`, `claude`, `agy`, or `opencode`), matching `native_branch` when neither
    /// `deep` nor a file review (`is_deeper`) is active (`console_folder: None`).
    /// Returns `None` for direct APIs or when OpenCode has no configured `provider/model`.
    pub(crate) fn prewarm_spec(&self) -> Option<PrewarmSpec> {
        let engine = self.engine_info().effective;
        if !matches!(engine, "openai" | "claude" | "agy" | "opencode") {
            return None;
        }
        let (saved_model_explicit, saved_effort) = {
            let guard = self.memory.lock().unwrap();
            match guard.as_ref() {
                Some(memory) => (
                    memory.engine_models().contains_key(engine),
                    memory.engine_efforts().remove(engine),
                ),
                None => (false, None),
            }
        };
        let base_model = self.engine_model(engine);
        if engine == "opencode" && base_model.is_empty() {
            return None;
        }
        let model = if !saved_model_explicit {
            scoped_observation_model(engine, &base_model)
                .map(str::to_owned)
                .unwrap_or(base_model)
        } else {
            base_model
        };
        let effort = saved_effort
            .or_else(|| turn_effort(engine, &model).map(str::to_owned))
            .or_else(|| routine_turn_effort(engine, &model, false).map(str::to_owned));
        Some(PrewarmSpec { engine, model, effort })
    }

    /// Best-effort, zero-quota standby pre-warm for the single currently active CLI engine
    /// (`openai`, `claude`, `agy`, or `opencode`). Strictly a no-op under `#[cfg(test)]` and
    /// for direct API engines.
    pub(crate) fn prewarm_active_cli(
        &self,
        system_for_engine: impl FnOnce(&str) -> String,
        bridge_exe: Option<std::path::PathBuf>,
    ) {
        #[cfg(test)]
        {
            let _ = (system_for_engine, bridge_exe);
        }
        #[cfg(not(test))]
        {
            let Some(spec) = self.prewarm_spec() else { return; };
            match spec.engine {
                "openai" => {
                    if let Some(exe) = bridge_exe {
                        crate::assistant_codex_native::prewarm_codex_worker(exe);
                    }
                }
                "claude" => {
                    if let Some(exe) = bridge_exe {
                        let system = system_for_engine("claude");
                        crate::assistant_claude_native::prewarm_claude_worker(exe, spec.model, spec.effort, system);
                    }
                }
                "agy" => {
                    if let Some(exe) = bridge_exe {
                        let host = availability::Host::current();
                        if availability::agy(&host) == availability::Availability::Ready {
                            crate::assistant_agy::AgyProvider::detect().prewarm(exe);
                        }
                    }
                }
                "opencode" => {
                    let system = system_for_engine("opencode");
                    crate::assistant_opencode_native::prewarm_opencode_worker(spec.model, system, bridge_exe);
                }
                _ => {}
            }
        }
    }
}

/// Effective Turn 1 routine parameters (`engine`, `model`, `effort`) computed by
/// [`Assistant::prewarm_spec`] for zero-quota CLI worker pre-warming (`console_folder: None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrewarmSpec {
    pub(crate) engine: &'static str,
    pub(crate) model: String,
    pub(crate) effort: Option<String>,
}

/// Owned by one turn; sticky success changes the first attempt, never the frozen fallback policy.
/// No AGY readiness probe is needed to construct or use this routing plan.
pub(crate) struct EngineSnapshot {
    settings: crate::persistence::EngineSettings,
    /// True for file-review snapshots (`engine_snapshot_deeper`), which must keep deeper effort.
    deeper: bool,
    primary: Arc<dyn Provider>,
    deepseek: Option<Arc<dyn Provider>>,
    deepseek_ready: bool,
    claude: Option<Arc<dyn Provider>>,
    openai: Option<Arc<dyn Provider>>,
    opencode: Option<Arc<dyn Provider>>,
    direct_api: Option<(api::Engine, Option<Arc<dyn Provider>>)>,
    api_fallback: Option<&'static str>,
    /// The CLI engines `auto` answers with, in order, when neither DeepSeek nor AGY can (`auto_chain`); empty otherwise.
    auto_cli: Vec<&'static str>,
    /// The engine a file review tries first, ahead of the chosen one (`engine_snapshot_deeper`).
    review_first: Option<&'static str>,
    limits: Limits,
    /// The images attached to the turn's message (aether-documents-and-images S4): sent with every call of this turn, never
    /// counted in `limits.input_bytes`. Empty for any other snapshot.
    images: Arc<[crate::aether::images::ImageInput]>,
    /// What a model that cannot see them reads instead.
    image_text: Option<ImageText>,
    #[cfg(test)]
    test_input_cap: usize,
}

/// The text that stands for a turn's images, for the engine named (`aether::image_reading`).
pub(crate) type ImageText = Arc<dyn Fn(&'static str) -> String + Send + Sync>;

impl EngineSnapshot {
    pub(crate) fn is_direct_api(&self) -> bool { self.direct_api.is_some() }

    pub(crate) fn is_deeper(&self) -> bool { self.deeper }

    /// Screen-derived data must never be retried against a second provider.
    pub(crate) fn pin_window_provider(&mut self) {
        self.settings.fallback = false;
        self.api_fallback = None;
        self.review_first = None;
    }

    /// A named chat owns its transcript, independently of the selected engine.
    /// Unbound direct API requests must not spill into the legacy shared log.
    pub(crate) fn saves_chat_text(&self, named: bool) -> bool {
        named || !self.is_direct_api()
    }

    /// This turn's snapshot carrying the images of its message.
    pub(crate) fn with_images(mut self, images: impl Into<Arc<[crate::aether::images::ImageInput]>>) -> Self {
        self.images = images.into();
        self
    }

    /// How its images are told to a model that cannot see them; without it, only that they are there (`unseen_note`).
    pub(crate) fn with_image_text(mut self, text: ImageText) -> Self {
        self.image_text = Some(text);
        self
    }

    /// What `engine` reads in place of the images when its model does not see them.
    pub(crate) fn image_text(&self, engine: &'static str) -> String {
        self.image_text.as_ref().map_or_else(|| crate::aether::images::unseen_note(self.images.len()), |text| text(engine))
    }

    /// Whether `model` of `engine` gets this turn's text instead of its images.
    pub(crate) fn blind(&self, engine: &str, model: &str) -> bool {
        !self.images.is_empty() && vision::sight(engine, model) == vision::Sight::No
    }

    /// One call with the images: as they are for a model that sees, in words for one that does not. A model nobody vouches
    /// for gets them too; when its provider refuses the request it is asked again in words, and if that works it is blind.
    fn run_with_images(&self, engine: &'static str, provider: &dyn Provider, prompt: &str, stop: &AtomicBool, limits: &Limits, on_delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        let model = provider.model();
        let in_words = |on_delta: &mut dyn FnMut(&str)| {
            let text = self.image_text(engine);
            if prompt.contains(&text) { return provider.run_streaming(prompt, stop, limits, on_delta); }
            provider.run_streaming(&format!("{prompt}\n\n{text}"), stop, limits, on_delta)
        };
        if self.blind(engine, &model) { return in_words(on_delta); }
        let result = provider.run_streaming_with_images(prompt, &self.images, stop, limits, on_delta);
        match &result {
            // A model that sees behind a provider that cannot carry them: nobody was said to read for it, so it only knows
            // that they are there.
            Err(error) if error.code == crate::aether::images::NOT_TAKEN => provider.run_streaming(&crate::aether::images::with_unseen_note(prompt, self.images.len()), stop, limits, on_delta),
            Err(error) if vision::may_be_about_images(engine, &model, error) && !stop.load(Ordering::SeqCst) => {
                let again = in_words(on_delta);
                if again.is_ok() { vision::refused(engine, &model); }
                again
            }
            _ => result,
        }
    }

    pub(crate) fn images(&self) -> &[crate::aether::images::ImageInput] { &self.images }

    pub(crate) fn provider_for(&self, engine: &str) -> Option<Arc<dyn Provider>> {
        match engine {
            "deepseek" => self.deepseek.clone(),
            "agy" => Some(self.primary.clone()),
            "claude" => self.claude.clone(),
            "openai" => self.openai.clone(),
            "opencode" => self.opencode.clone(),
            _ => self.direct_api.as_ref().filter(|(api, _)| api.id() == engine).and_then(|(_, p)| p.clone()),
        }
    }

    pub(crate) fn limits_for(&self, engine: &str) -> Limits {
        let mut limits = self.limits.clone();
        // Every engine serves a large-context model: with 64 KiB the rules and the world leave room for only one or two
        // tool results, forcing many extra round-trips during a session audit or the reading of a project. A name that is
        // no engine reaches no provider and keeps the configured default.
        let direct = self.direct_api.as_ref().is_some_and(|(api, _)| api.id() == engine && api.keyed());
        if super::registry::get(engine).is_some_and(|e| e.large_context) || direct { limits.input_bytes = limits.input_bytes.max(DEEPSEEK_INPUT_BYTES); }
        #[cfg(test)]
        if self.test_input_cap > 0 { limits.input_bytes = limits.input_bytes.min(self.test_input_cap); }
        limits
    }

    /// A file review starts with its reviewer and hops once, to the engine chosen (or to that one's own fallback when the
    /// chosen one is the reviewer's engine). Once another engine answered, the turn keeps the ordinary order from it.
    pub(crate) fn order(&self, sticky: Option<&'static str>) -> Vec<&'static str> {
        match self.review_first {
            Some(review) if sticky.is_none_or(|s| s == review) => {
                let chosen = self.chosen_order(None);
                std::iter::once(review).chain(chosen.into_iter().find(|e| *e != review)).collect()
            }
            _ => self.chosen_order(sticky),
        }
    }

    fn chosen_order(&self, sticky: Option<&'static str>) -> Vec<&'static str> {
        let settings = &self.settings;
        let deepseek = self.deepseek_ready;
        // `auto` on a CLI engine (S1) stays on the chain of ready CLI engines: it never hops to one known not to be ready.
        if let Some(first) = sticky.or(self.auto_cli.first().copied()) {
            if let Some(at) = self.auto_cli.iter().position(|e| *e == first) {
                let next = self.auto_cli.get(at + 1).copied().filter(|_| settings.fallback);
                return std::iter::once(first).chain(next).collect();
            }
        }
        let first: &'static str = match sticky {
            Some(engine) => engine,
            None => match settings.engine.as_str() {
                "claude" => "claude",
                "openai" => "openai",
                "opencode" => "opencode",
                "deepseek" => "deepseek",
                "agy" => "agy",
                "auto" if deepseek => "deepseek",
                "auto" => "agy",
                _ => self.direct_api.as_ref().map_or("unknown", |(api, _)| api.id()),
            },
        };
        if let Some((api, _)) = &self.direct_api {
            // Once the fallback becomes sticky, never apply that provider's own fallback policy.
            return std::iter::once(first).chain(self.api_fallback.filter(|_| first == api.id())).collect();
        }
        let other = match first {
            "deepseek" => "agy",
            "agy" => "deepseek",
            "claude" | "openai" | "opencode" if deepseek => "deepseek",
            "claude" | "openai" | "opencode" => "agy",
            _ => return vec![first], // unknown and unselected API names never reach any provider
        };
        // The CLI engines hop only to the legacy auto target (ready DeepSeek, otherwise AGY), never to each other or back.
        // AGY can be tried; DeepSeek is a fallback only when ready.
        let usable = other == "agy" || deepseek;
        let mut order = vec![first];
        if settings.fallback && usable { order.push(other); }
        order
    }

    /// The first engine this snapshot routes to (`auto` resolved to its concrete target).
    pub(crate) fn effective_engine(&self) -> &'static str {
        self.order(None).first().copied().unwrap_or("agy")
    }

    /// How much prompt the first engine of the order takes.
    pub(crate) fn input_limit(&self, sticky: Option<&'static str>) -> usize {
        let first = self.order(sticky).first().copied().unwrap_or("agy");
        self.limits_for(first).input_bytes
    }

    /// One model call with the chosen engine and, if it fails, the single hop to the other.
    pub(crate) fn complete(&self, prompt: &str, stop: &AtomicBool, sticky: Option<&'static str>) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        self.complete_inner(|_, _| std::borrow::Cow::Borrowed(prompt), stop, sticky, &mut |_| {}, false)
    }

    /// Resolve turn-specific metadata only once the actual recipient is known.
    /// Plain completions reuse their borrowed prompt verbatim on both routes.
    pub(crate) fn complete_streaming<'a>(
        &self,
        prompt_for: impl FnMut(&'static str, &Limits) -> std::borrow::Cow<'a, str>,
        stop: &AtomicBool,
        sticky: Option<&'static str>,
        on_delta: &mut dyn FnMut(&str),
    ) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        self.complete_inner(prompt_for, stop, sticky, on_delta, true)
    }

    fn complete_inner<'a>(
        &self,
        mut prompt_for: impl FnMut(&'static str, &Limits) -> std::borrow::Cow<'a, str>,
        stop: &AtomicBool,
        sticky: Option<&'static str>,
        on_delta: &mut dyn FnMut(&str),
        envelope: bool,
    ) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        use crate::aether::turn_progress::{IdleClock, IDLE_TIMEOUT};
        let order = self.order(sticky);
        let mut failed: Option<(&'static str, AssistantError)> = None;
        let mut last: Option<(Result<ProviderReply, AssistantError>, EngineUse)> = None;
        for (i, engine) in order.iter().copied().enumerate() {
            let mut limits = self.limits_for(engine);
            if envelope { limits.timeout = limits.timeout.min(IDLE_TIMEOUT); }
            let request = prompt_for(engine, &limits);
            let prompt = request.as_ref();
            if i > 0 && prompt.len() > limits.input_bytes { break; } // the other engine would only say "too big"
            let mut streamed = false;
            let result = match self.provider_for(engine) {
                Some(provider) => {
                    let run = |callback: &mut dyn FnMut(&str)| {
                        if self.images.is_empty() { provider.run_streaming(prompt, stop, &limits, callback) }
                        else { self.run_with_images(engine, provider.as_ref(), prompt, stop, &limits, callback) }
                    };
                    if envelope {
                        let idle = IdleClock::from(limits.timeout);
                        idle.in_envelope(|| run(&mut |chunk| {
                            if !chunk.is_empty() {
                                streamed = true;
                                idle.pulse();
                            }
                            on_delta(chunk);
                        }))
                    } else { run(on_delta) }
                }
                None => Err(match engine {
                    "deepseek" => AssistantError::new("no_key", "No hay una clave de DeepSeek guardada"),
                    "claude" | "openai" | "opencode" if stop.load(Ordering::SeqCst) => AssistantError::new("cancelled", "Cancelado"),
                    "claude" | "openai" | "opencode" if prompt.len() > limits.input_bytes => AssistantError::new("oversize", "El contexto supera el límite de entrada configurado"),
                    "claude" | "openai" | "opencode" => AssistantError::new("unsupported", NOT_WIRED),
                    _ if self.direct_api.as_ref().is_some_and(|(api, _)| api.id() == engine) => {
                        let (api, _) = self.direct_api.as_ref().unwrap();
                        if stop.load(Ordering::SeqCst) { AssistantError::new("cancelled", "Cancelado") }
                        else if prompt.len() > limits.input_bytes { AssistantError::new("oversize", "El contexto supera el límite de entrada configurado") }
                        else { AssistantError::new("api_config", api.model_required()) }
                    }
                    _ => AssistantError::new("unsupported", "Motor desconocido"),
                }),
            };
            let used = EngineUse {
                engine,
                fell_back_from: failed.as_ref().map(|(name, _)| *name),
                reason: failed.as_ref().map(|(_, e)| e.message.clone()),
            };
            match result {
                Ok(reply) => return (Ok(reply), used),
                // Never mix a partial answer with the next provider's stream.
                Err(e) if streamed && matches!(e.code, "timeout" | "network") => return (Err(e), used),
                Err(e) if matches!(e.code, "cancelled" | "oversize" | "context_overflow") => return (Err(e), used),
                Err(e) => {
                    failed = Some((engine, e.clone()));
                    last = Some((Err(e), used));
                }
            }
        }
        // Both failed (the second error is reported, the first is its reason), or the hop was not possible.
        match last {
            Some(done) => done,
            None => (Err(AssistantError::new("provider", "No hay ningún motor disponible")), EngineUse { engine: "agy", fell_back_from: None, reason: None }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{EngineSettings, Memory};
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;

    /// A provider that answers from a script and counts what it was asked.
    struct Fake { name: &'static str, ready: bool, script: Mutex<VecDeque<Result<&'static str, (&'static str, &'static str)>>>, runs: AtomicUsize, readiness_checks: AtomicUsize, limits: Mutex<Vec<usize>> }
    impl Fake {
        fn new(name: &'static str, script: Vec<Result<&'static str, (&'static str, &'static str)>>) -> Arc<Self> {
            Arc::new(Self { name, ready: true, script: Mutex::new(script.into()), runs: AtomicUsize::new(0), readiness_checks: AtomicUsize::new(0), limits: Mutex::new(vec![]) })
        }
        fn not_ready(name: &'static str) -> Arc<Self> { Arc::new(Self { name, ready: false, script: Mutex::new(VecDeque::new()), runs: AtomicUsize::new(0), readiness_checks: AtomicUsize::new(0), limits: Mutex::new(vec![]) }) }
        fn runs(&self) -> usize { self.runs.load(Ordering::SeqCst) }
    }
    impl Provider for Fake {
        fn name(&self) -> &'static str { self.name }
        fn model(&self) -> String { self.name.into() }
        fn readiness(&self) -> Result<(), String> { self.readiness_checks.fetch_add(1, Ordering::SeqCst); if self.ready { Ok(()) } else { Err("sin clave".into()) } }
        fn run(&self, _: &str, _: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.limits.lock().unwrap().push(limits.input_bytes);
            if !self.ready { return Err(AssistantError::new("no_key", "No hay una clave de DeepSeek guardada")); }
            match self.script.lock().unwrap().pop_front().unwrap_or(Ok("{\"say\":\"ok\"}")) {
                Ok(text) => Ok(ProviderReply { response: text.into(), model: self.name.into(), usage: None }),
                Err((code, message)) => Err(AssistantError::new(code, message)),
            }
        }
    }

    #[test]
    fn registry_pins_the_input_limit_of_an_engine_is_the_large_one_for_deepseek_and_the_clis_and_for_the_configured_direct_api() {
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "agy", false);
        let mut snapshot = a.engine_snapshot();
        let small = snapshot.limits.input_bytes;
        assert!(small < DEEPSEEK_INPUT_BYTES);
        let cases = |snapshot: &EngineSnapshot, large: &[&str]| {
            for id in ["auto", "claude", "openai", "deepseek", "agy", "anthropic-api", "openai-api", "local", "", "codex", "opencode", "AUTO", "Claude", "x"] {
                let want = if large.contains(&id) { DEEPSEEK_INPUT_BYTES } else { small };
                assert_eq!(snapshot.limits_for(id).input_bytes, want, "{id:?} with {large:?}");
            }
        };
        cases(&snapshot, &["claude", "openai", "deepseek", "agy", "opencode"]);
        snapshot.direct_api = Some((api::Engine::Anthropic, None));
        cases(&snapshot, &["claude", "openai", "deepseek", "agy", "opencode", "anthropic-api"]);
        snapshot.direct_api = Some((api::Engine::OpenAi, None));
        cases(&snapshot, &["claude", "openai", "deepseek", "agy", "opencode", "openai-api"]);
        snapshot.direct_api = Some((api::Engine::Local, None));
        cases(&snapshot, &["claude", "openai", "deepseek", "agy", "opencode"]); // a local context window is small: it keeps the default budget
    }

    #[test]
    fn snapshot_pins_policy_instances_limits_and_live_cancellation() {
        let agy = Fake::new("agy", vec![]);
        let old = Fake::new("old-model", vec![Err(("network", "sin red")), Ok(OK)]);
        let new = Fake::new("new-model", vec![]);
        let a = rig(&agy, Some(&old), "deepseek", true);
        let turn = a.engine_snapshot();
        a.set_engine("agy", false, 9).unwrap();
        a.set_deepseek(new.clone());
        assert_eq!(turn.input_limit(None), DEEPSEEK_INPUT_BYTES);
        let (reply, used) = turn.complete("prompt", &AtomicBool::new(false), None);
        assert_eq!(reply.unwrap().response, OK);
        assert_eq!(used, EngineUse { engine: "agy", fell_back_from: Some("deepseek"), reason: Some("sin red".into()) });
        assert_eq!(turn.input_limit(Some("agy")), DEEPSEEK_INPUT_BYTES);
        let (reply, used) = turn.complete("prompt", &AtomicBool::new(false), Some("deepseek"));
        assert_eq!(reply.unwrap().model, "old-model");
        assert_eq!(used.engine, "deepseek");
        assert_eq!((old.runs(), new.runs()), (2, 0));
        assert_eq!(*old.limits.lock().unwrap(), vec![DEEPSEEK_INPUT_BYTES; 2]);
        assert_eq!(a.engine_order(None), ["agy"]);
        a.set_engine("deepseek", false, 10).unwrap();
        assert_eq!(go(&a, None).0.unwrap().model, "new-model");

        let disabled = rig(&agy, Some(&old), "claude", true).engine_snapshot();
        let before = (agy.runs(), old.runs());
        for (prompt, stop, code) in [("x".to_owned(), true, "cancelled"), ("x".repeat(disabled.input_limit(None) + 1), false, "oversize")] {
            let (reply, used) = disabled.complete(&prompt, &AtomicBool::new(stop), None);
            assert_eq!(reply.unwrap_err().code, code);
            assert_eq!(used, EngineUse { engine: "claude", fell_back_from: None, reason: None });
        }
        assert_eq!((agy.runs(), old.runs()), before);
    }

    #[test]
    fn snapshot_does_not_gain_fallback_or_readiness_from_saved_changes() {
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "claude", false);
        let off = a.engine_snapshot();
        a.set_engine("claude", true, 9).unwrap();
        let unavailable = a.engine_snapshot();
        let ds = Fake::new("deepseek", vec![]);
        a.set_deepseek(ds.clone());
        let stop = AtomicBool::new(false);
        let (result, used) = off.complete("prompt", &stop, None);
        assert_eq!(result.unwrap_err(), AssistantError::new("unsupported", NOT_WIRED));
        assert_eq!(used, EngineUse { engine: "claude", fell_back_from: None, reason: None });
        let (result, used) = unavailable.complete("prompt", &stop, None);
        assert_eq!(result.unwrap().model, "agy");
        assert_eq!(used.engine, "agy");
        assert_eq!(used.fell_back_from, Some("claude"));
        assert_eq!(used.reason.as_deref(), Some(NOT_WIRED));
        assert_eq!(ds.runs(), 0);
        assert_eq!(go(&a, None).0.unwrap().model, "deepseek");
    }

    const OK: &str = "{\"say\":\"ok\"}";
    fn rig(agy: &Arc<Fake>, deepseek: Option<&Arc<Fake>>, engine: &str, fallback: bool) -> Assistant {
        let a = Assistant::new(Arc::new(EventStore::new(10)), agy.clone() as Arc<dyn Provider>, None, Limits::default());
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        memory.set_engine_settings(&EngineSettings { engine: engine.into(), fallback }, 1).unwrap();
        a.set_memory(memory);
        if let Some(d) = deepseek { a.set_deepseek(d.clone() as Arc<dyn Provider>); }
        a
    }
    fn go(a: &Assistant, sticky: Option<&'static str>) -> (Result<ProviderReply, AssistantError>, EngineUse) { a.complete_engine("prompt", &AtomicBool::new(false), sticky) }

    #[test]
    fn a_cli_engine_the_client_did_not_wire_is_saved_but_never_runs_as_agy() {
        for name in ["claude", "openai"] {
            let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
            let a = rig(&agy, Some(&ds), "auto", true);
            let info = a.set_engine(name, false, 9).unwrap();
            assert_eq!((info.engine.as_str(), info.effective, info.fallback), (name, name, false));
            assert_eq!(a.engine_settings(), EngineSettings { engine: name.into(), fallback: false });
            let (result, used) = go(&a, None);
            assert_eq!(result.unwrap_err(), AssistantError::new("unsupported", "Proveedor no disponible en este cliente."));
            assert_eq!(used, EngineUse { engine: name, fell_back_from: None, reason: None });
            assert_eq!((agy.runs(), ds.runs()), (0, 0));
            let audit = a.memory.lock().unwrap().as_ref().unwrap().audit_list(10);
            assert_eq!(audit.iter().filter(|e| e.action_kind == "engine_settings").count(), 2);
        }
    }

    #[test]
    fn an_unwired_cli_choice_can_hop_only_once_to_the_legacy_auto_target() {
        for name in ["claude", "openai"] {
            for ready in [false, true] {
                for succeeds in [false, true] {
                    let script = if succeeds { vec![Ok(OK)] } else { vec![Err(("network", "sin red"))] };
                    let agy = Fake::new("agy", script.clone());
                    let ds = if ready { Fake::new("deepseek", script) } else { Fake::not_ready("deepseek") };
                    let a = rig(&agy, Some(&ds), name, true);
                    let target = if ready { "deepseek" } else { "agy" };
                    assert_eq!(a.engine_order(None), [name, target]);
                    let (result, used) = go(&a, None);
                    if succeeds { assert_eq!(result.unwrap().response, OK); }
                    else { assert_eq!(result.unwrap_err(), AssistantError::new("network", "sin red")); }
                    assert_eq!(used, EngineUse { engine: target, fell_back_from: Some(name), reason: Some("Proveedor no disponible en este cliente.".into()) });
                    assert_eq!((agy.runs(), ds.runs()), if ready { (0, 1) } else { (1, 0) });
                }
            }
        }
    }

    #[test]
    fn saving_a_disabled_choice_does_not_replace_the_sticky_engine() {
        for sticky in ["agy", "deepseek"] {
            let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
            let a = rig(&agy, Some(&ds), "auto", true);
            for name in ["claude", "openai"] {
                a.set_engine(name, true, 9).unwrap();
                let (result, used) = go(&a, Some(sticky));
                assert_eq!(result.unwrap().response, OK);
                assert_eq!(used, EngineUse { engine: sticky, fell_back_from: None, reason: None });
                assert_eq!(a.engine_info().effective, name, "saved selection is for the next turn");
            }
            assert_eq!((agy.runs(), ds.runs()), if sticky == "agy" { (2, 0) } else { (0, 2) });
        }
    }

    #[test]
    fn unknown_sticky_engine_never_dispatches_to_primary() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "auto", true);
        let (result, used) = go(&a, Some("unknown"));
        assert_eq!(result.unwrap_err(), AssistantError::new("unsupported", "Motor desconocido"));
        assert_eq!(used, EngineUse { engine: "unknown", fell_back_from: None, reason: None });
        assert_eq!((agy.runs(), ds.runs()), (0, 0));
    }

    #[test]
    fn capabilities_are_passive_and_do_not_guess_cli_readiness() {
        for ready in [false, true] {
            let agy = Fake::new("agy", vec![]);
            let ds = if ready { Fake::new("deepseek", vec![]) } else { Fake::not_ready("deepseek") };
            let a = rig(&agy, Some(&ds), "auto", true);
            let before = a.engine_settings();
            let audit_before = a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len();
            let capabilities = a.engine_capabilities();
            assert_eq!(capabilities.iter().map(|c| c.engine).collect::<Vec<_>>(), ["auto", "claude", "openai", "deepseek", "agy", "opencode", "anthropic-api", "openai-api", "local", "openrouter", "groq", "kimi", "zai", "gemini"]);
            for c in &capabilities[1..3] {
                assert!(c.supported, "claude and openai are enabled (T4)");
                assert_eq!((c.ready, c.reason), (Some(false), Some("CLI no encontrada.")));
            }
            assert!(capabilities.iter().all(|c| c.supported));
            assert_eq!((capabilities[0].ready, capabilities[0].reason), if ready { (Some(true), None) } else { (Some(false), Some("CLI no encontrada.")) });
            assert_eq!(capabilities[3].ready, Some(ready));
            assert_eq!(capabilities[3].reason, if ready { None } else { Some("Sin clave.") });
            assert_eq!((capabilities[4].ready, capabilities[4].reason), (Some(false), Some("CLI no encontrada.")));
            assert_eq!((capabilities[5].engine, capabilities[5].ready, capabilities[5].reason), ("opencode", Some(false), Some("CLI no encontrada.")));
            assert_eq!(agy.readiness_checks.load(Ordering::SeqCst), 0);
            assert_eq!((agy.runs(), ds.runs()), (0, 0));
            assert_eq!(a.engine_settings(), before);
            assert_eq!(a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len(), audit_before);
        }
    }


    #[test]
    fn capabilities_report_the_real_passive_state_of_each_cli() {
        use super::availability::{tests::Tmp, tests_host, Host};
        let d = Tmp::new();
        let touch = |rel: &str| { let p = d.0.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); };
        let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_owned() };
        tests_host::set(Host { path: vec![d.0.join("bin")], home: Some(d.0.join("home")), local_app_data: Some(d.0.join("local")), app_data: Some(d.0.join("roaming")), ..Host::default() });
        touch(&format!("bin/{}", exe("agy")));
        touch(&format!("home/.local/bin/{}", exe("claude")));
        touch("home/.claude/.credentials.json");
        touch(&format!("bin/{}", if cfg!(windows) { "codex.cmd" } else { "codex" }));
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, Some(&Fake::not_ready("deepseek")), "auto", true);
        let caps = a.engine_capabilities();
        assert_eq!((caps[4].ready, caps[4].reason), (Some(true), None), "agy found");
        assert_eq!((caps[0].ready, caps[0].reason), (Some(true), None), "auto resolves to agy");
        assert_eq!((caps[1].supported, caps[1].ready, caps[1].reason), (true, Some(true), None), "claude: CLI and session");
        assert_eq!((caps[2].supported, caps[2].ready, caps[2].reason), (true, Some(false), Some("Sin sesión.")), "openai: CLI without a session");
        assert_eq!((caps[0].ready, caps[0].reason), (Some(true), None), "auto resolves to agy before any CLI engine");
        assert_eq!(agy.readiness_checks.load(Ordering::SeqCst), 0, "AGY readiness writes files and is never called");
    }
    #[test]
    fn capabilities_table_matches_the_method_and_its_pinned_serialized_output() {
        // Same shape as before; claude and openai are supported (T4) with their real passive readiness (empty host: nothing installed).
        const NOT_READY: &str = r#"[{"engine":"auto","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"claude","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"openai","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"deepseek","supported":true,"ready":false,"reason":"Sin clave."},{"engine":"agy","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"opencode","supported":true,"ready":false,"reason":"CLI no encontrada."}]"#;
        const READY: &str = r#"[{"engine":"auto","supported":true,"ready":true,"reason":null},{"engine":"claude","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"openai","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"deepseek","supported":true,"ready":true,"reason":null},{"engine":"agy","supported":true,"ready":false,"reason":"CLI no encontrada."},{"engine":"opencode","supported":true,"ready":false,"reason":"CLI no encontrada."}]"#;
        for (ready, literal) in [(false, NOT_READY), (true, READY)] {
            let agy = Fake::new("agy", vec![]);
            let ds = if ready { Fake::new("deepseek", vec![]) } else { Fake::not_ready("deepseek") };
            let a = rig(&agy, Some(&ds), "auto", true);
            let caps = a.engine_capabilities();
            assert_eq!(caps[..6], capabilities_for(Some(ready), &availability::Host::current()));
            assert_eq!(serde_json::to_string(&caps[..6]).unwrap(), literal);
            for (cap, api) in caps[6..].iter().zip(api::ENGINES) {
                assert_eq!((cap.engine, cap.supported, cap.ready, cap.reason), (api.id(), true, Some(false), Some(api.model_required())));
            }
        }
        let unchecked = capabilities(None);
        for i in [0, 1, 2, 3, 5] {
            assert_eq!((unchecked[i].ready, unchecked[i].reason), (None, Some("Disponibilidad no comprobada.")));
        }
    }

    #[test]
    fn disabled_choices_do_not_hop_after_cancellation_or_oversize() {
        for name in ["claude", "openai"] {
            let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
            let a = rig(&agy, Some(&ds), name, true);
            let (result, used) = a.complete_engine("prompt", &AtomicBool::new(true), None);
            assert_eq!(result.unwrap_err(), AssistantError::new("cancelled", "Cancelado"));
            assert_eq!(used, EngineUse { engine: name, fell_back_from: None, reason: None });
            let big = "x".repeat(a.engine_input_limit(None) + 1);
            let (result, used) = a.complete_engine(&big, &AtomicBool::new(false), None);
            assert_eq!(result.unwrap_err(), AssistantError::new("oversize", "El contexto supera el límite de entrada configurado"));
            assert_eq!(used, EngineUse { engine: name, fell_back_from: None, reason: None });
            assert_eq!((agy.runs(), ds.runs()), (0, 0));
        }
    }

    // ---- Claude Code and Codex enabled (T4, S13) --------------------------------------------------------------
    fn cli_rig(engine: &str, fallback: bool, claude: Arc<dyn Provider>, openai: Arc<dyn Provider>) -> (Assistant, Arc<Fake>, Arc<Fake>) {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), engine, fallback);
        a.set_claude(claude);
        a.set_openai(openai);
        (a, agy, ds)
    }

    #[test]
    fn a_wired_cli_engine_answers_when_chosen_and_never_when_auto_decides() {
        for name in ["claude", "openai"] {
            let (claude, openai) = (Fake::new("claude", vec![]), Fake::new("openai", vec![]));
            let (a, agy, ds) = cli_rig(name, true, claude.clone(), openai.clone());
            let (reply, used) = go(&a, None);
            assert_eq!((reply.unwrap().model.as_str(), used), (name, EngineUse { engine: name, fell_back_from: None, reason: None }));
            assert_eq!((claude.runs(), openai.runs(), agy.runs(), ds.runs()), if name == "claude" { (1, 0, 0, 0) } else { (0, 1, 0, 0) });
            a.set_engine("auto", true, 9).unwrap();
            assert_eq!(a.engine_order(None), ["deepseek", "agy"], "auto with a DeepSeek key keeps DeepSeek first");
            assert_eq!(go(&a, None).1.engine, "deepseek");
            assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES);
            a.set_engine(name, true, 10).unwrap();
            assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES, "a CLI engine reads as much as the others");
        }
    }

    fn opencode_rig(deepseek_ready: bool, fallback: bool, opencode: Option<Arc<Fake>>) -> (Assistant, Arc<Fake>, Arc<Fake>) {
        let agy = Fake::new("agy", vec![]);
        let ds = if deepseek_ready { Fake::new("deepseek", vec![]) } else { Fake::not_ready("deepseek") };
        let a = rig(&agy, Some(&ds), "opencode", fallback);
        if let Some(p) = opencode { a.set_opencode(p); }
        (a, agy, ds)
    }

    #[test]
    fn a_chosen_opencode_engine_answers_and_hops_once_to_the_legacy_target_like_the_cli_engines() {
        let oc = Fake::new("opencode", vec![]);
        let (a, agy, ds) = opencode_rig(true, true, Some(oc.clone()));
        assert_eq!(a.engine_info().effective, "opencode");
        assert_eq!(a.engine_order(None), ["opencode", "deepseek"]);
        let (reply, used) = go(&a, None);
        assert_eq!((reply.unwrap().model.as_str(), used), ("opencode", EngineUse { engine: "opencode", fell_back_from: None, reason: None }));
        assert_eq!((oc.runs(), agy.runs(), ds.runs()), (1, 0, 0));
        assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES, "OpenCode reads as much as the other CLI engines");

        let bad = || Fake::new("opencode", vec![Err(("provider", "OpenCode informó un error"))]);
        let (a, agy, ds) = opencode_rig(true, true, Some(bad()));
        let (reply, used) = go(&a, None);
        assert_eq!(reply.unwrap().model, "deepseek");
        assert_eq!(used, EngineUse { engine: "deepseek", fell_back_from: Some("opencode"), reason: Some("OpenCode informó un error".into()) });
        assert_eq!((agy.runs(), ds.runs()), (0, 1), "exactly one hop");

        let (a, agy, ds) = opencode_rig(false, true, Some(bad()));
        assert_eq!(a.engine_order(None), ["opencode", "agy"], "without a DeepSeek key the hop is AGY");
        assert_eq!(go(&a, None).0.unwrap().model, "agy");
        assert_eq!((agy.runs(), ds.runs()), (1, 0));

        let (a, agy, ds) = opencode_rig(true, false, Some(bad()));
        assert_eq!(a.engine_order(None), ["opencode"]);
        assert_eq!(go(&a, None).0.unwrap_err().code, "provider", "fallback off: the failure stands");
        assert_eq!((agy.runs(), ds.runs()), (0, 0));
    }

    #[test]
    fn an_opencode_engine_the_client_did_not_wire_says_so_and_never_runs_as_another_engine() {
        let (a, agy, ds) = opencode_rig(true, false, None);
        let (reply, used) = go(&a, None);
        let e = reply.unwrap_err();
        assert_eq!((e.code, e.message.as_str(), used.engine), ("unsupported", NOT_WIRED, "opencode"));
        assert_eq!((agy.runs(), ds.runs()), (0, 0));
        let stop = AtomicBool::new(true);
        assert_eq!(a.complete_engine("prompt", &stop, None).0.unwrap_err().code, "cancelled");
    }

    #[test]
    fn auto_never_resolves_to_opencode_even_when_it_is_the_only_ready_engine() {
        let _host = host_with(&["opencode"]);
        for deepseek_ready in [true, false] {
            let oc = Fake::new("opencode", vec![]);
            let agy = Fake::new("agy", vec![]);
            let ds = if deepseek_ready { Fake::new("deepseek", vec![]) } else { Fake::not_ready("deepseek") };
            let a = rig(&agy, Some(&ds), "auto", true);
            a.set_opencode(oc.clone());
            a.set_model("opencode", "opencode-go/kimi-k2", 2).unwrap();
            let order = a.engine_order(None);
            assert!(!order.contains(&"opencode"), "auto is a fixed rule (S5): {order:?}");
            assert_eq!(order, if deepseek_ready { vec!["deepseek", "agy"] } else { vec!["agy"] });
            go(&a, None);
            assert_eq!(oc.runs(), 0);
        }
    }

    #[test]
    fn opencode_is_ready_only_with_its_executable_and_a_saved_provider_model() {
        let row = |caps: Vec<EngineCapability>| caps.into_iter().find(|c| c.engine == "opencode").expect("an opencode row");
        let unprobed = row(capabilities(None));
        assert_eq!((unprobed.supported, unprobed.ready, unprobed.reason), (true, None, Some(READINESS_UNCHECKED)));
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "opencode", false);
        {
            let _host = host_with(&[]);
            let missing = row(a.engine_capabilities());
            assert_eq!((missing.ready, missing.reason), (Some(false), Some(availability::CLI_MISSING)));
        }
        let _host = host_with(&["opencode"]);
        let no_model = row(a.engine_capabilities());
        assert_eq!((no_model.ready, no_model.reason), (Some(false), Some(crate::assistant_opencode::NO_MODEL)));
        assert_eq!(a.set_model("opencode", "kimi-k2", 2).unwrap_err(), "Modelo desconocido", "OpenCode needs provider/model");
        assert_eq!(a.engine_model("opencode"), "", "a refused name is not saved and AETHER picks none");
        let (info, saved) = a.set_engine_and_model("opencode", "opencode-go/kimi-k2", 3).unwrap();
        assert_eq!((info.engine.as_str(), info.effective, saved.as_str()), ("opencode", "opencode", "opencode-go/kimi-k2"));
        assert_eq!(a.engine_model("opencode"), "opencode-go/kimi-k2");
        let ready = row(a.engine_capabilities());
        assert_eq!((ready.ready, ready.reason), (Some(true), None));
    }

    #[test]
    fn a_failing_cli_engine_hops_once_to_the_legacy_target_and_a_tool_use_discard_is_a_failure_like_any_other() {
        for name in ["claude", "openai"] {
            let bad = |n: &'static str| Fake::new(n, vec![Err(("tool_use", "intentó usar herramientas; respuesta descartada."))]);
            let (a, agy, ds) = cli_rig(name, true, bad("claude"), bad("openai"));
            assert_eq!(a.engine_order(None), [name, "deepseek"]);
            let (reply, used) = go(&a, None);
            assert_eq!(reply.unwrap().model, "deepseek");
            assert_eq!(used, EngineUse { engine: "deepseek", fell_back_from: Some(name), reason: Some("intentó usar herramientas; respuesta descartada.".into()) });
            assert_eq!((agy.runs(), ds.runs()), (0, 1), "exactly one hop");
            let (a, ..) = cli_rig(name, false, bad("claude"), bad("openai"));
            assert_eq!(go(&a, None).0.unwrap_err().code, "tool_use", "fallback off: the failure stands");
        }
    }

    #[test]
    fn a_sticky_cli_engine_stays_first_and_the_saved_model_reaches_it_from_the_next_turn() {
        let (claude, used) = Swappable::new("claude", "sonnet");
        let (openai, _) = Swappable::new("openai", "default");
        let (a, ..) = cli_rig("auto", true, claude, openai);
        assert_eq!(a.engine_order(Some("claude")), ["claude", "deepseek"]);
        let turn = a.engine_snapshot();
        assert_eq!(a.set_model("claude", "opus", 3).unwrap(), "opus");
        assert_eq!(turn.complete("p", &AtomicBool::new(false), Some("claude")).0.unwrap().model, "sonnet", "the turn keeps the model it started with");
        assert_eq!(go(&a, Some("claude")).0.unwrap().model, "opus");
        assert_eq!(*used.lock().unwrap(), ["sonnet", "opus"]);
        assert_eq!(a.engine_model("claude"), "opus");
        assert_eq!(a.engine_model("openai"), "default");
    }

    // ---- who is first -----------------------------------------------------------------------------------------
    #[test]
    fn auto_prefers_deepseek_when_it_has_a_key_and_agy_when_it_does_not() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "auto", true);
        assert_eq!(a.engine_order(None), ["deepseek", "agy"]);
        let (r, used) = go(&a, None);
        assert_eq!(r.unwrap().response, OK);
        assert_eq!(used, EngineUse { engine: "deepseek", fell_back_from: None, reason: None });
        assert_eq!((ds.runs(), agy.runs()), (1, 0));

        let (agy, none) = (Fake::new("agy", vec![]), Fake::not_ready("deepseek"));
        let a = rig(&agy, Some(&none), "auto", true);
        assert_eq!(a.engine_order(None), ["agy"], "no key: DeepSeek is not even a fallback");
        assert_eq!(go(&a, None).1.engine, "agy");
        assert_eq!(none.runs(), 0);

        let a = rig(&agy, None, "auto", true);
        assert_eq!(a.engine_order(None), ["agy"], "no DeepSeek provider at all");
        assert!(!a.deepseek_ready());
    }

    /// A host where exactly the named CLIs are ready (the CLI and, for claude/openai, its session file). Kept alive by the caller.
    fn host_with(ready: &[&str]) -> super::availability::tests::Tmp {
        use super::availability::{tests::Tmp, tests_host, Host};
        let d = Tmp::new();
        let touch = |rel: &str| { let p = d.0.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); };
        let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_owned() };
        if ready.contains(&"agy") { touch(&format!("bin/{}", exe("agy"))); }
        if ready.contains(&"claude") { touch(&format!("bin/{}", exe("claude"))); touch("home/.claude/.credentials.json"); }
        if ready.contains(&"openai") { touch(&format!("bin/{}", if cfg!(windows) { "codex.cmd" } else { "codex" })); touch("home/.codex/auth.json"); }
        if ready.contains(&"opencode") { touch(&format!("bin/{}", exe("opencode"))); }
        tests_host::set(Host { path: vec![d.0.join("bin")], home: Some(d.0.join("home")), local_app_data: Some(d.0.join("local")), app_data: Some(d.0.join("roaming")), ..Host::default() });
        d
    }

    #[test]
    fn auto_goes_on_to_claude_then_openai_only_when_neither_deepseek_nor_agy_is_ready() {
        // (deepseek key, CLIs ready on disk, fallback) -> the order `auto` resolves to.
        let cases: &[(bool, &[&str], bool, &[&str])] = &[
            (true, &["claude", "openai"], true, &["deepseek", "agy"]),
            (false, &["agy", "claude", "openai"], true, &["agy"]),
            (false, &["claude", "openai"], true, &["claude", "openai"]),
            (false, &["claude", "openai"], false, &["claude"]),
            (false, &["claude"], true, &["claude"]),
            (false, &["openai"], true, &["openai"]),
            (false, &[], true, &["agy"]),
        ];
        for &(key, ready, fallback, expected) in cases {
            let _host = host_with(ready);
            let (claude, openai) = (Fake::new("claude", vec![]), Fake::new("openai", vec![]));
            let agy = Fake::new("agy", vec![]);
            let ds = if key { Fake::new("deepseek", vec![]) } else { Fake::not_ready("deepseek") };
            let a = rig(&agy, Some(&ds), "auto", fallback);
            a.set_claude(claude.clone());
            a.set_openai(openai.clone());
            assert_eq!(a.engine_order(None), expected, "key={key} ready={ready:?} fallback={fallback}");
            assert_eq!(a.engine_info().effective, expected[0], "the header says who answers");
            let (reply, used) = go(&a, None);
            assert_eq!(reply.unwrap().model, expected[0]);
            assert_eq!(used, EngineUse { engine: expected[0], fell_back_from: None, reason: None });
        }
    }

    #[test]
    fn auto_on_a_cli_engine_hops_only_to_the_next_ready_cli_and_says_so() {
        let _host = host_with(&["claude", "openai"]);
        let claude = Fake::new("claude", vec![Err(("network", "sin red"))]);
        let openai = Fake::new("openai", vec![]);
        let agy = Fake::new("agy", vec![]);
        let ds = Fake::not_ready("deepseek");
        let a = rig(&agy, Some(&ds), "auto", true);
        a.set_claude(claude.clone());
        a.set_openai(openai.clone());
        let (reply, used) = go(&a, None);
        assert_eq!(reply.unwrap().model, "openai");
        assert_eq!(used, EngineUse { engine: "openai", fell_back_from: Some("claude"), reason: Some("sin red".into()) });
        assert_eq!((agy.runs(), ds.runs()), (0, 0), "a CLI chosen by auto never hops to an engine that is not ready");
        assert_eq!(a.engine_order(Some("openai")), ["openai"], "a sticky openai has nothing after it");
    }

    #[test]
    fn auto_skips_a_ready_cli_this_client_did_not_wire() {
        let _host = host_with(&["claude", "openai"]);
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, Some(&Fake::not_ready("deepseek")), "auto", true);
        a.set_openai(Fake::new("openai", vec![]));
        assert_eq!(a.engine_order(None), ["openai"]);
        let a = rig(&agy, Some(&Fake::not_ready("deepseek")), "auto", true);
        assert_eq!(a.engine_order(None), ["agy"], "nothing wired: the legacy target stays");
    }

    #[test]
    fn the_auto_capability_is_ready_when_a_cli_engine_will_answer() {
        for (ready, expected) in [(&["claude"][..], (Some(true), None)), (&["openai"][..], (Some(true), None)), (&[][..], (Some(false), Some("CLI no encontrada.")))] {
            let _host = host_with(ready);
            let caps = capabilities_for(Some(false), &availability::Host::current());
            assert_eq!((caps[0].ready, caps[0].reason), expected, "{ready:?}");
        }
    }

    #[test]
    fn an_explicit_choice_wins_over_auto() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "agy", true);
        assert_eq!(a.engine_order(None), ["agy", "deepseek"]);
        assert_eq!(go(&a, None).1.engine, "agy");
        assert_eq!(ds.runs(), 0);
        let a = rig(&agy, Some(&ds), "deepseek", false);
        assert_eq!(a.engine_order(None), ["deepseek"], "fallback off: one engine only");
    }

    #[test]
    fn choosing_deepseek_without_a_key_still_tries_it_so_the_user_sees_why_and_then_falls_back() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::not_ready("deepseek"));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        assert_eq!(a.engine_order(None), ["deepseek", "agy"]);
        let (r, used) = go(&a, None);
        assert!(r.is_ok());
        assert_eq!((used.engine, used.fell_back_from), ("agy", Some("deepseek")));
        assert_eq!(agy.runs(), 1);
    }

    // ---- the hop ----------------------------------------------------------------------------------------------
    #[test]
    fn a_failing_engine_hands_the_same_call_to_the_other_once_and_says_why() {
        for code in ["network", "timeout", "rate_limited", "server", "no_balance", "unauthorized", "invalid", "tool_use", "provider", "no_key"] {
            let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![Err((code, "se cayó"))]));
            let a = rig(&agy, Some(&ds), "deepseek", true);
            let (r, used) = go(&a, None);
            assert_eq!(r.unwrap().response, OK, "{code}");
            assert_eq!(used, EngineUse { engine: "agy", fell_back_from: Some("deepseek"), reason: Some("se cayó".into()) }, "{code}");
            assert_eq!((ds.runs(), agy.runs()), (1, 1), "{code}");
        }
    }

    #[test]
    fn the_hop_goes_both_ways() {
        let (agy, ds) = (Fake::new("agy", vec![Err(("provider", "AGY informó un error"))]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "agy", true);
        let (r, used) = go(&a, None);
        assert!(r.is_ok());
        assert_eq!((used.engine, used.fell_back_from, used.reason.as_deref()), ("deepseek", Some("agy"), Some("AGY informó un error")));
    }

    #[test]
    fn with_the_fallback_off_a_failure_is_just_a_failure() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![Err(("network", "sin red"))]));
        let a = rig(&agy, Some(&ds), "deepseek", false);
        let (r, used) = go(&a, None);
        assert_eq!(r.unwrap_err().code, "network");
        assert_eq!(used, EngineUse { engine: "deepseek", fell_back_from: None, reason: None });
        assert_eq!(agy.runs(), 0);
    }

    #[test]
    fn a_cancel_is_never_retried_on_the_other_engine() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![Err(("cancelled", "Cancelado"))]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        let (r, used) = go(&a, None);
        assert_eq!(r.unwrap_err().code, "cancelled");
        assert_eq!(used.engine, "deepseek");
        assert_eq!(agy.runs(), 0);
    }

    #[test]
    fn when_both_fail_the_second_error_is_the_one_reported_with_the_first_as_the_reason() {
        let (agy, ds) = (Fake::new("agy", vec![Err(("provider", "AGY informó un error"))]), Fake::new("deepseek", vec![Err(("no_balance", "sin saldo"))]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        let (r, used) = go(&a, None);
        assert_eq!(r.unwrap_err().code, "provider");
        assert_eq!((used.engine, used.fell_back_from, used.reason.as_deref()), ("agy", Some("deepseek"), Some("sin saldo")));
        assert_eq!((ds.runs(), agy.runs()), (1, 1), "exactly one hop, no ping-pong");
    }

    #[test]
    fn a_prompt_too_big_for_the_other_engine_is_not_handed_over() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![Err(("network", "sin red"))]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        let big = "x".repeat(DEEPSEEK_INPUT_BYTES + 1);
        let (r, used) = a.complete_engine(&big, &AtomicBool::new(false), None);
        assert_eq!(r.unwrap_err().code, "network", "the first error stands");
        assert_eq!((used.engine, used.fell_back_from), ("deepseek", None));
        assert_eq!(agy.runs(), 0, "AGY would only have said oversize");
    }

    // ---- sticky for the turn and the budgets ---------------------------------------------------------------------
    #[test]
    fn the_engine_that_worked_stays_first_for_the_rest_of_the_turn() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        assert_eq!(a.engine_order(Some("agy")), ["agy", "deepseek"]);
        let (_, used) = go(&a, Some("agy"));
        assert_eq!(used.engine, "agy");
        assert_eq!(ds.runs(), 0, "DeepSeek is not asked again after it failed this turn");
    }

    #[test]
    fn a_sticky_deepseek_is_ignored_when_it_cannot_be_used_at_all() {
        let (agy, none) = (Fake::new("agy", vec![]), Fake::not_ready("deepseek"));
        let a = rig(&agy, Some(&none), "auto", true);
        assert_eq!(a.engine_order(Some("deepseek")), ["deepseek", "agy"], "the turn already settled on it: it is tried first and the hop still works");
    }

    #[test]
    fn each_engine_gets_its_own_input_budget() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES);
        assert_eq!(a.engine_input_limit(Some("agy")), DEEPSEEK_INPUT_BYTES);
        go(&a, None);
        assert_eq!(*ds.limits.lock().unwrap(), vec![DEEPSEEK_INPUT_BYTES], "the provider receives the engine's own limit");
        let a = rig(&agy, Some(&ds), "agy", true);
        assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES);
        go(&a, None);
        assert_eq!(*agy.limits.lock().unwrap(), vec![DEEPSEEK_INPUT_BYTES]);
    }

    #[test]
    fn a_changed_setting_applies_to_the_next_call_without_a_restart() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "agy", true);
        assert_eq!(go(&a, None).1.engine, "agy");
        a.memory.lock().unwrap().as_ref().unwrap().set_engine_settings(&EngineSettings { engine: "deepseek".into(), fallback: true }, 5).unwrap();
        assert_eq!(go(&a, None).1.engine, "deepseek");
    }

    #[test]
    fn the_settings_screen_sees_the_choice_what_it_resolves_to_and_whether_deepseek_has_a_key() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "auto", true);
        let info = a.engine_info();
        assert_eq!((info.engine.as_str(), info.fallback, info.effective, info.deepseek_ready), ("auto", true, "deepseek", true));
        assert_eq!(serde_json::to_value(&info).unwrap(), serde_json::json!({"engine": "auto", "fallback": true, "effective": "deepseek", "deepseekReady": true}));
        let none = Fake::not_ready("deepseek");
        let a = rig(&agy, Some(&none), "auto", true);
        assert_eq!((a.engine_info().effective, a.engine_info().deepseek_ready), ("agy", false), "auto without a key is AGY");
        let a = rig(&agy, None, "deepseek", false);
        assert_eq!(a.engine_info().effective, "deepseek", "an explicit choice is shown as chosen, even without a key");
    }

    #[test]
    fn choosing_an_engine_is_saved_audited_and_applies_at_once() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "auto", true);
        let info = a.set_engine("agy", false, 9).unwrap();
        assert_eq!((info.engine.as_str(), info.fallback, info.effective), ("agy", false, "agy"));
        assert_eq!(go(&a, None).1.engine, "agy");
        assert_eq!(a.engine_order(None), ["agy"]);
        let audit = a.memory.lock().unwrap().as_ref().unwrap().audit_list(5);
        assert_eq!(audit.iter().filter(|e| e.action_kind == "engine_settings").count(), 2, "the rig's own choice and this one");
    }

    #[test]
    fn an_unknown_engine_or_a_missing_memory_is_an_error_and_changes_nothing() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "deepseek", true);
        let before = a.engine_info();
        let audit_before = a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len();
        for unknown in ["gpt", "", "Claude", " auto", "openai "] {
            assert_eq!(a.set_engine(unknown, false, 1).unwrap_err(), "Motor desconocido");
            assert_eq!(a.engine_info(), before);
            assert_eq!(a.engine_settings(), EngineSettings { engine: "deepseek".into(), fallback: true });
            assert_eq!(a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len(), audit_before);
        }
        let bare = Assistant::new(Arc::new(EventStore::new(10)), agy.clone() as Arc<dyn Provider>, None, Limits::default());
        assert!(bare.set_engine("agy", true, 1).unwrap_err().contains("memoria"));
    }

    #[test]
    fn without_a_saved_setting_the_engine_is_auto_with_the_fallback_on() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = Assistant::new(Arc::new(EventStore::new(10)), agy.clone() as Arc<dyn Provider>, None, Limits::default());
        a.set_deepseek(ds.clone() as Arc<dyn Provider>);
        assert_eq!(a.engine_settings(), EngineSettings::default());
        assert_eq!(a.engine_order(None), ["deepseek", "agy"], "no memory wired: still sensible");
    }

    // ---- models (T3, S10) ---------------------------------------------------------------------------------------
    /// A provider that can be rebuilt for another model, and says which model each run used.
    struct Swappable { name: &'static str, model: String, used: Arc<Mutex<Vec<String>>> }
    impl Swappable {
        fn new(name: &'static str, model: &str) -> (Arc<Self>, Arc<Mutex<Vec<String>>>) {
            let used = Arc::new(Mutex::new(vec![]));
            (Arc::new(Self { name, model: model.into(), used: used.clone() }), used)
        }
    }
    impl Provider for Swappable {
        fn name(&self) -> &'static str { self.name }
        fn model(&self) -> String { self.model.clone() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Self { name: self.name, model: model.into(), used: self.used.clone() }))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            self.used.lock().unwrap().push(self.model.clone());
            Ok(ProviderReply { response: OK.into(), model: self.model.clone(), usage: None })
        }
    }
    fn swap_rig(engine: &str) -> (Assistant, Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<String>>>) {
        let (agy, agy_used) = Swappable::new("agy", "gemini-4-hydrogen-low");
        let (ds, ds_used) = Swappable::new("deepseek", "deepseek-flash");
        let a = Assistant::new(Arc::new(EventStore::new(10)), agy as Arc<dyn Provider>, None, Limits::default());
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        memory.set_engine_settings(&EngineSettings { engine: engine.into(), fallback: false }, 1).unwrap();
        a.set_memory(memory);
        a.set_deepseek(ds as Arc<dyn Provider>);
        (a, agy_used, ds_used)
    }

    #[test]
    fn a_saved_model_reaches_the_provider_from_the_next_turn_and_never_mixes_inside_a_turn() {
        let (a, _, ds_used) = swap_rig("deepseek");
        let turn = a.engine_snapshot();
        assert_eq!(a.set_model("deepseek", "deepseek-v4-pro", 9).unwrap(), "deepseek-v4-pro");
        for _ in 0..2 {
            let (reply, _) = turn.complete("prompt", &AtomicBool::new(false), Some("deepseek"));
            assert_eq!(reply.unwrap().model, "deepseek-flash", "the turn that started before the change keeps its model");
        }
        let (reply, used) = a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None);
        assert_eq!((reply.unwrap().model.as_str(), used.engine), ("deepseek-v4-pro", "deepseek"));
        assert_eq!(*ds_used.lock().unwrap(), ["deepseek-flash", "deepseek-flash", "deepseek-v4-pro"]);
    }

    #[test]
    fn chat_model_is_frozen_in_its_snapshot_without_changing_the_saved_default() {
        let (a, _, ds_used) = swap_rig("deepseek");
        a.set_model("deepseek", "deepseek-v4-pro", 7).unwrap();
        let temporary = a.chat_snapshot(false, vec![("deepseek".into(), "chat-only-model".into())]);
        let (reply, used) = temporary.complete("prompt", &AtomicBool::new(false), None);
        assert_eq!((reply.unwrap().model.as_str(), used.engine), ("chat-only-model", "deepseek"));
        assert_eq!(a.engine_model("deepseek"), "deepseek-v4-pro");
        assert_eq!(a.memory.lock().unwrap().as_ref().unwrap().engine_models()["deepseek"], "deepseek-v4-pro");
        assert_eq!(*ds_used.lock().unwrap(), ["chat-only-model"]);
    }

    #[test]
    fn the_agy_model_is_chosen_the_same_way_and_the_other_engine_is_untouched() {
        let (a, agy_used, ds_used) = swap_rig("agy");
        a.set_model("agy", "gemini-4-hydrogen-low", 5).unwrap();
        a.set_model("deepseek", "deepseek-v4-pro", 6).unwrap();
        let (reply, used) = go(&a, None);
        assert_eq!((reply.unwrap().model.as_str(), used.engine), ("gemini-4-hydrogen-low", "agy"));
        assert_eq!((agy_used.lock().unwrap().len(), ds_used.lock().unwrap().len()), (1, 0));
    }

    #[test]
    fn without_a_saved_model_the_provider_keeps_its_own() {
        let (a, _, _) = swap_rig("deepseek");
        assert_eq!(a.engine_model("deepseek"), "deepseek-flash");
        assert_eq!(a.engine_model("agy"), "gemini-4-hydrogen-low");
        assert_eq!(a.engine_model("claude"), "claude-sonnet-5-5", "a provider that is not wired falls back to the table's default");
        assert_eq!(go(&a, None).0.unwrap().model, "deepseek-flash");
        a.set_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        assert_eq!(a.engine_model("deepseek"), "deepseek-v4-pro");
    }

    #[test]
    fn an_unknown_model_or_engine_is_an_error_that_writes_nothing() {
        let (a, _, _) = swap_rig("deepseek");
        a.set_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        let audit = |a: &Assistant| a.memory.lock().unwrap().as_ref().unwrap().audit_list(100);
        let before = (audit(&a), a.engine_model("deepseek"), a.engine_settings());
        for (engine, model) in [("deepseek", "gpt-9"), ("deepseek", "sonnet"), ("auto", "deepseek-flash"), ("gpt", "x"), ("deepseek", "")] {
            assert!(a.set_model(engine, model, 9).is_err(), "{engine}/{model}");
            assert_eq!((audit(&a), a.engine_model("deepseek"), a.engine_settings()), before);
        }
        assert_eq!(a.set_model("deepseek", "nope", 9).unwrap_err(), "Modelo desconocido");
        assert_eq!(a.set_model("gpt", "nope", 9).unwrap_err(), "Motor desconocido");
        let bare = Assistant::new(Arc::new(EventStore::new(10)), Fake::new("agy", vec![]) as Arc<dyn Provider>, None, Limits::default());
        assert!(bare.set_model("agy", "gemini-4-hydrogen-low", 1).unwrap_err().contains("memoria"));
    }

    #[test]
    fn the_engine_save_keeps_the_models_and_the_engine_info_shape_does_not_change() {
        let (a, _, _) = swap_rig("deepseek");
        a.set_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        a.set_model("claude", "opus", 4).unwrap();
        let info = a.set_engine("agy", true, 5).unwrap();
        assert_eq!(serde_json::to_value(&info).unwrap().as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["deepseekReady", "effective", "engine", "fallback"]);
        assert_eq!(a.engine_model("deepseek"), "deepseek-v4-pro");
        assert_eq!(a.engine_model("claude"), "opus");
    }

    #[test]
    fn an_unwired_provider_may_store_a_model_preference_and_still_never_runs() {
        let (a, agy_used, ds_used) = swap_rig("claude");
        assert_eq!(a.set_model("claude", "opus", 3).unwrap(), "opus");
        assert_eq!(a.engine_model("claude"), "opus");
        let (result, used) = go(&a, None);
        assert_eq!(result.unwrap_err().code, "unsupported");
        assert_eq!(used.engine, "claude");
        assert_eq!((agy_used.lock().unwrap().len(), ds_used.lock().unwrap().len()), (0, 0));
    }

    #[test]
    fn the_engine_and_its_model_are_saved_together_and_a_refusal_changes_neither() {
        let (a, _, _) = swap_rig("auto");
        let (info, model) = a.set_engine_and_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        assert_eq!((info.engine.as_str(), info.effective, model.as_str()), ("deepseek", "deepseek", "deepseek-v4-pro"));
        assert_eq!((a.engine_settings().engine, a.engine_model("deepseek")), ("deepseek".to_owned(), "deepseek-v4-pro".to_owned()));
        for (engine, model, why) in [("agy", "deepseek-flash", "Modelo desconocido"), ("auto", "x", "Motor desconocido"), ("gpt", "x", "Motor desconocido")] {
            assert_eq!(a.set_engine_and_model(engine, model, 9).unwrap_err(), why, "{engine}/{model}");
            assert_eq!((a.engine_settings().engine, a.engine_model("deepseek")), ("deepseek".to_owned(), "deepseek-v4-pro".to_owned()));
        }
        let bare = Assistant::new(Arc::new(EventStore::new(10)), Swappable::new("agy", "m").0 as Arc<dyn Provider>, None, Limits::default());
        assert!(bare.set_engine_and_model("agy", "gemini-4-hydrogen-low", 1).unwrap_err().contains("memoria"));
    }

    #[test]
    fn the_active_engine_and_model_follow_what_auto_resolves_to() {
        let (a, _, _) = swap_rig("auto");
        assert_eq!(a.active_model(), ("deepseek", "deepseek-flash".to_owned()));
        a.set_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        assert_eq!(a.active_model(), ("deepseek", "deepseek-v4-pro".to_owned()));
        a.set_engine("agy", true, 4).unwrap();
        assert_eq!(a.active_model(), ("agy", "gemini-4-hydrogen-low".to_owned()));
    }

    #[test]
    fn engine_info_reads_the_deepseek_key_once() {
        let (agy, ds) = (Fake::new("agy", vec![]), Fake::new("deepseek", vec![]));
        let a = rig(&agy, Some(&ds), "auto", true);
        let before = ds.readiness_checks.load(Ordering::SeqCst);
        let info = a.engine_info();
        assert_eq!((info.effective, info.deepseek_ready), ("deepseek", true));
        assert_eq!(ds.readiness_checks.load(Ordering::SeqCst) - before, 1, "one credential read per call");
    }

    #[test]
    fn model_default_clears_the_saved_model_with_one_audited_write() {
        let (a, _, _) = swap_rig("deepseek");
        a.set_model("deepseek", "deepseek-v4-pro", 3).unwrap();
        a.set_model("claude", "opus", 4).unwrap();
        let audit = |a: &Assistant| a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len();
        let before = audit(&a);
        a.clear_model("deepseek", 5).unwrap();
        assert_eq!(audit(&a), before + 1);
        assert_eq!(a.engine_model("deepseek"), "deepseek-flash", "the provider's own model applies again");
        assert_eq!(a.engine_model("claude"), "opus", "other engines keep theirs");
        a.clear_model("deepseek", 6).unwrap();
        assert_eq!(audit(&a), before + 1, "nothing saved: nothing written");
        assert_eq!(a.clear_model("auto", 7).unwrap_err(), "Motor desconocido");
    }

    // ---- efforts (T2, S2, S3) -----------------------------------------------------------------------------------
    /// A provider that can be rebuilt for another effort, and says which model and effort each run used.
    struct Leveled { name: &'static str, model: String, effort: Option<String>, used: Arc<Mutex<Vec<(String, Option<String>)>>> }
    impl Leveled {
        fn new(name: &'static str, model: &str) -> (Arc<Self>, Arc<Mutex<Vec<(String, Option<String>)>>>) {
            let used = Arc::new(Mutex::new(vec![]));
            (Arc::new(Self { name, model: model.into(), effort: None, used: used.clone() }), used)
        }
    }
    impl Provider for Leveled {
        fn name(&self) -> &'static str { self.name }
        fn model(&self) -> String { self.model.clone() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Self { name: self.name, model: model.into(), effort: None, used: self.used.clone() }))
        }
        fn effort(&self) -> Option<String> { self.effort.clone() }
        fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
            let effort = models::find_effort(self.name, &self.model, effort)?;
            Some(Arc::new(Self { name: self.name, model: self.model.clone(), effort: Some(effort.into()), used: self.used.clone() }))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            self.used.lock().unwrap().push((self.model.clone(), self.effort.clone()));
            Ok(ProviderReply { response: OK.into(), model: self.model.clone(), usage: None })
        }
    }
    type Used = Arc<Mutex<Vec<(String, Option<String>)>>>;
    fn level_rig(engine: &str) -> (Assistant, Used, Used) {
        let (agy, agy_used) = Leveled::new("agy", "gemini-4-hydrogen-high");
        let (claude, claude_used) = Leveled::new("claude", "claude-opus-5-5");
        let a = Assistant::new(Arc::new(EventStore::new(10)), agy as Arc<dyn Provider>, None, Limits::default());
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        memory.set_engine_settings(&EngineSettings { engine: engine.into(), fallback: false }, 1).unwrap();
        a.set_memory(memory);
        a.set_claude(claude as Arc<dyn Provider>);
        (a, agy_used, claude_used)
    }
    fn audits(a: &Assistant) -> usize { a.memory.lock().unwrap().as_ref().unwrap().audit_list(100).len() }

    #[test]
    fn a_saved_effort_reaches_the_provider_from_the_next_turn_and_never_mixes_inside_a_turn() {
        let (a, _, claude_used) = level_rig("claude");
        let turn = a.engine_snapshot();
        assert_eq!(a.set_effort("claude", "XHigh", 9).unwrap(), ("xhigh".to_owned(), "claude-opus-5-5".to_owned()));
        for _ in 0..2 {
            turn.complete("prompt", &AtomicBool::new(false), Some("claude")).0.unwrap();
        }
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*claude_used.lock().unwrap(), [("claude-opus-5-5".to_owned(), None), ("claude-opus-5-5".to_owned(), None), ("claude-opus-5-5".to_owned(), Some("xhigh".to_owned()))]);
    }

    #[test]
    fn a_deeper_snapshot_raises_the_turn_effort_one_level_and_never_the_users_own_choice() {
        let (a, _, claude_used) = level_rig("claude");
        let run = |s: EngineSnapshot| s.complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        // Haiku's quick turn level goes to medium; a model already at medium by default keeps it.
        a.set_model("claude", "claude-haiku-5-5", 2).unwrap();
        run(a.engine_snapshot());
        run(a.engine_snapshot_deeper());
        a.set_model("claude", "claude-opus-5-5", 3).unwrap();
        run(a.engine_snapshot_deeper());
        // A level the user chose stays as chosen.
        a.set_effort("claude", "low", 4).unwrap();
        run(a.engine_snapshot_deeper());
        let used: Vec<String> = claude_used.lock().unwrap().iter().map(|(_, e)| e.clone().unwrap_or_default()).collect();
        assert_eq!(used[..2], ["low", "medium"]);
        assert_eq!(used[3], "low");
        assert_ne!(used[2], "high", "never up to high");
        // DeepSeek's thinking-off default goes one step, to low; high and above never go down.
        assert_eq!(deeper_level("deepseek", "deepseek-flash", None), Some("low"));
        assert_eq!(deeper_level("claude", "claude-haiku-5-5", Some("xhigh")), None);
        assert_eq!(deeper_level("openai", "gpt-5.6-terra", None), None, "Codex's medium default stays");
    }

    #[test]
    fn a_file_review_keeps_the_chosen_engine_and_its_model() {
        let (a, _, claude_used) = level_rig("claude");
        let (codex, codex_used) = Leveled::new("openai", "gpt-5.6-terra");
        a.set_openai(codex as Arc<dyn Provider>);
        let review = a.engine_snapshot_deeper();
        assert_eq!(review.order(None), ["claude"], "a chosen engine is never replaced by the reviewer");
        let (reply, used) = review.complete("prompt", &AtomicBool::new(false), None);
        reply.unwrap();
        assert_eq!(used.engine, "claude");
        assert_eq!(claude_used.lock().unwrap()[0].0, "claude-opus-5-5");
        assert!(codex_used.lock().unwrap().is_empty());
        // Codex chosen: its own model answers the review, not the reviewer's.
        let (a, _, _) = level_rig("openai");
        let (codex, codex_used) = Leveled::new("openai", "gpt-5.6-terra");
        a.set_openai(codex as Arc<dyn Provider>);
        a.engine_snapshot_deeper().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(codex_used.lock().unwrap()[0].0, "gpt-5.6-terra");
    }

    #[test]
    fn with_auto_a_file_review_asks_the_reviewer_first_and_hops_to_what_auto_resolves_to() {
        let (a, agy_used, claude_used) = level_rig("auto");
        // Without Codex the review stays on what auto resolves to.
        assert_eq!(a.engine_snapshot_deeper().order(None), ["agy"]);
        let (codex, codex_used) = Leveled::new("openai", "gpt-5.6-terra");
        a.set_openai(codex as Arc<dyn Provider>);
        let review = a.engine_snapshot_deeper();
        assert_eq!(review.order(None), ["openai", "agy"], "the reviewer first, auto's engine if it fails");
        assert_eq!(review.order(Some("agy")), ["agy"], "once auto's engine answered, its own order");
        review.complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*codex_used.lock().unwrap(), [(REVIEW_MODEL.to_owned(), Some(REVIEW_EFFORT.to_owned()))]);
        assert_eq!(a.engine_snapshot().order(None), ["agy"], "an ordinary turn is unchanged");
        // Another reviewer engine, on its own model.
        a.set_reviewer(Reviewer { engine: "claude", model: "claude-sonnet-5-5".into(), effort: Some("low".into()) });
        let review = a.engine_snapshot_deeper();
        assert_eq!(review.order(None), ["claude", "agy"]);
        review.complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*claude_used.lock().unwrap(), [("claude-sonnet-5-5".to_owned(), Some("low".to_owned()))]);
        assert!(agy_used.lock().unwrap().is_empty());
    }

    #[test]
    fn the_effort_is_applied_after_the_model_in_the_same_snapshot() {
        let (a, _, claude_used) = level_rig("claude");
        a.set_model("claude", "claude-sonnet-4-6", 2).unwrap();
        a.set_effort("claude", "max", 3).unwrap();
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*claude_used.lock().unwrap(), [("claude-sonnet-4-6".to_owned(), Some("max".to_owned()))]);
    }

    #[test]
    fn a_provider_without_a_separate_effort_keeps_running_unchanged() {
        let (a, _, ds_used) = swap_rig("deepseek");
        a.set_effort("deepseek", "high", 3).unwrap();
        assert_eq!(a.engine_effort("deepseek"), Some("high".to_owned()), "saved even if the provider ignores it");
        let (reply, _) = a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None);
        assert_eq!(reply.unwrap().model, "deepseek-flash");
        assert_eq!(*ds_used.lock().unwrap(), ["deepseek-flash"]);
    }

    #[test]
    fn choosing_an_effort_is_audited_once_and_returns_the_table_spelling_and_the_current_model() {
        let (a, _, _) = level_rig("claude");
        let before = audits(&a);
        assert_eq!(a.set_effort("claude", "HIGH", 5).unwrap(), ("high".to_owned(), "claude-opus-5-5".to_owned()));
        assert_eq!(audits(&a), before + 1);
        assert_eq!(a.engine_effort("claude"), Some("high".to_owned()));
        assert_eq!(a.engine_model("claude"), "claude-opus-5-5", "the model is untouched");
        assert_eq!(a.memory.lock().unwrap().as_ref().unwrap().engine_models().len(), 0);
        assert_eq!(a.set_effort("claude", "high", 6).unwrap().0, "high");
        assert_eq!(audits(&a), before + 1, "the same effort again writes nothing");
    }

    #[test]
    fn an_agy_effort_is_a_model_change_to_the_sibling_id() {
        let (a, agy_used, _) = level_rig("agy");
        assert_eq!(a.set_effort("agy", "xhigh", 4).unwrap(), ("xhigh".to_owned(), "gemini-4-hydrogen-xhigh".to_owned()));
        assert_eq!(a.engine_model("agy"), "gemini-4-hydrogen-xhigh");
        assert_eq!(a.engine_effort("agy"), Some("xhigh".to_owned()));
        assert!(a.memory.lock().unwrap().as_ref().unwrap().engine_efforts().is_empty(), "AGY never has a separate effort");
        // the saved model id is what the provider is rebuilt with next turn
        let (reply, _) = go(&a, None);
        assert_eq!(reply.unwrap().model, "gemini-4-hydrogen-xhigh");
        assert_eq!(agy_used.lock().unwrap().last().unwrap(), &("gemini-4-hydrogen-xhigh".to_owned(), None));
    }

    #[test]
    fn an_effort_refusal_changes_nothing() {
        let (a, _, _) = level_rig("claude");
        a.set_effort("claude", "high", 3).unwrap();
        let snapshot = |a: &Assistant| (audits(a), a.engine_effort("claude"), a.engine_effort("agy"), a.engine_model("agy"), a.engine_settings());
        let before = snapshot(&a);
        for (engine, effort, why) in [("claude", "ultra", "Esfuerzo desconocido"), ("claude", "", "Esfuerzo desconocido"), ("agy", "max", "Esfuerzo desconocido"), ("auto", "high", "Motor desconocido"), ("gpt", "high", "Motor desconocido")] {
            assert_eq!(a.set_effort(engine, effort, 9).unwrap_err(), why, "{engine}/{effort}");
            assert_eq!(snapshot(&a), before, "{engine}/{effort}");
        }
        let bare = Assistant::new(Arc::new(EventStore::new(10)), Swappable::new("agy", "m").0 as Arc<dyn Provider>, None, Limits::default());
        assert!(bare.set_effort("claude", "high", 1).unwrap_err().contains("memoria"));
        assert!(bare.clear_effort("claude", 1).unwrap_err().contains("memoria"));
    }

    #[test]
    fn clearing_an_effort_is_one_audited_write_and_agy_refuses() {
        let (a, _, _) = level_rig("claude");
        a.set_effort("claude", "xhigh", 3).unwrap();
        let before = audits(&a);
        a.clear_effort("claude", 4).unwrap();
        assert_eq!((audits(&a), a.engine_effort("claude")), (before + 1, Some("medium".to_owned())), "the model's own default applies again");
        a.clear_effort("claude", 5).unwrap();
        assert_eq!(audits(&a), before + 1, "nothing saved: nothing written");
        assert_eq!(a.clear_effort("agy", 6).unwrap_err(), "Antigravity lleva el esfuerzo en el modelo: elige otro nivel con /effort");
        assert_eq!(a.clear_effort("auto", 6).unwrap_err(), "Motor desconocido");
        assert_eq!((audits(&a), a.engine_model("agy")), (before + 1, "gemini-4-hydrogen-high".to_owned()));
    }

    #[test]
    fn the_effort_used_next_is_the_saved_one_else_the_models_default() {
        let (a, _, _) = level_rig("claude");
        assert_eq!(a.engine_effort("claude"), Some("medium".to_owned()), "claude-opus-5-5 defaults to medium");
        assert_eq!(a.engine_effort("agy"), Some("high".to_owned()), "the suffix of the AGY model id");
        assert_eq!(a.engine_effort("deepseek"), Some("none".to_owned()), "what DeepSeek has always been sent");
        assert_eq!(a.engine_effort("openai"), None, "the default Codex model passes no effort");
        assert_eq!(a.engine_effort("auto"), None);
        a.set_effort("claude", "low", 3).unwrap();
        assert_eq!(a.engine_effort("claude"), Some("low".to_owned()));
    }

    /// odd/tasks/aether-haiku-latency-live-detection.md S6: AETHER's turns on Haiku think at low effort unless the user
    /// saved another; the other models keep sending what they sent before (nothing: the CLI's own default).
    #[test]
    fn haiku_turns_use_low_effort_unless_one_was_saved_and_other_models_are_unchanged() {
        let (a, _, claude_used) = level_rig("claude");
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*claude_used.lock().unwrap(), [("claude-opus-5-5".to_owned(), None)], "opus: no effort passed, as before");
        a.set_model("claude", "claude-haiku-5-5", 3).unwrap();
        assert_eq!(a.engine_effort("claude"), Some("low".to_owned()), "what the panel shows is what is sent");
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(claude_used.lock().unwrap().last().cloned(), Some(("claude-haiku-5-5".to_owned(), Some("low".to_owned()))));
        a.set_effort("claude", "high", 4).unwrap();
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(claude_used.lock().unwrap().last().cloned(), Some(("claude-haiku-5-5".to_owned(), Some("high".to_owned()))), "a saved effort wins");
        // The launch advice keeps the model table's default.
        assert_eq!(models::default_effort("claude", "claude-haiku-5-5"), Some("medium"));
    }

    #[test]
    fn a_model_change_drops_the_effort_the_new_model_lacks_and_the_engine_falls_back_to_its_default() {
        let (a, _, claude_used) = level_rig("claude");
        a.set_effort("claude", "xhigh", 3).unwrap();
        a.set_model("claude", "claude-opus-4-6", 4).unwrap();
        assert_eq!(a.engine_effort("claude"), Some("high".to_owned()));
        a.engine_snapshot().complete("prompt", &AtomicBool::new(false), None).0.unwrap();
        assert_eq!(*claude_used.lock().unwrap(), [("claude-opus-4-6".to_owned(), None)]);
    }

    fn local(model: Option<&str>) -> Arc<dyn Provider> { Arc::new(crate::assistant_local::LocalProvider::new(None, model)) }

    #[test]
    fn registry_pins_a_chosen_local_engine_never_falls_back_to_a_cloud_engine_even_with_the_fallback_on() {
        const DOWN: &str = "No se pudo conectar con el servidor local (¿está abierto Ollama?).";
        for deepseek_ready in [false, true] {
            let agy = Fake::new("agy", vec![Ok(OK)]);
            let ds = if deepseek_ready { Fake::new("deepseek", vec![Ok(OK)]) } else { Fake::not_ready("deepseek") };
            let fake_local = Fake::new("local", vec![Err(("network", DOWN))]);
            let a = rig(&agy, Some(&ds), "local", true);
            a.set_api(api::Engine::Local, fake_local.clone());
            assert!(a.engine_snapshot().is_direct_api(), "local is a direct API");
            assert_eq!(a.engine_order(None), ["local"]);
            let (result, used) = go(&a, None);
            assert_eq!(result.unwrap_err(), AssistantError::new("network", DOWN));
            assert_eq!(used, EngineUse { engine: "local", fell_back_from: None, reason: None });
            assert_eq!((fake_local.runs(), agy.runs(), ds.runs()), (1, 0, 0), "no other provider was called");
        }
    }

    #[test]
    fn a_chosen_openrouter_engine_falls_back_like_the_other_keyed_apis_only_when_the_fallback_is_on() {
        const DOWN: &str = "No se pudo conectar.";
        for id in ["openrouter", "groq", "kimi", "zai", "gemini"] {
            for (fallback, answered_by, fell_back_from) in [(true, "agy", Some(id)), (false, id, None)] {
                let agy = Fake::new("agy", vec![Ok(OK)]);
                let router = Fake::new(id, vec![Err(("network", DOWN))]);
                let a = rig(&agy, None, id, fallback);
                a.set_api(api::Engine::Compat(id), router.clone());
                assert!(a.engine_snapshot().is_direct_api(), "{id}: a direct API");
                let (result, used) = go(&a, None);
                assert_eq!((used.engine, used.fell_back_from, result.is_ok()), (answered_by, fell_back_from, fallback), "{id} fallback {fallback}");
                assert_eq!((router.runs(), agy.runs()), (1, usize::from(fallback)), "{id}");
            }
        }
    }

    #[test]
    fn registry_pins_auto_never_resolves_to_local_and_the_keyed_apis_still_fall_back() {
        let agy = Fake::new("agy", vec![Ok(OK)]);
        let ds = Fake::not_ready("deepseek");
        let a = rig(&agy, Some(&ds), "auto", true);
        a.set_api(api::Engine::Local, Fake::new("local", vec![]));
        assert_eq!(a.engine_order(None), ["agy"]);
        assert_eq!(a.engine_info().effective, "agy");
        assert!(a.engine_snapshot().provider_for("local").is_none(), "an unselected direct API is never handed out");
        assert_eq!(a.engine_input_limit(None), DEEPSEEK_INPUT_BYTES);
        a.set_api(api::Engine::OpenAi, Fake::new("openai-api", vec![]));
        a.set_engine("openai-api", true, 3).unwrap();
        assert_eq!(a.engine_order(None), ["openai-api", "agy"]);
    }

    #[test]
    fn registry_pins_local_takes_any_valid_model_name_and_every_other_engine_stays_strict() {
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "local", true);
        a.set_api(api::Engine::Local, local(None));
        assert_eq!(a.engine_model("local"), "");
        assert_eq!(a.set_model("local", "qwen3:4b", 5), Ok("qwen3:4b".to_owned()));
        assert_eq!(a.engine_model("local"), "qwen3:4b");
        assert_eq!(a.set_model("local", "Llama3.2:3b-Instruct", 6), Ok("Llama3.2:3b-Instruct".to_owned()), "the name is kept as typed");
        for bad in ["", "-x", "two words", "a\nb", &"x".repeat(65)] {
            assert_eq!(a.set_model("local", bad, 7), Err("Modelo desconocido".to_owned()), "{bad:?}");
        }
        assert_eq!(a.engine_model("local"), "Llama3.2:3b-Instruct", "a refusal changes nothing");
        assert_eq!(a.set_model("deepseek", "qwen3:4b", 8), Err("Modelo desconocido".to_owned()));
        assert_eq!(a.set_model("auto", "qwen3:4b", 8), Err("Motor desconocido".to_owned()));
        assert_eq!(a.set_model("llama", "qwen3:4b", 8), Err("Motor desconocido".to_owned()));
        let (info, saved) = a.set_engine_and_model("local", "gemma3:1b", 9).unwrap();
        assert_eq!((info.effective, saved.as_str()), ("local", "gemma3:1b"));
        assert_eq!(a.engine_model("local"), "gemma3:1b");
        assert!(a.set_effort("local", "high", 10).is_err(), "local has no efforts");
        assert_eq!(a.engine_effort("local"), None);
        a.clear_model("local", 11).unwrap();
        assert_eq!(a.engine_model("local"), "");
    }

    #[test]
    fn registry_pins_the_local_capability_is_its_passive_state_and_never_asks_for_a_key() {
        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "auto", true);
        let state = |a: &Assistant| a.engine_capabilities().into_iter().find(|c| c.engine == "local").map(|c| (c.supported, c.ready, c.reason)).unwrap();
        assert_eq!(state(&a), (true, Some(false), Some(crate::assistant_local::NO_MODEL)), "not wired");
        a.set_api(api::Engine::Local, local(None));
        assert_eq!(state(&a), (true, Some(false), Some(crate::assistant_local::NO_MODEL)));
        a.set_api(api::Engine::Local, Arc::new(crate::assistant_local::LocalProvider::new(Some("http://example.com/v1"), Some("qwen3:4b"))));
        assert_eq!(state(&a), (true, Some(false), Some(crate::assistant_local::BAD_URL)));
        a.set_api(api::Engine::Local, local(Some("qwen3:4b")));
        assert_eq!(state(&a), (true, Some(true), None));
    }

    #[test]
    fn routine_turn_effort_lowers_unconfigured_routine_turns_and_preserves_non_thinking_defaults() {
        assert_eq!(routine_turn_effort("openai", "", false), Some("low"));
        assert_eq!(routine_turn_effort("openai", "default", false), Some("low"));
        assert_eq!(routine_turn_effort("openai", "gpt-6.3-astra", false), Some("low"));
        assert_eq!(routine_turn_effort("openai", "gpt-6.4-preview", false), Some("low"));
        assert_eq!(routine_turn_effort("openai", "gpt-6.2-sol", false), Some("low"));
        assert_eq!(routine_turn_effort("claude", "claude-sonnet-5-5", false), Some("low"));
        assert_eq!(routine_turn_effort("claude", "claude-opus-5-6", false), Some("low"));
        assert_eq!(routine_turn_effort("claude", "claude-sonnet-5-5", true), Some("low"));
        assert_eq!(routine_turn_effort("openai", "gpt-6.2-sol", true), Some("low"));
        assert_eq!(routine_turn_effort("opencode", "anthropic/claude-sonnet-5-5", false), Some("low"));
        assert_eq!(routine_turn_effort("opencode", "", false), None);
        // DeepSeek defaults to `none` (no thinking); routine effort must never upgrade it to `low`.
        assert_eq!(routine_turn_effort("deepseek", "deepseek-flash", false), None);
        assert_eq!(routine_turn_effort("deepseek", "deepseek-v4-pro", true), None);
        assert_eq!(scoped_observation_model("agy", "gemini-4-hydrogen-medium"), Some("gemini-4-hydrogen-low"));
        assert_eq!(scoped_observation_model("agy", "gemini-4-hydrogen-high"), Some("gemini-4-hydrogen-low"));
        assert_eq!(scoped_observation_model("agy", "gemini-4-hydrogen-low"), None);
        assert_eq!(scoped_observation_model("agy", "gemini-pro-orchestrator-neon"), None);
        assert_eq!(scoped_observation_model("openai", "default"), None);

        let agy = Fake::new("agy", vec![]);
        let a = rig(&agy, None, "agy", false);
        assert!(!a.engine_snapshot().is_deeper());
        assert!(a.engine_snapshot_deeper().is_deeper());
    }

    #[test]
    fn prewarm_spec_matches_turn_one_routine_model_and_effort_across_all_four_clis() {
        let (a, _, _) = level_rig("claude");
        let (codex, _) = Leveled::new("openai", "default");
        let (opencode, _) = Leveled::new("opencode", "");
        a.set_openai(codex as Arc<dyn Provider>);
        a.set_opencode(opencode as Arc<dyn Provider>);

        // Claude unconfigured defaults to `low`; explicit `/effort high` is honored.
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "claude", model: "claude-opus-5-5".into(), effort: Some("low".into()) }),
        );
        a.set_effort("claude", "high", 2).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "claude", model: "claude-opus-5-5".into(), effort: Some("high".into()) }),
        );

        // Codex unconfigured defaults to `low`; explicit `/effort high` is honored.
        a.set_engine("openai", false, 3).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "openai", model: "default".into(), effort: Some("low".into()) }),
        );
        a.set_effort("openai", "high", 4).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "openai", model: "default".into(), effort: Some("high".into()) }),
        );

        // AGY unconfigured (`gemini-4-hydrogen-high`) steps down to `-low`; explicit `/model` stays pinned.
        a.set_engine("agy", false, 5).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "agy", model: "gemini-4-hydrogen-low".into(), effort: None }),
        );
        a.set_model("agy", "gemini-4-hydrogen-medium", 6).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec { engine: "agy", model: "gemini-4-hydrogen-medium".into(), effort: None }),
        );

        // OpenCode without model skips prewarm; with configured `provider/model` requests `"low"`.
        a.set_engine("opencode", false, 7).unwrap();
        assert_eq!(a.prewarm_spec(), None);
        a.set_model("opencode", "anthropic/claude-sonnet-5-5", 8).unwrap();
        assert_eq!(
            a.prewarm_spec(),
            Some(PrewarmSpec {
                engine: "opencode",
                model: "anthropic/claude-sonnet-5-5".into(),
                effort: Some("low".into()),
            }),
        );

        // Direct APIs never prewarm a CLI worker.
        a.set_engine("deepseek", false, 9).unwrap();
        assert_eq!(a.prewarm_spec(), None);
    }
}
