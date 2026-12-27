//! Read-only presentation of the existing feed snapshot. Never reads retained sources.
use super::{Aether, Source};
use crate::agent_feed::{Coverage, schedule::StreamKey, worker::CoverageSnapshot};
use serde_json::{json, Value};
const NOTE: &str = "Muestra de flujos observados; status indica el peor caso, no el estado de todos. No garantiza todas las sesiones ni su frescura. Sin datos no equivale a cero fallos.";
impl Aether {
    pub fn set_feed_coverage(&self, snapshot: CoverageSnapshot) {
        if let Ok(mut slot) = self.feed_coverage.lock() { *slot = Some(snapshot); }
    }
    pub fn digest_coverage(&self) -> Value { self.digest_coverage_for(None, None, None) }
    pub(super) fn digest_coverage_for(&self, source: Option<Source>, session: Option<&str>, actor: Option<&str>) -> Value {
        let handle = self.feed_coverage.lock().ok().and_then(|slot| slot.clone());
        let snapshot = handle.as_ref().and_then(|handle| handle.lock().ok());
        summarize(snapshot.as_deref().map(Vec::as_slice).unwrap_or(&[]), source, session, actor)
    }
}
fn summarize(snapshot: &[(StreamKey, Coverage)], source: Option<Source>, session: Option<&str>, actor: Option<&str>) -> Value {
    let sources: Vec<_> = [(Source::Claude,"claude"),(Source::Codex,"codex"),(Source::Pi,"pi"),
        (Source::OpenCode,"opencode"),(Source::Agy,"agy")].into_iter()
        .filter(|(s,_)|source.is_none_or(|wanted|wanted==*s))
        .map(|(source,name)| {
            let mut count = 0usize;
            let mut stalled = 0usize;
            let mut worst = None;
            for (key, coverage) in snapshot {
                if key.source != source || session.is_some_and(|s|s!=key.session_id)
                    || actor.is_some_and(|a|Some(a)!=key.actor_id.as_deref()) { continue; }
                count += 1;
                let rank = match coverage {
                    Coverage::Complete=>0,Coverage::Partial=>1,Coverage::Limited=>2,
                    Coverage::Stalled=>{ stalled += 1; 3 },Coverage::Unavailable(_)=>4,
                };
                worst = Some(worst.map_or(rank, |old: usize|old.max(rank)));
            }
            let status = worst.map(|rank|["complete","partial","limited","stalled","unavailable"][rank]);
            json!({"source":name,"status":status,"observedStreams":count,"stalledStreams":stalled})
        }).collect();
    json!({"scope":"last_known_observed_streams","note":NOTE,"sources":sources})
}
