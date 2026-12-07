//! In-memory runtime choices; model replies and filesystem contents never enter this boundary.
use super::edit::paths::{classify_write_path, PathGuard};
use super::protocol::{BoundChoice, BriefChoicePayload, ChoiceActionId};
use super::{Aether, CodeTarget};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(300);

impl Aether {
    pub(crate) fn clear_brief_choice(&self) { self.choice_intent.lock().unwrap().clear(); }

    pub(super) fn take_selected_brief(&self, conversation: Option<&str>) -> Option<SelectedBrief> {
        self.choice_intent.lock().unwrap().take_selected(conversation)
    }

    pub(crate) fn bound_choice(&self) -> Option<BoundChoice> {
        let conversation = self.conversation_key();
        self.choice_intent.lock().unwrap().current(conversation.as_deref()).cloned()
    }

    pub(crate) fn choose_bound(&self, selected: &BoundChoice) -> Option<BriefChoicePayload> {
        let _turn = self.turn.try_lock().ok()?;
        if self.question_expires().is_some() || self.launch_selection().is_some() || self.launch_approval().is_some() {
            return None;
        }
        let conversation = self.conversation_key();
        self.choice_intent.lock().unwrap().choose(conversation.as_deref(), selected)
    }

    /// Handle explicit designation before the model can infer a different file. This produces only a local offer.
    pub(super) fn brief_choice_reply(&self, user: &str, session: Option<&str>, conversation: Option<&str>) -> Option<String> {
        if !requests_designation(user) { return None; }
        if self.question_expires().is_some() || self.launch_selection().is_some() || self.launch_approval().is_some() {
            return Some("Resuelve la confirmación o elección pendiente antes de indicar el brief.".into());
        }
        let reset = self.launch_reset.load(Ordering::SeqCst);
        let target = self.bind_code_target(user, session);
        let worktree = match &target.target { CodeTarget::Resolved { target, .. } => Some(target.as_path()), _ => None };
        let choice = {
            let mut state = self.choice_intent.lock().unwrap();
            if self.stop.load(Ordering::SeqCst) || self.launch_reset.load(Ordering::SeqCst) != reset {
                return Some("Cancelado. No hice nada.".into());
            }
            state.offer(user, worktree, conversation)
        };
        Some(match choice {
            Some(choice) => format!("Encontré el archivo «{}». ¿Quieres usar esa ruta exacta como brief de la misión?", choice.payload().path()),
            None => "No pude vincular un brief. Indica una sola ruta relativa exacta de un archivo Markdown o de texto en el proyecto activo.".into(),
        })
    }
}

/// A direct designation, not an instruction to automatically start a mission.
fn requests_designation(user: &str) -> bool {
    let lower = user.trim_start().to_lowercase();
    lower.starts_with("el brief es ") || lower.starts_with("este archivo es el brief")
        || lower.starts_with("ese archivo es el brief")
}

/// A fresh written mission request, not a follow-up inferred from chat or a model tool call.
pub(super) fn requests_mission(user: &str) -> bool {
    if user.contains('?') { return false; }
    let folded = super::dispatch::router::fold(user);
    let mut words = folded.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty());
    let mut verb = words.next();
    if verb == Some("por") && words.next() == Some("favor") { verb = words.next(); }
    if verb == Some("please") { verb = words.next(); }
    if !matches!(verb, Some("lanza" | "inicia" | "crea" | "abre" | "arranca" | "despacha" | "ejecuta" | "start" | "launch" | "create" | "dispatch" | "run")) { return false; }
    matches!(words.find(|word| !matches!(*word, "un" | "una" | "el" | "la" | "esta" | "esa" | "a" | "an" | "the" | "this" | "that")), Some("mision" | "mission"))
}

pub(super) struct SelectedBrief {
    pub(super) payload: BriefChoicePayload,
    selected: Instant,
}

impl SelectedBrief {
    pub(super) fn expired(&self) -> bool { self.selected.elapsed() >= LIFETIME }
}

#[derive(Default)]
pub(super) struct State {
    offered: Option<(String, Instant, BoundChoice)>,
    selected: Option<(String, SelectedBrief)>,
}

impl State {
    pub(super) fn clear(&mut self) { *self = Self::default(); }

    /// A turn withdraws the offer and consumes the selected binding even if it does not dispatch.
    pub(super) fn take_selected(&mut self, conversation: Option<&str>) -> Option<SelectedBrief> {
        self.offered = None;
        let (owner, brief) = self.selected.take()?;
        (conversation == Some(owner.as_str())).then_some(brief)
    }

