//! The guest list of the user's own words (odd/tasks/aether-mcp-native.md, S12). `assistant::redact` masks any long
//! hash-like token, so a session id the user typed reached the model as `[redacted]`. The user's question and the user
//! turns of the history let through a token that is EXACTLY the id of a session a local store knows (or `source:id`).
//! Never by prefix or suffix, never by shape alone, never a hidden agent, never a known credential format (that check
//! stays in `assistant`). Ids compare ASCII case-insensitively (hex UUIDs are written either way).
use super::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The sources a `source:id` token may name (the labels World and the tools print).
const SOURCES: [&str; 6] = ["pi", "claude", "codex", "agy", "opencode", "gentle-shell"];
/// Pages of 50 a native listing is read for, per source. Its store is feed-scoped, so the pages share ONE walk of the tree.
const NATIVE_PAGES: usize = 40;
/// The whole lookup's wall-clock cap: a source that has not answered by then adds nothing (its ids stay masked).
const BUILD_CAP: Duration = Duration::from_secs(2);

/// The ids a turn may let through, looked up once and only if some token of the text could be one.
pub(super) struct Guests<'a> {
    load: Option<Box<dyn Fn() -> HashSet<String> + 'a>>,
    ids: std::cell::OnceCell<HashSet<String>>,
}

impl<'a> Guests<'a> {
    /// No guests: every token redacts as it always did.
    pub(super) fn none() -> Self { Self { load: None, ids: Default::default() } }

    /// Guests the first candidate asks for (`load` runs at most once, whatever the number of prompts of the turn).
    pub(super) fn lazy(load: impl Fn() -> HashSet<String> + 'a) -> Self { Self { load: Some(Box::new(load)), ids: Default::default() } }

    /// Whether `token` (as typed) is the exact id of a known session, or `source:id` of one. Only a token with the shape of a
    /// session id (a UUID, or 32+ hex digits) ever reaches the lookup.
    pub(super) fn keeps(&self, token: &str) -> bool {
        let Some(load) = &self.load else { return false };
        let bare = match token.split_once(':') {
            Some((source, id)) if SOURCES.contains(&source) => id,
            Some(_) => return false,
            None => token,
        };
        if !candidate(bare) { return false; }
        self.ids.get_or_init(|| load()).contains(&bare.to_ascii_lowercase())
    }
}

/// A UUID or a run of 32+ hex digits (dashes allowed): what `looks_secret` masks that a session id can look like.
fn candidate(token: &str) -> bool {
    token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && token.chars().any(|c| c.is_ascii_hexdigit())
}

impl Aether {
    /// The guest list of one turn.
    pub(super) fn guests(&self) -> Guests<'_> { Guests::lazy(|| self.known_session_ids()) }

