//! Optional host-level telemetry. Untrusted values cannot invalidate a
//! build or persist arbitrary strings, even when reading a saved report.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct RunnerSamples(BTreeMap<String, Sample>);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Sample {
    scope: &'static str,
    period_ms: u64,
    pub count: u64,
    pub memory: Option<Usage>,
    pub volume: Option<Usage>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Usage {
    pub total_mib: u64,
    pub start_free_mib: u64,
    pub low_free_mib: u64,
}

impl Usage {
    fn read(value: Value) -> Option<Self> {
        if !value.is_object() { return None; }
        let v: Self = serde_json::from_value(value).ok()?;
        ((1..=(1 << 30)).contains(&v.total_mib)
            && v.low_free_mib <= v.start_free_mib && v.start_free_mib <= v.total_mib)
            .then_some(v)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    scope: String,
    period_ms: u64,
    count: u64,
    memory: Value,
    volume: Value,
}

impl<'de> Deserialize<'de> for RunnerSamples {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut raw = Value::deserialize(d)?;
        let mut known = BTreeMap::new();
        for key in ["dependencies", "full_suite", "release_build"] {
            let Some(step) = raw.get_mut(key) else { continue };
            if !step.is_object() { continue; }
            let Ok(wire) = serde_json::from_value::<Wire>(step.take()) else { continue };
            if wire.scope != "runner-v1" || wire.period_ms != 2000 || !(2..=10_000).contains(&wire.count) {
                continue;
            }
            known.insert(key.into(), Sample {
                scope: "runner-v1",
                period_ms: 2000,
                count: wire.count,
                memory: Usage::read(wire.memory),
                volume: Usage::read(wire.volume),
            });
        }
        Ok(Self(known))
    }
}

impl RunnerSamples {
    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(crate) fn get(&self, step: &str) -> Option<&Sample> { self.0.get(step) }
}
