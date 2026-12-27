//! A direct API as the brain of the desktop loop (`aether_desktop::driver`): one short prompt, plain text lines and pictures,
//! with no tools. Whoever sees and answers in a stream can drive, so there is nothing here of any provider's own computer tool.
use super::*;
use crate::aether::turn_progress::{IdleClock, IDLE_TIMEOUT};
use aether_desktop::driver::{Brain, Reply as Said, Role, Trouble, Turn};
use aether_desktop::Grid;

/// A reply is a few lines: a model that writes more is explaining instead of acting.
const MAX_TOKENS: u32 = 1_000;
/// Reasoning models count what they think in the same limit.
const MAX_THINKING_TOKENS: u32 = 4_000;
/// Without a single word in this time the request is given up: the user is watching a pointer that does not move.
const FIRST_WORD: Duration = Duration::from_secs(25);
/// 1280×720 is what the providers recommend for clicking; more pixels cost time before the first word.
const IMAGE: (u32, u32, u8) = (1280, 800, 75);

/// The families that answer in pixels of the picture they got, DeepSeek even when it is told otherwise (seen live). The rest
/// were trained with a 0-1000 grid.
fn grid(wire: Wire) -> Grid { if matches!(wire, Wire::Compat(_)) { Grid::Thousand } else { Grid::Pixels } }

pub(crate) struct ApiBrain { runner: ApiNativeRunner }

impl ApiBrain {
    /// `runner` gives the key, the address and where its use is counted; the model and the effort are chosen for this work.
    pub(crate) fn new(mut runner: ApiNativeRunner, model: &str, effort: Option<&str>) -> Self {
        runner.model = model.to_owned();
        runner.effort = effort.map(str::to_owned);
        Self { runner }
    }

    fn messages(&self, turns: &[Turn]) -> Vec<Value> {
        turns.iter().map(|turn| {
            let role = match turn.role { Role::User => "user", Role::Model => "assistant" };
            let picture = turn.image.as_ref().map(|jpeg| crate::terminal::base64::encode(jpeg));
            let content = match (self.runner.wire, picture) {
                (Wire::Anthropic, None) => json!([{"type": "text", "text": turn.text}]),
                (Wire::Anthropic, Some(data)) => json!([
                    {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}},
                    {"type": "text", "text": turn.text},
                ]),
                (_, None) => json!(turn.text),
                (_, Some(data)) => json!([
                    {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}},
                    {"type": "text", "text": turn.text},
                ]),
            };
            json!({"role": role, "content": content})
        }).collect()
    }

    /// The ordinary request of this engine, made short and quick.
    fn request(&self, system: &str, turns: &[Turn]) -> Value {
        let runner = &self.runner;
        let mut body = runner.body(&runner.model, runner.effort.as_deref(), system, &[], &self.messages(turns));
        match runner.wire {
            Wire::Anthropic => {
                // Without a chosen effort the model does not think: each step is one look and one move.
                let thinks = runner.effort.is_some();
                body["max_tokens"] = json!(if thinks { MAX_THINKING_TOKENS } else { MAX_TOKENS });
                if !thinks { body["thinking"] = json!({"type": "disabled"}); }
            }
            Wire::OpenAi => body["max_output_tokens"] = json!(MAX_THINKING_TOKENS),
            Wire::Deepseek => body["max_tokens"] = json!(if runner.effort.as_deref().is_some_and(|e| e != "none") { MAX_THINKING_TOKENS } else { MAX_TOKENS }),
            Wire::Compat(_) => {}
        }
        // The rules say nothing of JSON, but a page on screen or the user may.
        if let Some(body) = body.as_object_mut() { body.remove("response_format"); }
        body
    }
}

impl Brain for ApiBrain {
    fn name(&self) -> String { format!("{} / {}", self.runner.wire.engine(), self.runner.model) }
    fn grid(&self) -> Grid { grid(self.runner.wire) }
    fn image(&self) -> (u32, u32, u8) { IMAGE }