    /// Lowercase ids of the sessions the stores list and the live events name, hidden agents left out. A store that fails to
    /// answer adds nothing (the token then redacts as before).
    pub(super) fn known_session_ids(&self) -> HashSet<String> {
        let mut jobs: Vec<Job> = Vec::new();
        let pi = self.transcript_store();
        jobs.push(Box::new(move || pi.list().map(|s| s.into_iter().map(|s| s.id).collect()).unwrap_or_default()));
        for source in ["claude", "codex", "agy"] {
            let native = self.native_source_store().feed_scoped();
            jobs.push(Box::new(move || listed(|cursor| native.list(source, cursor, 50), NATIVE_PAGES)));
        }
        let opencode = self.opencode_source_store();
        jobs.push(Box::new(move || listed(|cursor| opencode.list(cursor, 50), 1)));
        let mut ids = gather(jobs, BUILD_CAP, &self.stop);
        let live = self.assistant.events_arc();
        let own = crate::assistant::inference_sessions(&live);
        ids.extend(live.iter().filter(|e| !own.contains(e.session_id.as_str())).map(|e| e.session_id.clone()));
        let hidden: HashSet<String> = self.hidden_session_ids().into_iter().map(|h| h.to_ascii_lowercase()).collect();
        ids.into_iter().map(|id| id.rsplit(':').next().unwrap_or(&id).to_ascii_lowercase()).filter(|id| !hidden.contains(id)).collect()
    }
}

/// One source's listing, run on its own thread.
type Job = Box<dyn FnOnce() -> Vec<String> + Send + 'static>;

/// The ids of every job that finishes within `cap` and before `stop`, the jobs running concurrently. A job still running at
/// the deadline is left behind and adds nothing, so its ids stay masked. No lock is held while waiting.
fn gather(jobs: Vec<Job>, cap: Duration, stop: &AtomicBool) -> Vec<String> {
    let (sender, receiver) = mpsc::channel();
    let pending = jobs.len();
    for job in jobs {
        let sender = sender.clone();
        std::thread::spawn(move || { let _ = sender.send(job()); });
    }
    drop(sender);
    let deadline = Instant::now() + cap;
    let (mut ids, mut done) = (Vec::new(), 0);
    while done < pending && !stop.load(Ordering::SeqCst) {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else { break };
        match receiver.recv_timeout(left.min(Duration::from_millis(20))) {
            Ok(found) => { ids.extend(found); done += 1; }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    ids
}

/// The ids of a paged listing, up to `pages` pages.
fn listed(mut page: impl FnMut(Option<serde_json::Value>) -> Result<serde_json::Value, String>, pages: usize) -> Vec<String> {
    let (mut ids, mut cursor) = (Vec::new(), None);
    for _ in 0..pages {
        let Ok(result) = page(cursor.take()) else { break };
        ids.extend(result["sessions"].as_array().into_iter().flatten().filter_map(|row| row["id"].as_str().map(str::to_owned)));
        match result.get("next").filter(|n| !n.is_null()) { Some(next) => cursor = Some(next.clone()), None => break }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const ID: &str = "01a1b910-a52f-775d-a703-9001e112f69f";

    #[test]
    fn text_with_no_candidate_token_never_loads_the_list() {
        let loads = Cell::new(0);
        let guests = Guests::lazy(|| { loads.set(loads.get() + 1); HashSet::from([ID.to_owned()]) });
        for token in ["hola", "a3f5", "sk-abcdefghijklmnopqrstuvwxyz0123456789", "pi:hola", "zz:01a1b910-a52f-775d-a703-9001e112f69f", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"] {
            assert!(!guests.keeps(token), "{token}");
        }
        assert_eq!(loads.get(), 0);
    }

    #[test]
    fn the_list_loads_once_for_every_candidate_of_the_turn() {
        let loads = Cell::new(0);
        let guests = Guests::lazy(|| { loads.set(loads.get() + 1); HashSet::from([ID.to_owned()]) });
        assert!(guests.keeps(ID) && guests.keeps(&format!("pi:{ID}")) && guests.keeps(&ID.to_ascii_uppercase()));
        assert!(!guests.keeps("99f0c2d4-5b6e-4c1a-8d3f-2a7e9b1c0d55") && !guests.keeps(&format!("{ID}0")));
        assert_eq!(loads.get(), 1);
    }

    #[test]
    fn a_cut_of_the_id_loads_the_list_but_is_not_kept() {
        let guests = Guests::lazy(|| HashSet::from([ID.to_owned()]));
        assert!(!guests.keeps("01a1b910-a52f-775d-a703-9001e112f69") && !guests.keeps(&format!("a{ID}")));
    }

    #[test]
    fn no_guests_keeps_nothing() {
        assert!(!Guests::none().keeps(ID));
    }
}

#[cfg(test)]
mod cost_tests {
    use super::*;

    #[test]
    fn a_hanging_store_returns_within_the_cap_and_the_others_still_count() {
        let (release, hold) = mpsc::channel::<()>();
        let jobs: Vec<Job> = vec![
            Box::new(|| vec!["fast".into()]),
            Box::new(move || { let _ = hold.recv(); vec!["slow".into()] }),
        ];
        let started = Instant::now();
        let ids = gather(jobs, Duration::from_millis(300), &AtomicBool::new(false));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        assert_eq!(ids, ["fast"], "the source that never answered adds nothing");
        drop(release);
    }

    #[test]
    fn a_stop_ends_the_wait_at_once() {
        let (release, hold) = mpsc::channel::<()>();
        let jobs: Vec<Job> = vec![Box::new(move || { let _ = hold.recv(); vec!["slow".into()] })];
        let started = Instant::now();
        assert!(gather(jobs, Duration::from_secs(30), &AtomicBool::new(true)).is_empty());
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(release);
    }
}
