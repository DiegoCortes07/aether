//! Backend milestones only; neither tokenization nor frontend paint is observable here.
use serde::Serialize;
use std::{sync::{Arc, Mutex}, thread::ThreadId, time::Instant};
use super::{Aether, AetherEvent, AssistantError, MAX_STEPS};
use super::native_turn::NativeAnswer;
use crate::assistant::{ProviderReply, engine::{EngineSnapshot, EngineUse}, native_api::CallHook, usage::Usage};

fn elapsed(start: Instant) -> u64 { start.elapsed().as_millis() as u64 }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnLatency {
    pub in_progress: bool,
    pub elapsed_ms: u64,
    pub first_chunk_ms: Option<u64>,
    pub first_visible_event_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeTiming>,
    pub call_chains: Vec<CallChain>,
}

/// Backend measurements for a scoped native invocation, never provider content.
/// Setup, first text and total are offsets from entry. Resume is an interval
/// from sending the prompt to the matching thread acknowledgement, not UI time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeTiming {
    pub resumed: bool,
    pub setup_us: Option<u64>,
    pub resume_us: Option<u64>,
    pub first_text_us: Option<u64>,
    pub total_us: u64,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallChain {
    pub step: usize,
    pub retry: bool,
    pub prompt_bytes: usize,
    pub elapsed_ms: u64,
    pub first_chunk_ms: Option<u64>,
    pub engine: &'static str,
    pub fell_back_from: Option<&'static str>,
    pub provider_error: Option<&'static str>,
}

struct Active {
    started: Instant,
    owner: ThreadId,
    timing: TurnLatency,
    meter: Arc<Mutex<Meter>>,
}

/// One model call of the turn: counts and names, never content.
#[derive(Clone, Debug)]
pub(super) struct ModelCall {
    pub engine: &'static str,
    pub model: String,
    pub usage: Usage,
    pub answered: bool,
    /// False when `usage` adds up the calls a CLI made inside its own run.
    pub single: bool,
}

/// What the turn's answer will be measured by (`benchmark::benchmark_turn`).
#[derive(Clone, Debug, Default)]
pub(super) struct Meter {
    pub calls: Vec<ModelCall>,
    /// From the question to the first text of a model, or to its whole reply when it did not stream.
    pub first_ms: Option<u64>,
    /// The last model call failed. One stopped on purpose (the user, or a question of AETHER's own) did not.
    pub failed: bool,
    /// The engine asked, its effort and the project of the selected console.
    pub asked: Option<(&'static str, Option<String>, Option<String>)>,
}

#[derive(Default)]
pub(super) struct State(Mutex<Option<Active>>);
pub(super) struct TurnGuard<'a>(&'a State);

impl State {
    pub(super) fn start(&self) -> TurnGuard<'_> {
        *self.0.lock().unwrap() = Some(Active {
            started: Instant::now(),
            owner: std::thread::current().id(),
            timing: TurnLatency { in_progress: true, elapsed_ms: 0, first_chunk_ms: None,
                first_visible_event_ms: None, native: None, call_chains: Vec::new() },
            meter: Arc::default(),
        });
        TurnGuard(self)
    }

    pub(super) fn snapshot(&self) -> Option<TurnLatency> {
        let slot = self.0.lock().unwrap();
        let active = slot.as_ref()?;
        let mut timing = active.timing.clone();
        if timing.in_progress { timing.elapsed_ms = elapsed(active.started); }
        Some(timing)
    }

    pub(super) fn native(&self, timing: NativeTiming) {
        if let Some(active) = self.0.lock().unwrap().as_mut() {
            if active.timing.in_progress && active.owner == std::thread::current().id() {
                active.timing.native = Some(timing);
            }
        }
    }

    pub(super) fn observe(&self, chunk: bool) {
        let mut slot = self.0.lock().unwrap();
        let Some(active) = slot.as_mut() else { return };
        // A background notification belongs to another operation, not to this chat turn.
        if !active.timing.in_progress || active.owner != std::thread::current().id() { return; }
        let ms = elapsed(active.started);
        let first = if chunk { &mut active.timing.first_chunk_ms } else { &mut active.timing.first_visible_event_ms };
        first.get_or_insert(ms);
    }

    /// The meter of this thread's turn and how long the turn has been running.
    fn meter(&self) -> Option<(Arc<Mutex<Meter>>, u64)> {
        let slot = self.0.lock().unwrap();
        let active = slot.as_ref().filter(|a| a.timing.in_progress && a.owner == std::thread::current().id())?;
        Some((active.meter.clone(), elapsed(active.started)))
    }

    pub(super) fn asked(&self, engine: &'static str, effort: Option<String>, project: Option<String>) {
        if let Some((meter, _)) = self.meter() { meter.lock().unwrap().asked = Some((engine, effort, project)); }
    }

    /// The first words of a native run, from whichever thread its engine reads them on.
    pub(super) fn first_text(&self) {
        if let Some(active) = self.0.lock().unwrap().as_ref().filter(|a| a.timing.in_progress) {
            active.meter.lock().unwrap().first_ms.get_or_insert(elapsed(active.started));
        }
    }

    pub(super) fn model_call(&self, call: ModelCall, failed: bool) {
        let Some((meter, now)) = self.meter() else { return };
        let mut meter = meter.lock().unwrap();
        if call.answered { meter.first_ms.get_or_insert(now); }
        meter.calls.push(call);
        meter.failed = failed;
    }

    /// Told of each request an API engine answers inside this turn's native run.
    pub(super) fn request_hook(&self, engine: &'static str) -> CallHook {
        let meter = self.meter().map(|(meter, _)| meter);
        Arc::new(move |model, usage| if let Some(meter) = &meter {
            meter.lock().unwrap().calls.push(ModelCall { engine, model: model.to_owned(), usage: *usage, answered: true, single: true });
        })
    }

    pub(super) fn calls(&self) -> usize { self.meter().map_or(0, |(meter, _)| meter.lock().unwrap().calls.len()) }

    /// The end of a native run that began with `before` calls: one call, unless its requests were already told one by one.
    pub(super) fn native_run(&self, engine: &'static str, model: &str, before: usize, result: &Result<NativeAnswer, AssistantError>, timed_out: bool) {
        let failed = timed_out || matches!(result, Err(e) if e.code != "cancelled");
        if self.calls() == before {
            let answer = result.as_ref().ok();
            let model = answer.map(|a| a.model.as_str()).filter(|m| !m.is_empty()).unwrap_or(model).to_owned();
            self.model_call(ModelCall { engine, model, usage: answer.and_then(|a| a.usage).unwrap_or_default(), answered: answer.is_some(), single: false }, failed);
        } else if let Some((meter, now)) = self.meter() {
            let mut meter = meter.lock().unwrap();
            meter.first_ms.get_or_insert(now);
            meter.failed = failed;
        }
    }

    /// What this turn measured and how long it has taken, for its own thread.
    pub(super) fn measured(&self) -> Option<(Meter, u64)> { self.meter().map(|(meter, now)| (meter.lock().unwrap().clone(), now)) }

    fn record(&self, chain: CallChain) {
        if let Some(active) = self.0.lock().unwrap().as_mut() {
            if active.timing.in_progress && active.timing.call_chains.len() < MAX_STEPS * 2 {
                active.timing.call_chains.push(chain);
            }
        }
    }
}

impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        if let Some(active) = self.0.0.lock().unwrap().as_mut() {
            active.timing.elapsed_ms = elapsed(active.started);
            active.timing.in_progress = false;
        }
    }
}

impl Aether {
    /// Measure an engine chain (including its optional fallback), without changing its callbacks.
    pub(super) fn measured_call(&self, engine: &EngineSnapshot, prompt: &str,
        sticky: Option<&'static str>, (step, steps): (usize, usize), reminder: Option<&str>, draft: &mut super::turn_progress::Draft,
    ) -> (Result<ProviderReply, AssistantError>, EngineUse) {
        let mut extractor = super::protocol::SayStreamExtractor::new();
        let mut visible = super::turn_progress::Draft::default();
        let started = Instant::now();
        let mut first_chunk_ms = None;
        let mut told = None;
        let mut prompt_bytes = prompt.len();
        let retry = reminder.is_some();
        let reminder = reminder.unwrap_or_default();
        let (mut result, used) = engine.complete_streaming(|id, limits| {
            let model = engine.provider_for(id).map(|p| p.model()).unwrap_or_default();
            let header = super::context::turn_header(id, &model, limits.input_bytes, limits.timeout, steps, step);
            prompt_bytes = prompt.len() + header.len() + reminder.len();
            std::borrow::Cow::Owned(format!("{prompt}{header}{reminder}"))
        }, &self.stop, sticky, &mut |chunk| {
            if !chunk.is_empty() && first_chunk_ms.is_none() {
                first_chunk_ms = Some(elapsed(started));
                self.latency.observe(true);
                self.latency.first_text();
            }
            if !chunk.is_empty() { self.tell_sign(Instant::now(), &mut told); }
            // API-selected turns show only validated speech, including when a legacy fallback streams.
            if !engine.is_direct_api() {
                extractor.push(chunk, &mut |text| {
                    visible.push(text);
                    self.emit(AetherEvent::SayDelta { text: text.to_owned() });
                });
            }
        });
        if let Err(error) = &mut result {
            if matches!(error.code, "timeout" | "cancelled" | "network") && !visible.is_empty() {
                draft.append_interrupted(visible);
            }
            if first_chunk_ms.is_some() && error.code == "context_overflow" { error.detail = Some("interrupted_stream".into()); }
        }
        self.latency.record(CallChain {
            step, retry, prompt_bytes, elapsed_ms: elapsed(started), first_chunk_ms,
            engine: used.engine, fell_back_from: used.fell_back_from,
            provider_error: result.as_ref().err().map(|error| error.code),
        });
        self.latency.model_call(match &result {
            Ok(reply) => ModelCall { engine: used.engine, model: reply.model.clone(), usage: reply.usage.unwrap_or_default(), answered: true, single: true },
            Err(_) => ModelCall { engine: used.engine, model: engine.provider_for(used.engine).map(|p| p.model()).unwrap_or_default(),
                usage: Usage::default(), answered: false, single: true },
        }, matches!(&result, Err(e) if e.code != "cancelled"));
        (result, used)
    }
}
