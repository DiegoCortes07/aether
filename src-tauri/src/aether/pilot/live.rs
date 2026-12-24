//! One short task with a real model on the real desktop, to see how fast and how sure each one is. It MOVES THE MOUSE, sends
//! pictures of the screen to the provider and spends a little of the user's key or plan, so it only runs when asked for:
//!
//!   cargo build --release --example bench   (in crates/aether-desktop: its worker has the hands of this run)
//!   AETHER_LIVE_MOTOR=haiku cargo test --lib live_task -- --ignored --nocapture
use super::*;
use crate::assistant::{api, Assistant, Limits as ChatLimits};
use aether_desktop::client::Worker;
use aether_desktop::control::Control;
use aether_desktop::driver::{self, Brain, Event, Limits, Reply, Trouble, Turn};
use aether_desktop::{Desk, Grid, Hud, Signal};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Prints what the model writes, as it is run.
struct Told { inner: Arc<dyn Brain>, start: Instant }
impl Brain for Told {
    fn name(&self) -> String { self.inner.name() }
    fn grid(&self) -> Grid { self.inner.grid() }
    fn image(&self) -> (u32, u32, u8) { self.inner.image() }
    fn reply(&self, system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble> {
        let reply = self.inner.reply(system, turns, cut, on_text);
        match &reply {
            Ok(r) => println!("{:6} ms  model: {}", self.start.elapsed().as_millis(), r.text.replace('\n', " | ")),
            Err(t) => println!("{:6} ms  model failed: {} {}", self.start.elapsed().as_millis(), t.code, t.message),
        }
        reply
    }
}

/// The engines wired as the app wires them, with the user's own keys and programs.
fn assistant() -> Assistant {
    let assistant = Assistant::new(Arc::new(crate::store::EventStore::new(10)), Arc::new(crate::assistant_agy::AgyProvider::detect()), None, ChatLimits::from_env());
    assistant.set_opencode(Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine()));
    for engine in [api::Engine::Anthropic, api::Engine::OpenAi] {
        if let Ok(provider) = engine.configure_system() { assistant.set_api(engine, provider); }
    }
    let service = Arc::new(crate::deepseek_balance::Service::system());
    let key: crate::assistant_deepseek::KeySource = Arc::new(move || service.stored_key());
    assistant.set_deepseek(Arc::new(crate::assistant_deepseek::DeepseekProvider::new(key, Arc::new(crate::assistant_deepseek::SpendLog::new()))));
    assistant
}

#[test]
#[ignore = "moves the mouse, sends the screen to a real model and spends a little"]
fn live_task() {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let motor = env("AETHER_LIVE_MOTOR").expect("AETHER_LIVE_MOTOR: an alias of /computer motor");
    let goal = env("AETHER_LIVE_GOAL").unwrap_or_else(|| "abre la calculadora y suma 12 + 30".into());
    let bench = env("AETHER_LIVE_WORKER").unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../crates/aether-desktop/target/release/examples/bench.exe").into());
    let brain = motor::named(&assistant(), &motor).unwrap_or_else(|why| panic!("{motor}: {why}"));
    let control = Arc::new(Control::default());
    let mut command = std::process::Command::new(bench);
    command.arg("--worker");
    let heard = control.clone();
    let hands = Worker::start(command, |child| super::super::child_process::contain(child).map(|job| Box::new(job) as _), move |signal| {
        if signal != Signal::Talk { heard.signal(signal); }
    }).expect("the hands");
    let start = Instant::now();
    let brain = Told { inner: brain, start };
    println!("{}: {goal}", brain.name());
    control.begin();
    hands.arm();
    let (first, steps) = (Mutex::new(Vec::new()), Mutex::new(0));
    let on_event = |event: Event| {
        let at = start.elapsed().as_millis();
        match event {
            Event::Timing { first_line_ms, reply_ms, input_tokens, output_tokens } => {
                println!("{at:6} ms  step: first line {first_line_ms:?} ms, whole {reply_ms} ms, {input_tokens} tokens in, {output_tokens} out");
                lock(&first).extend(first_line_ms);
                *lock(&steps) += 1;
            }
            Event::Thinking => {}
            event => println!("{at:6} ms  {event:?}"),
        }
    };
    // Little of everything: a model that gets lost stops here.
    let limits = Limits { until: start + Duration::from_secs(100), acts: 30, requests: 12, review: Duration::from_secs(5), answer: Duration::from_secs(5) };
    let end = driver::run(&goal, &brain, &hands, &control, &on_event, &limits);
    hands.hud(&Hud::Hidden);
    hands.end();
    let mut first = lock(&first).clone();
    first.sort_unstable();
    println!("RESULT {motor}: {end:?} in {} ms, {} steps, first line median {:?} ms", start.elapsed().as_millis(), lock(&steps), first.get(first.len() / 2));
}