    fn reply(&self, system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> std::result::Result<Said, Trouble> {
        let trouble = |error: AssistantError| Trouble { code: error.code.to_owned(), message: error.message };
        let runner = &self.runner;
        let key = runner.key();
        if key.is_none() && !runner.wire.keyless() { return Err(trouble(runner.wire.fail("no_key"))); }
        let body = self.request(system, turns);
        // The request ends when the driver cuts it or when the model says nothing for too long, whichever comes first.
        let (stop, spoke) = (AtomicBool::new(false), AtomicBool::new(false));
        let done = AtomicBool::new(false);
        let started = Instant::now();
        let silent = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| while !done.load(Ordering::SeqCst) {
                let late = !spoke.load(Ordering::SeqCst) && started.elapsed() >= FIRST_WORD;
                if late { silent.store(true, Ordering::SeqCst); }
                if late || cut.load(Ordering::SeqCst) { stop.store(true, Ordering::SeqCst); return; }
                std::thread::sleep(Duration::from_millis(8));
            });
            let result = runner.request_with_retry(key.as_deref(), &body, &stop, &IdleClock::from(IDLE_TIMEOUT), &|text| {
                spoke.store(true, Ordering::SeqCst);
                on_text(text);
            });
            done.store(true, Ordering::SeqCst);
            result
        });
        match result {
            Ok(reply) => {
                runner.record_spend(&runner.model, &reply.usage);
                runner.report_call(&runner.model, &reply.usage);
                Ok(Said { input_tokens: reply.usage.input.unwrap_or(0), output_tokens: reply.usage.output.unwrap_or(0), text: reply.text })
            }
            Err(_) if silent.load(Ordering::SeqCst) => Err(trouble(runner.wire.fail("timeout"))),
            Err(error) => Err(trouble(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brain(wire: Wire, model: &str, effort: Option<&str>) -> ApiBrain {
        ApiBrain::new(ApiNativeRunner::new(wire, Arc::new(|| Some("k".into())), "http://127.0.0.1:9", "the-chats", Some("max")), model, effort)
    }

    fn turns() -> Vec<Turn> {
        vec![
            Turn { role: Role::User, text: "goal: json".into(), image: Some(Arc::new(vec![0xff, 0xd8, 0xff])) },
            Turn { role: Role::Model, text: "click 1 2".into(), image: None },
            Turn { role: Role::User, text: "did: click 1 2".into(), image: None },
        ]
    }

    #[test]
    fn every_family_gets_the_picture_in_its_own_block_and_no_tools() {
        let body = brain(Wire::Anthropic, "claude-haiku-5-5", None).request("rules", &turns());
        assert_eq!(body["messages"][0]["content"][0]["source"], json!({"type": "base64", "media_type": "image/jpeg", "data": "/9j/"}));
        assert_eq!(body["messages"][1]["role"], "assistant");
        assert!(body.get("tools").is_none());
        let body = brain(Wire::OpenAi, "gpt-6.1-terra", None).request("rules", &turns());
        assert_eq!(body["instructions"], "rules");
        assert_eq!(body["input"][0]["content"][0], json!({"type":"input_image","image_url":"data:image/jpeg;base64,/9j/"}));
        assert_eq!(body["input"][1]["role"], "assistant");
        assert_eq!(body["input"].as_array().unwrap().len(), 3);
        assert_eq!(body["max_output_tokens"], MAX_THINKING_TOKENS);
        assert!(body.get("tools").is_none() && body.get("tool_choice").is_none() && body.get("max_completion_tokens").is_none());
        for (wire, model) in [(Wire::Deepseek, "deepseek-flash"), (Wire::Compat("gemini"), "gemini-helium")] {
            let body = brain(wire, model, None).request("rules", &turns());
            // The rules go first, as a message of their own.
            assert_eq!(body["messages"][1]["content"][0]["image_url"]["url"], "data:image/jpeg;base64,/9j/", "{wire:?}");
            assert_eq!(body["messages"].as_array().unwrap().len(), 4, "{wire:?}");
            assert!(body.get("tools").is_none() && body.get("response_format").is_none(), "{wire:?}");
        }
    }

    #[test]
    fn a_step_is_answered_without_thinking_unless_an_effort_was_chosen() {
        let body = brain(Wire::Anthropic, "claude-haiku-5-5", None).request("rules", &turns());
        assert_eq!((body["thinking"]["type"].as_str(), body["max_tokens"].as_u64()), (Some("disabled"), Some(MAX_TOKENS.into())));
        let body = brain(Wire::Anthropic, "claude-opus-5-6", Some("low")).request("rules", &turns());
        assert_eq!((body.get("thinking"), body["output_config"]["effort"].as_str()), (None, Some("low")));
        let body = brain(Wire::Deepseek, "deepseek-flash", None).request("rules", &turns());
        assert_eq!((body["thinking"]["type"].as_str(), body["max_tokens"].as_u64()), (Some("disabled"), Some(MAX_TOKENS.into())));
        let body = brain(Wire::Deepseek, "deepseek-flash", Some("low")).request("rules", &turns());
        assert_eq!((body["thinking"]["type"].as_str(), body["reasoning_effort"].as_str(), body["max_tokens"].as_u64()), (Some("enabled"), Some("low"), Some(MAX_THINKING_TOKENS.into())));
    }

    #[test]
    fn the_grid_is_the_one_each_family_was_trained_with() {
        assert_eq!([Wire::Anthropic, Wire::OpenAi, Wire::Deepseek].map(grid), [Grid::Pixels; 3]);
        assert_eq!(grid(Wire::Compat("gemini")), Grid::Thousand);
    }

    #[test]
    fn a_cut_ends_the_request_at_once_and_without_a_key_nothing_is_sent() {
        let trouble = brain(Wire::Deepseek, "deepseek-flash", None).reply("rules", &turns(), &AtomicBool::new(true), &|_| {}).err().unwrap();
        assert_eq!(trouble.code, "cancelled");
        let keyless = ApiBrain::new(ApiNativeRunner::new(Wire::Anthropic, Arc::new(|| None), "http://127.0.0.1:9", "", None), "claude-haiku-5-5", None);
        assert_eq!(keyless.reply("rules", &turns(), &AtomicBool::new(false), &|_| {}).err().unwrap().code, "no_key");
    }
}