    /// Call only for the original, untruncated user message, with a previously verified project.
    pub(super) fn offer(&mut self, user: &str, project: Option<&Path>, conversation: Option<&str>) -> Option<BoundChoice> {
        self.clear();
        let path = one_named_path(user)?;
        let project = project?;
        let conversation = conversation.filter(|id| !id.is_empty())?;
        if !existing_brief(project, path) { return None; }
        let choice = BoundChoice::mission_brief(BriefChoicePayload::new(project.to_owned(), path.to_owned()));
        self.offered = Some((conversation.to_owned(), Instant::now(), choice.clone()));
        Some(choice)
    }

    pub(super) fn current(&self, conversation: Option<&str>) -> Option<&BoundChoice> {
        let (owner, proposed, choice) = self.offered.as_ref()?;
        (conversation == Some(owner.as_str()) && proposed.elapsed() < LIFETIME).then_some(choice)
    }

    /// The caller serializes this with turns and checks all other pending confirmations first.
    /// This designates a brief; it never launches, authorizes, forwards bytes, or creates a tool call.
    pub(super) fn choose(&mut self, conversation: Option<&str>, selected: &BoundChoice) -> Option<BriefChoicePayload> {
        if self.current(conversation)? != selected { return None; }
        let (owner, _, choice) = self.offered.take()?;
        match choice.action_id() {
            ChoiceActionId::UseMissionBrief => {
                let brief = choice.payload();
                if !existing_brief(brief.project(), brief.path()) { return None; }
                self.selected = Some((owner, SelectedBrief { payload: brief.clone(), selected: Instant::now() }));
                Some(brief.clone())
            }
        }
    }
}

fn one_named_path(user: &str) -> Option<&str> {
    // A quoted path is atomic (including spaces). Count any other path-looking token as ambiguity,
    // even when that token is not an allowed brief extension or does not exist.
    let mut match_path = None;
    fn add<'a>(found: &mut Option<&'a str>, token: &'a str) -> Option<()> {
        let looks_like_path = token.contains(['/', '\\']) || token.trim_start_matches('.').contains('.');
        if looks_like_path && found.replace(token).is_some_and(|prior| prior != token) { return None; }
        Some(())
    }
    let mut rest = user;
    while let Some(at) = rest.find(['`', '"', '«', '»']) {
        for word in rest[..at].split_whitespace() { add(&mut match_path, unpunctuate(word))?; }
        let start = rest[at..].chars().next()?;
        let stop = match start { '«' => '»', '»' => return None, other => other };
        let (quoted, next) = rest[at + start.len_utf8()..].split_once(stop)?;
        add(&mut match_path, quoted)?;
        rest = next;
    }
    for word in rest.split_whitespace() { add(&mut match_path, unpunctuate(word))?; }
    match_path
}

fn unpunctuate(word: &str) -> &str {
    word.trim_matches([',', ';', '(', ')', '[', ']', '{', '}', '!', '?', '¿', '¡']).trim_end_matches(['.', ':'])
}

fn existing_brief(project: &Path, named: &str) -> bool {
    let normalized = named.replace('\\', "/");
    let relative = Path::new(&normalized);
    if !project.is_absolute() || named.len() > 240
        || !named.chars().all(|c| c.is_alphanumeric() || " /\\._-".contains(c))
        || normalized.split('/').any(|part| part.trim() != part || part.is_empty() || part.starts_with('.'))
        || !relative.extension().and_then(|e| e.to_str()).is_some_and(|ext| ["md", "txt"].iter().any(|suffix| suffix.eq_ignore_ascii_case(ext)))
        || classify_write_path(project, relative) != PathGuard::Ok
        || crate::assistant::redact(named) != named
        || !super::workspace::real_path(project).is_ok_and(|real| real.as_path() == project)
    { return false; }
    // Metadata only; never read the brief or use a basename search. Reject links/junctions rather
    // than substituting their destinations. The later mission preflight still validates the bytes.
    let mut path = project.to_owned();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part.as_os_str());
        let Ok(meta) = std::fs::symlink_metadata(&path) else { return false; };
        if meta.is_symlink() { return false; }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { return false; }
        }
        if parts.peek().is_some() && !meta.is_dir() { return false; }
        if parts.peek().is_none() { return meta.is_file(); }
    }
    false
}
