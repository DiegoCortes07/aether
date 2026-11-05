//! Which engine answers AETHER's turns, and the single hop to the other one when it fails.
//!
//! The engine is the user's choice (`auto`, `deepseek` or `agy`, with the fallback on or off). `auto` means DeepSeek
//! when its key is saved and AGY otherwise. A failing engine hands the same prompt to the other one at most once
//! per call, never on a cancel, and the caller keeps the engine that worked for the rest of the turn so a flaky
//! engine is not asked again after every step. Nothing changes silently: every call says which engine answered and
//! why it was not the first choice.

use super::*;

/// DeepSeek's prompt budget (the model takes far more; AGY's own 64 KiB stays as it is).
pub(crate) const DEEPSEEK_INPUT_BYTES: usize = 256 * 1024;

/// Who answered one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineUse {
    /// "deepseek" or "agy".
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

impl Assistant {
    /// The current choice and what it resolves to.
    pub fn engine_info(&self) -> EngineInfo {
        let s = self.engine_settings();
        EngineInfo { engine: s.engine, fallback: s.fallback, effective: self.engine_order(None).first().copied().unwrap_or("agy"), deepseek_ready: self.deepseek_ready() }
    }

    /// Saves a new choice (audited) and returns what it resolves to. An unknown engine changes nothing.
    pub fn set_engine(&self, engine: &str, fallback: bool, now: u64) -> Result<EngineInfo, String> {
        let memory = self.memory.lock().unwrap().clone().ok_or_else(|| "La memoria local no está disponible".to_owned())?;
        memory.set_engine_settings(&crate::persistence::EngineSettings { engine: engine.to_owned(), fallback }, now)?;
        Ok(self.engine_info())
    }

    /// Wires the DeepSeek provider in. Without it only AGY exists.
    pub fn set_deepseek(&self, provider: Arc<dyn Provider>) { *self.deepseek.lock().unwrap() = Some(provider); }

    /// The saved engine choice (the default until the user picks one).
    pub fn engine_settings(&self) -> crate::persistence::EngineSettings {
        self.memory.lock().unwrap().as_ref().map(|m| m.engine_settings()).unwrap_or_default()
    }

    /// True when the DeepSeek provider exists and has a key to use.
    pub fn deepseek_ready(&self) -> bool {
        self.deepseek.lock().unwrap().as_ref().is_some_and(|p| p.readiness().is_ok())
    }

    fn provider_for(&self, engine: &str) -> Option<Arc<dyn Provider>> {
        if engine == "deepseek" { self.deepseek.lock().unwrap().clone() } else { Some(self.primary.clone()) }
    }

    fn limits_for(&self, engine: &str) -> Limits {
        let mut limits = self.limits.clone();
        if engine == "deepseek" { limits.input_bytes = limits.input_bytes.max(DEEPSEEK_INPUT_BYTES); }
        limits
    }

    /// The engines to try for the next call, in order: the first choice (or the one the turn already settled on)
    /// and, when the fallback is on and the other one is usable, that one. Never more than two.
    pub fn engine_order(&self, sticky: Option<&'static str>) -> Vec<&'static str> {
        let settings = self.engine_settings();
        let deepseek = self.deepseek_ready();
        let first: &'static str = match sticky {
            Some(engine) => engine,
            None => match settings.engine.as_str() {
                "deepseek" => "deepseek",
                "agy" => "agy",
                _ if deepseek => "deepseek",
                _ => "agy",
            },
        };
        let other: &'static str = if first == "deepseek" { "agy" } else { "deepseek" };
        // AGY is always there to be tried; DeepSeek only counts as a fallback once it has a key.
        let usable = other == "agy" || deepseek;
        let mut order = vec![first];
        if settings.fallback && usable { order.push(other); }
        order
    }

    /// How much prompt the first engine of the order takes.
    pub fn engine_input_limit(&self, sticky: Option<&'static str>) -> usize {
        let first = self.engine_order(sticky).first().copied().unwrap_or("agy");
        self.limits_for(first).input_bytes
    }

    /// One model call with the chosen engine and, if it fails, the single hop to the other.
    pub fn complete_engine(&self, prompt: &str, stop: &AtomicBool, sticky: Option<&'static str>) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        let order = self.engine_order(sticky);
        let mut failed: Option<(&'static str, AssistantError)> = None;
        let mut last: Option<(Result<ProviderReply, AssistantError>, EngineUse)> = None;
        for (i, engine) in order.iter().copied().enumerate() {
            let limits = self.limits_for(engine);
            if i > 0 && prompt.len() > limits.input_bytes { break; } // the other engine would only say "too big"
            let result = match self.provider_for(engine) {
                Some(provider) => provider.run(prompt, stop, &limits),
                None => Err(AssistantError::new("no_key", "No hay una clave de DeepSeek guardada")),
            };
            let used = EngineUse {
                engine,
                fell_back_from: failed.as_ref().map(|(name, _)| *name),
                reason: failed.as_ref().map(|(_, e)| e.message.clone()),
            };
            match result {
                Ok(reply) => return (Ok(reply), used),
                Err(e) if matches!(e.code, "cancelled" | "oversize") => return (Err(e), used),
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
    struct Fake { name: &'static str, ready: bool, script: Mutex<VecDeque<Result<&'static str, (&'static str, &'static str)>>>, runs: AtomicUsize, limits: Mutex<Vec<usize>> }
    impl Fake {
        fn new(name: &'static str, script: Vec<Result<&'static str, (&'static str, &'static str)>>) -> Arc<Self> {
            Arc::new(Self { name, ready: true, script: Mutex::new(script.into()), runs: AtomicUsize::new(0), limits: Mutex::new(vec![]) })
        }
        fn not_ready(name: &'static str) -> Arc<Self> { Arc::new(Self { name, ready: false, script: Mutex::new(VecDeque::new()), runs: AtomicUsize::new(0), limits: Mutex::new(vec![]) }) }
        fn runs(&self) -> usize { self.runs.load(Ordering::SeqCst) }
    }
    impl Provider for Fake {
        fn name(&self) -> &'static str { self.name }
        fn model(&self) -> String { "fake".into() }
        fn readiness(&self) -> Result<(), String> { if self.ready { Ok(()) } else { Err("sin clave".into()) } }
        fn run(&self, _: &str, _: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.limits.lock().unwrap().push(limits.input_bytes);
            if !self.ready { return Err(AssistantError::new("no_key", "No hay una clave de DeepSeek guardada")); }
            match self.script.lock().unwrap().pop_front().unwrap_or(Ok("{\"say\":\"ok\"}")) {
                Ok(text) => Ok(ProviderReply { response: text.into(), model: self.name.into() }),
                Err((code, message)) => Err(AssistantError::new(code, message)),
            }
        }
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
        let big = "x".repeat(Limits::default().input_bytes + 1);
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
        assert_eq!(a.engine_input_limit(Some("agy")), Limits::default().input_bytes);
        go(&a, None);
        assert_eq!(*ds.limits.lock().unwrap(), vec![DEEPSEEK_INPUT_BYTES], "the provider receives the engine's own limit");
        let a = rig(&agy, Some(&ds), "agy", true);
        assert_eq!(a.engine_input_limit(None), Limits::default().input_bytes);
        go(&a, None);
        assert_eq!(*agy.limits.lock().unwrap(), vec![Limits::default().input_bytes]);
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
        assert!(a.set_engine("gpt", true, 1).is_err());
        assert_eq!(a.engine_info().engine, "deepseek");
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
}
