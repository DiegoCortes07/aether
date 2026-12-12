//! The `/model` picker (T8d, T9; S10, S17): two modal steps drawn by one `Picker`. Step 1 lists the engines the assistant knows
//! (`assistant::engine::capabilities`, the one fixed table) and moves a cursor over them; Enter on one that has
//! models closes it and opens step 2, which lists EVERY model of that engine (`assistant::models`, a static table: opening the picker
//! spawns no CLI). The picker never saves anything itself: the loop applies the choice through `Panel` and closes it.
//! A third mode (T6, S6) is the effort modal of a bare `/effort`: the same step machinery, frame and window over the levels of one model
//! (`Picker::for_efforts`), with its own title and keys; Esc closes it (there is no step 1 to go back to).
//! A fourth mode is the launch choice of a pending `start_agent` or `dispatch_mission` (`Picker::for_launch`): the model
//! of the program in one step, every model of its catalogue listed or, for Gentle Shell, its profile, model and effort in
//! three (`Flow`), with what is recommended and what the request asked for marked. It chooses nothing by itself either:
//! Enter on its last step hands the loop a `Launch`.
//!
//! The families of a catalogue (Claude's fable, opus, haiku and sonnet, Codex's astra, sol, terra and luna, Antigravity's
//! models without their level) and the providers of the saved profiles are a filter of those lists, never a step
//! (`Filter`): one line of buttons above the rows, «todas» first and on when the choice opens, so nothing has to be
//! chosen before Enter. Tab and Shift+Tab turn the next and the previous button on (`Picker::cycle_group`), a click turns
//! one on and a click on the one that is on turns it off (`Picker::toggle_group`); a button only narrows the list to its
//! rows. The families come from the catalogue (`assistant::models::family`) and the providers from the models each
//! profile gives its roles (`GentleLaunchChoice::providers`): nothing is listed by hand or read from a profile's name. A
//! catalogue that names no family, and a Gentle Shell without saved profiles, have no buttons.
//!
//! The terminal has no providers and no Memory, so two facts are deliberately unknown here: DeepSeek's readiness
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «(actual)»).
//! With a chat the rows come from the passive probe (`assistant::availability`): opening the modal only stats files.
//!
//! Every list of models, profiles or efforts can be searched (`Picker::set_filter`, typed after `/`): only the rows whose
//! name matches, without minding case or accents, are drawn, moved over, clicked and chosen. The search and the buttons
//! of a launch choice narrow together.
//!
//! A launch choice explains itself in two places and nowhere else. Above its rows, one line of path (`Head::Crumb`, a
//! choice of several steps): the agent, what was chosen in the steps already passed, and what this step chooses («Gentle
//! Shell › opus-sonnet-deepseek › modelo»). And beside the recommended row, after a ★, what the recommendation is for in
//! a few words (`LaunchSelection::brief`: «para interfaz»), so the reason is always about the row it is written on; a
//! modal too narrow to hold it there draws it on a line of its own under that row.

use super::commands::choices::Choice;
use super::keys::Dir;
use super::theme;
use crate::assistant::engine::{capabilities, EngineCapability};
use super::tree::CURSOR;
use crate::assistant::{discovery, models, registry};
use ratatui::buffer::Buffer;
use std::{borrow::Cow, cell::Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

pub(super) const SELECTION_UNKNOWN: &str = "Selección actual: no disponible en la terminal";
pub(super) const CHOOSE_LATER: &str = "Enter elige · /provider <motor>";
pub(super) const TITLE: &str = "Proveedor";
/// The keys of step 2, in its bottom border.
pub(super) const MODELS_HINT: &str = "Enter guarda · Esc vuelve";
/// The keys of the effort modal, in its bottom border: Esc closes it (there is no step to go back to).
pub(super) const EFFORT_HINT: &str = "Enter guarda · Esc cierra";
/// The keys of a command's choices: Enter runs the row (or opens its next choices), Esc closes.
pub(super) const CHOICE_HINT: &str = "Enter elige · Esc cierra";
/// The same one level deeper: Esc goes back to the row that opened it.
pub(super) const CHOICE_BACK_HINT: &str = "Enter elige · Esc vuelve";
/// The last row of the effort modal: forget the saved level (`/effort default`).
const DEFAULT_ROW: &str = "default";
const AVAILABLE: &str = "Disponible";
const UNAVAILABLE: &str = "No disponible";
const UNCHECKED: &str = "Disponibilidad no comprobada.";
/// The modal never grows wider than this (cells, borders included); a row carries the provider's passive reason (CLI missing, no session).
const MAX_WIDTH: u16 = 92;
/// The width of the modal when its rows are short (the unchecked picker).
const BASE_WIDTH: u16 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) label: &'static str,
    pub(super) word: String,
}

/// What a one-list modal lists (`ModelStep::list`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListKind {
    /// The levels of the active model (a bare `/effort`).
    Effort,
    /// A command's choices (`commands::choices`); `nested` one level below the first, where Esc goes back.
    Choice { nested: bool },
}

impl ListKind {
    /// Its keys, in the bottom border.
    fn hint(self) -> &'static str {
        match self {
            Self::Effort => EFFORT_HINT,
            Self::Choice { nested: false } => CHOICE_HINT,
            Self::Choice { nested: true } => CHOICE_BACK_HINT,
        }
    }
}

/// One level of a command's choices: its title, its rows and where the cursor was when a row opened the next level.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Level {
    title: String,
    items: Vec<Choice>,
    cursor: usize,
}

/// One model of step 2.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelRow {
    name: Cow<'static, str>,
    display: Cow<'static, str>,
    /// Use the same snapshot as the row, not a fresh credential lookup on each redraw.
    efforts: &'static [&'static str],
    /// The configured default, if the source still lists it.
    default: bool,
    /// A launch choice: what AETHER recommends for the task (« (recomendado)»).
    recommended: bool,
}

impl ModelRow {
    /// A row with nothing marked.
    fn plain(name: impl Into<Cow<'static, str>>, display: impl Into<Cow<'static, str>>) -> Self {
        Self { name: name.into(), display: display.into(), efforts: &[], default: false, recommended: false }
    }
}

/// What Enter on the last step of a launch picker hands the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Launch {
    pub(super) model: String,
    /// The effort and the profile chosen beside the model (a Gentle Shell launch; an empty one is "none"). `None`: only the
    /// model was chosen, and the rest stays as the request asked.
    pub(super) rest: Option<(String, String)>,
    /// The agent of the open tab, for a choice with agent tabs: it is what launches, whichever agent the request named.
    /// `None` without tabs: the request's own agent.
    pub(super) program: Option<String>,
}

/// The keys of a launch choice's step that another step follows, in its bottom border (as wide as the last step's).
const LAUNCH_NEXT_HINT: &str = "Enter sigue · Esc cancela";
/// What the bottom border of a choice with agent tabs adds before its other keys.
const TABS_HINT: &str = "←/→ agente · ";
/// What heads the lines that say what the agent of a launch choice is for, and the most lines of them (a longer one
/// ends in «…» on its last line, as does one a short screen cuts: `purpose_cut`).
const PURPOSE_LABEL: &str = "Para qué: ";
const PURPOSE_LINES: usize = 8;

/// `lines` of what the agent is for, the last one ending in «…» when `cut`: the reader sees the text goes on.
fn purpose_cut(mut lines: Vec<String>, cut: bool, width: usize) -> Vec<String> {
    if let Some(last) = lines.last_mut().filter(|_| cut) {
        *last = clip(&format!("{} …", last.trim_end()), width.max(1));
    }
    lines
}

/// A line of what the agent is for: its label lit on the first one.
fn purpose_line(line: &str) -> Line<'static> {
    match line.strip_prefix(PURPOSE_LABEL) {
        Some(rest) => Line::from(vec![
            Span::styled(PURPOSE_LABEL, Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)),
            Span::styled(rest.to_owned(), Style::new().fg(theme::TEXT)),
        ]),
        None => Line::styled(line.to_owned(), Style::new().fg(theme::TEXT)),
    }
}

/// The most lines of warning a launch choice draws above its rows (its tab strip, its path and its rules are apart).
const HEAD_LINES: usize = 6;
/// What a list that can be searched adds last to its bottom border (a narrow modal clips it first).
const SEARCH_HINT: &str = "/ busca";
/// What a launch choice with a filter adds to its bottom border, after its other keys.
const GROUP_HINT: &str = "Tab filtra";
/// The marks of a row that wear their own colour: what the request asked for, what is saved. What is recommended is
/// marked with `BEST`, last on its row.
const MARKS: [(&str, Color); 2] = [(REQUESTED, theme::CYAN), (" (actual)", theme::GOLD)];
/// What marks the tab of the agent the router puts first for the task, and the button of a filter that holds the
/// recommended row.
const STAR: &str = "★ ";
/// The profile row that starts Gentle Shell with no profile, and the effort row that leaves the effort to the model.
const NO_PROFILE: &str = "sin perfil";
const DEFAULT_EFFORT: &str = "por defecto";
/// What marks the recommended row of a launch choice, last on it (or on a line of its own under it, `hanging`): the
/// star and then what it is recommended for (`ModelStep::why`), or `RECOMMENDED` when the step has nothing to say.
const BEST: &str = "  ★";
const RECOMMENDED: &str = "recomendado";
const REQUESTED: &str = " (solicitado)";
/// What joins the parts of a launch choice's path.
const CRUMB: &str = " › ";
/// The button of the models that name no family, last among the families of a catalogue that names some.
const NO_FAMILY: &str = "sin familia";
/// The button of the profiles none of whose models says a provider.
const NO_PROVIDER: &str = "sin proveedor identificado";
/// The providers AETHER has an agent for, as `GentleLaunchChoice::providers` names them, with what their button says;
/// they are listed first and in this order. Any other provider keeps its own name, after them.
const PROVIDERS: [(&str, &str); 4] = [("claude", "Claude"), ("codex", "Codex"), ("agy", "Gemini (Antigravity)"), ("deepseek", "DeepSeek")];

/// What the button of the provider `key` says (the empty one: the profiles without an identified provider).
fn provider_label(key: &str) -> &str {
    if key.is_empty() { return NO_PROVIDER; }
    PROVIDERS.iter().find(|(k, _)| *k == key).map_or(key, |(_, label)| label)
}

/// One button of a launch choice's filter: a family of the catalogue, a provider of the saved profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Group {
    label: String,
    /// The rows it leaves in the list while it is on.
    rows: Vec<usize>,
    /// It holds the recommended row: its button wears the star.
    recommended: bool,
    /// Its own colour instead of the step's brand (each provider wears its own).
    tint: Option<Color>,
}

impl Group {
    fn new(label: &str) -> Self {
        Self { label: label.to_owned(), rows: Vec::new(), recommended: false, tint: None }
    }
}

/// Where one button of a filter is drawn: its line, the cells it starts and ends on, and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chip {
    line: usize,
    start: usize,
    end: usize,
    text: String,
}

/// The filter of a launch choice's list (the families of a catalogue, the providers of the saved profiles): one line of
/// buttons above the rows, «todas» first. It is never a step: with «todas» on, as the choice opens, every row is listed
/// and Enter goes on; any other button only narrows the list to its rows, and «todas» (or the same button again) brings
/// them all back.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Filter {
    /// What the buttons narrow by, said before them: «Familia», «Proveedor».
    word: &'static str,
    /// The first button, the one that is on while nothing is filtered: «todas», «todos».
    all: &'static str,
    groups: Vec<Group>,
    /// The group that is on; `None`: every row is listed.
    on: Option<usize>,
}

impl Filter {
    /// The families of a catalogue as the filter of its models (`models` in the order the rows list them): each family
    /// where its first model is listed, then «sin familia» for the models that name none. `None` when no model names a
    /// family (a program without a catalogue of its own, or models the table does not list): there is nothing to filter by.
    fn families(engine: &str, models: &[String], recommended: Option<&str>) -> Option<Self> {
        let mut groups: Vec<Group> = Vec::new();
        let mut loose = Group::new(NO_FAMILY);
        for (row, model) in models.iter().enumerate() {
            let at = models::family(engine, model).map(|family| groups.iter().position(|g| g.label == family).unwrap_or_else(|| {
                groups.push(Group::new(family));
                groups.len() - 1
            }));
            let group = match at { Some(at) => &mut groups[at], None => &mut loose };
            group.rows.push(row);
            group.recommended |= recommended == Some(model.as_str());
        }
        if groups.is_empty() { return None; }
        if !loose.rows.is_empty() { groups.push(loose); }
        Some(Self { word: "Familia", all: "todas", groups, on: None })
    }

    /// Whether button `chip` is the one that is on (the first one, «todas», while nothing is filtered).
    fn is_on(&self, chip: usize) -> bool {
        self.on.map_or(0, |group| group + 1) == chip
    }

    /// What button `chip` says: «todas», or its group with the star when it holds the recommended row; the one that is
    /// on in brackets.
    fn cell(&self, chip: usize) -> String {
        let label = match chip.checked_sub(1).and_then(|group| self.groups.get(group)) {
            Some(group) if group.recommended => format!("{STAR}{}", group.label),
            Some(group) => group.label.clone(),
            None => self.all.to_owned(),
        };
        if self.is_on(chip) { format!("[{label}]") } else { format!(" {label} ") }
    }

    /// Every button, «todas» first, laid out in lines of `width` cells. The word goes before the first one and the
    /// lines after the first start under it; a button that does not fit after the others starts a new line.
    fn chips(&self, width: usize) -> Vec<Chip> {
        let indent = self.word.chars().count() + 2;
        let (mut line, mut x) = (0, indent);
        (0..=self.groups.len()).map(|chip| {
            let text = self.cell(chip);
            let len = text.chars().count();
            if x > indent && x + 1 + len > width {
                (line, x) = (line + 1, indent);
            }
            let start = if x > indent { x + 1 } else { x };
            x = start + len;
            Chip { line, start, end: x, text }
        }).collect()
    }

    /// How many lines the buttons take in `width` cells.
    fn lines(&self, width: usize) -> usize {
        self.chips(width).last().map_or(0, |chip| chip.line + 1)
    }

    /// How many cells the buttons take in one line.
    fn width(&self) -> usize {
        self.chips(usize::MAX / 2).last().map_or(0, |chip| chip.end)
    }
}

/// A Gentle Shell launch choice: three steps of the same modal (profile, model, effort), each with its recommended row
/// and the row the request asked for marked. The profile step lists every saved profile and «sin perfil»; the providers
/// the profiles use are its filter (`providers_filter`), never a step of their own. The cursor of each step starts on
/// what the request asked for, else on what the profile just chosen brings (its orchestrator's model and thinking, when
/// the request named no model), else on the recommended value: Enter through the three launches exactly that.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Flow {
    id: String,
    label: String,
    models: Vec<String>,
    choice: crate::aether::GentleLaunchChoice,
    /// Why what the request chose was dropped, above every step.
    note: Option<String>,
    /// What the recommendation is for (`LaunchSelection::brief`), beside the recommended profile.
    brief: String,
    /// Chosen in the steps already passed: the profile (empty for none), then the model.
    profile: Option<String>,
    model: Option<String>,
}

impl Flow {
    fn profile_info(&self) -> Option<&crate::terminal::gentle_profiles::ProfileInfo> {
        let name = self.profile.as_deref().filter(|p| !p.is_empty())?;
        self.choice.profiles.iter().find(|p| p.name == name)
    }

    /// The providers profile `i` uses; none when no model of its roles says one.
    fn providers_of(&self, i: usize) -> &[String] {
        self.choice.providers.get(i).map_or(&[][..], Vec::as_slice)
    }

    /// Whether profile `i` is listed under `provider` (the empty one lists the profiles without any).
    fn uses(&self, i: usize, provider: &str) -> bool {
        let own = self.providers_of(i);
        if provider.is_empty() { own.is_empty() } else { own.iter().any(|p| p == provider) }
    }

    /// Every provider the saved profiles use: the known ones first (`PROVIDERS`), then the others by name, then the
    /// group of the profiles without an identified provider (the empty name).
    fn providers(&self) -> Vec<String> {
        let used = |provider: &str| (0..self.choice.profiles.len()).any(|i| self.uses(i, provider));
        let mut others: Vec<&str> = self.choice.providers.iter().flatten().map(String::as_str).filter(|p| !p.is_empty() && PROVIDERS.iter().all(|(k, _)| k != p)).collect();
        others.sort_unstable();
        others.dedup();
        PROVIDERS.iter().map(|(key, _)| *key).chain(others).chain(std::iter::once("")).filter(|key| used(key)).map(str::to_owned).collect()
    }

    /// The providers the saved profiles use as the filter of the profile step, each in its own colour: a provider
    /// leaves the profiles that use it (`GentleLaunchChoice::providers`: what the models of their roles say, never their
    /// names) and «sin perfil», the row after the profiles; the profiles whose models say none are one more button.
    /// `None` without saved profiles: there is nothing to filter.
    fn providers_filter(&self) -> Option<Filter> {
        let profiles = &self.choice.profiles;
        if profiles.is_empty() { return None; }
        let groups = self.providers().into_iter().map(|key| {
            let rows: Vec<usize> = (0..profiles.len()).filter(|&i| self.uses(i, &key)).chain(std::iter::once(profiles.len())).collect();
            Group {
                label: provider_label(&key).to_owned(),
                recommended: rows.iter().filter_map(|&i| profiles.get(i)).any(|p| self.choice.recommended.is_profile(&p.name)),
                tint: Some(if key.is_empty() { theme::NEUTRAL } else { theme::identity(&key).color }),
                rows,
            }
        }).collect();
        Some(Filter { word: "Proveedor", all: "todos", groups, on: None })
    }

    /// The step that is open, with its cursor on the preselected row.
    fn step(&self) -> ModelStep {
        use crate::terminal::gentle_profiles::canonical_model;
        const STEPS: u8 = 3;
        let (asked, rec) = (&self.choice.asked, &self.choice.recommended);
        let row = |name: &str, display: String, recommended: bool| ModelRow { recommended, ..ModelRow::plain(name.to_owned(), display) };
        let said = |profile: &str| if profile.is_empty() { NO_PROFILE.to_owned() } else { profile.to_owned() };
        // `wanted`: the rows to start on, best first. `last`: with none of them listed the step starts on its last row
        // (the default effort) instead of its first. `passed`: what the steps already passed chose, for the path above
        // the rows. `why`: what the recommended row says after its star: the profile says what the recommendation is
        // for; a model and an effort say nothing more.
        let (n, title, rows, saved, wanted, last, passed, why): (u8, &str, Vec<ModelRow>, Option<String>, [Option<String>; 3], bool, Vec<String>, String) = match (&self.profile, &self.model) {
            (None, _) => {
                let mut rows: Vec<ModelRow> = self.choice.profiles.iter().map(|p| {
                    let orchestrator: Vec<String> = [p.orchestrator_model.as_deref().map(canonical_model), p.orchestrator_thinking.clone()].into_iter().flatten().collect();
                    let display = std::iter::once(p.name.clone()).chain(orchestrator).collect::<Vec<_>>().join(" · ");
                    row(&p.name, display, rec.is_profile(&p.name))
                }).collect();
                rows.push(row("", NO_PROFILE.into(), false));
                (1, "Perfil", rows, asked.profile.clone(), [asked.profile.clone(), rec.profile.clone(), None], false, Vec::new(), self.brief.clone())
            }
            (Some(profile), None) => {
                let rows = self.models.iter().map(|m| row(m, m.clone(), rec.is_model(m))).collect();
                let orchestrator = self.profile_info().and_then(|p| p.orchestrator_model.as_deref().map(canonical_model));
                (2, "Modelo", rows, asked.model.clone(), [asked.model.clone(), orchestrator, rec.model.clone()], false, vec![said(profile)], String::new())
            }
            (Some(profile), Some(model)) => {
                let levels = self.models.iter().position(|m| m == model).and_then(|i| self.choice.efforts.get(i)).cloned().unwrap_or_default();
                let mut rows: Vec<ModelRow> = levels.iter().map(|l| row(l, l.clone(), rec.is_effort(l))).collect();
                // With a profile and no effort the host starts with the profile's thinking: the row says so.
                let unset = match self.profile_info().and_then(|p| p.orchestrator_thinking.as_deref()) {
                    Some(thinking) => format!("{DEFAULT_EFFORT} (el del perfil: {thinking})"),
                    None => DEFAULT_EFFORT.to_owned(),
                };
                rows.push(row("", unset, false));
                // The profile's thinking goes with its orchestrator: a model the request named keeps the recommended effort.
                let thinking = self.profile_info().filter(|_| asked.model.is_none()).and_then(|p| p.orchestrator_thinking.clone());
                (3, "Esfuerzo", rows, asked.effort.clone(), [asked.effort.clone(), thinking, rec.effort.clone()], true, vec![said(profile), model.clone()], String::new())
            }
        };
        // The empty name («sin perfil», the default effort) is never what a step starts on because it was asked for.
        let cursor = wanted.into_iter().flatten().filter(|w| !w.is_empty()).find_map(|w| rows.iter().position(|r| r.name == w))
            .unwrap_or(if last { rows.len() - 1 } else { 0 });
        ModelStep {
            engine: "gentle-shell", rows, saved, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((self.id.clone(), format!("{title} de inicio · {} ({n}/{STEPS})", self.label))),
            note: self.note.clone(), crumb: crumb(&self.label, passed, title), why, more: n < STEPS,
            filter: if n == 1 { self.providers_filter() } else { None },
        }
    }
}

/// The effort step that follows the model in a launch choice of any program but Gentle Shell (Claude Code, Codex): the
/// levels the catalog confirms for the model chosen, and a last row that leaves the model's own default. The cursor starts
/// on what the request asked for, else on that last row: Enter through both launches what the request asked.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EffortChoice {
    id: String,
    label: String,
    engine: &'static str,
    models: Vec<String>,
    /// The levels each of `models` accepts, in the same order (`LaunchSelection::efforts`).
    efforts: Vec<Vec<String>>,
    /// The effort the request asked for.
    asked: Option<String>,
    note: Option<String>,
    /// The model chosen in the first step; `None` while it is open.
    model: Option<String>,
}

impl EffortChoice {
    /// The levels `model` accepts beside it; empty when the catalog confirms none.
    fn levels(&self, model: &str) -> &[String] {
        self.models.iter().position(|m| m == model).and_then(|i| self.efforts.get(i)).map_or(&[][..], Vec::as_slice)
    }

    /// The effort step of `model`.
    fn step(&self, model: &str) -> ModelStep {
        let levels = self.levels(model);
        let mut rows: Vec<ModelRow> = levels.iter().map(|l| ModelRow::plain(l.clone(), l.clone())).collect();
        // No effort: the agent starts with the model's own default, which the row names when the catalog says it.
        let unset = match models::default_effort(self.engine, model) {
            Some(own) => format!("{DEFAULT_EFFORT} (el del modelo: {own})"),
            None => DEFAULT_EFFORT.to_owned(),
        };
        rows.push(ModelRow::plain("", unset));
        let asked = self.asked.clone().filter(|a| levels.contains(a));
        let cursor = asked.as_deref().and_then(|a| rows.iter().position(|r| r.name == a)).unwrap_or(rows.len() - 1);
        ModelStep {
            engine: self.engine, rows, saved: asked, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((self.id.clone(), format!("Esfuerzo de inicio · {} (2/2)", self.label))),
            note: self.note.clone(), crumb: crumb(&self.label, vec![model.to_owned()], "Esfuerzo"), why: String::new(), more: false, filter: None,
        }
    }
}

/// The path of a launch choice's step: the agent, what the steps already passed chose, and what this one chooses (its
/// title's word, in lower case).
fn crumb(agent: &str, passed: Vec<String>, title: &str) -> Vec<String> {
    std::iter::once(agent.to_owned()).chain(passed).chain(std::iter::once(title.to_lowercase())).collect()
}

/// Step 2: the models of one engine, its saved model (the «(actual)» one) and where the cursor and the visible window are.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelStep {
    engine: &'static str,
    rows: Vec<ModelRow>,
    saved: Option<String>,
    cursor: usize,
    /// First row drawn, counted among the rows the search leaves. Moved by the draw (which knows how many rows fit) so the
    /// cursor stays visible, and read by the click mapping: it is what the last frame showed.
    top: Cell<usize>,
    /// The search typed after `/`, as typed; `None` without one. Only the rows it matches are drawn and reachable.
    query: Option<String>,
    /// `Some` when this step is a one-list modal: what it lists and its title. The effort modal (T6): the levels of one model
    /// (`name` is the level, or `default`). A command's choices (a bare `/theme`, `/key`, `/roots`…): `name` is the command
    /// line the row runs. Not models: the same frame, window, cursor, search and click mapping, with their own title, keys
    /// and row text.
    list: Option<(ListKind, String)>,
    /// `Some` when this step is a launch choice: the pending request's id and the step's title.
    launch: Option<(String, String)>,
    /// A launch choice: why what the request chose was dropped, drawn above the rows.
    note: Option<String>,
    /// A launch choice of several steps: its path, drawn in one line above the rows (the agent, what was already chosen,
    /// what this step chooses). Empty for every other list.
    crumb: Vec<String>,
    /// A launch choice: what the recommended row says after its star (what it is recommended for). Empty: the row says
    /// only that it is recommended.
    why: String,
    /// A launch choice of several steps: Enter here opens the next one instead of choosing.
    more: bool,
    /// A launch choice whose rows can be narrowed by group (the families of a catalogue, the providers of the saved
    /// profiles): the buttons above the rows and the one that is on. `None` for every other list.
    filter: Option<Filter>,
}

impl ModelStep {
    /// The rows the filter and the search leave, in order: every row with «todas» on and without a search (or with an
    /// empty one).
    fn visible(&self) -> Vec<usize> {
        let group = self.filter.as_ref().and_then(|f| f.groups.get(f.on?));
        let query = self.query.as_deref().map(super::radar::fold).filter(|q| !q.is_empty());
        (0..self.rows.len())
            .filter(|row| group.is_none_or(|g| g.rows.contains(row)))
            .filter(|&i| query.as_ref().is_none_or(|q| super::radar::fold(&format!("{} {}", self.rows[i].display, self.rows[i].name)).contains(q.as_str())))
            .collect()
    }

    /// Turns button `chip` of the filter on (the first one, «todas», lists every row again). The cursor stays on its
    /// row when the filter leaves it; else it goes to the row the request asked for, else to the recommended one, else
    /// to the first row left. False, and nothing changes, without a filter and for a button it does not have.
    fn turn_on(&mut self, chip: usize) -> bool {
        let Some(filter) = self.filter.as_mut().filter(|f| chip <= f.groups.len()) else { return false };
        filter.on = chip.checked_sub(1);
        self.top.set(0);
        let visible = self.visible();
        if !visible.contains(&self.cursor) {
            let asked = visible.iter().find(|&&i| self.saved.as_deref() == Some(self.rows[i].name.as_ref()));
            let wanted = asked.or_else(|| visible.iter().find(|&&i| self.rows[i].recommended)).or(visible.first());
            if let Some(&row) = wanted {
                self.cursor = row;
            }
        }
        true
    }

    /// The row under the cursor, unless the search hides it (nothing is left to choose).
    fn current(&self) -> Option<&ModelRow> {
        self.visible().contains(&self.cursor).then(|| self.rows.get(self.cursor)).flatten()
    }

    /// What the recommended row of a launch choice says after its star.
    fn reason(&self) -> &str {
        if self.why.trim().is_empty() { RECOMMENDED } else { self.why.trim() }
    }
}

/// What the modal shows and where its cursor is. `chose` only makes the fixed footer appear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picker {
    rows: Vec<Row>,
    /// The saved engine when the caller knows it; the terminal never does.
    current: Option<String>,
    /// The cursor of step 1; step 2 leaves it where it was, so going back lands on the provider that was opened.
    pub(super) cursor: usize,
    pub(super) chose: bool,
    /// What the last Enter answered (the panel's note), drawn inside the modal so it is seen in the same redraw.
    notice: Option<String>,
    /// `Some` while step 2 is open.
    models: Option<ModelStep>,
    model_watch: discovery::Watch,
    /// `Some` while a Gentle Shell launch choice is open: `models` is then the step it is on.
    flow: Option<Flow>,
    /// `Some` while a launch choice of another program whose catalog confirms efforts is open: the model step is
    /// followed by the effort of the model chosen.
    effort_choice: Option<EffortChoice>,
    /// A launch choice with agent tabs: every agent offered for the task, in its chain's order, each its own choice of
    /// the same request; `tab` is the one open. Empty for every other picker and for a choice of one program alone.
    tabs: Vec<crate::aether::LaunchSelection>,
    tab: usize,
    /// What the agent of a launch choice is for (`LaunchSelection::task`), said above its rows.
    purpose: String,
    /// The levels of a command's choices, the open one last; empty for every other picker.
    choices: Vec<Level>,
    /// The command whose choices are open; empty for every other picker.
    command: String,
}

/// One line above the rows: a launch choice's agent tabs and the rule under them, a warning, its path, the buttons of
/// its filter, the rule before its rows; and the search line of any list being searched.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Head {
    /// A line of what the agent of a launch choice is for (`Picker::purpose`).
    Purpose(String),
    Tabs,
    Rule,
    Warn(String),
    /// The path of a launch choice of several steps (`ModelStep::crumb`).
    Crumb,
    /// This line of the buttons of a launch choice's filter (`Filter::chips`).
    Groups(usize),
    /// The rule between what is said above the rows and the rows.
    Split,
    Search,
}

impl Default for Picker {
    /// The terminal's picker: readiness unchecked, selection unknown.
    fn default() -> Self {
        Self::new(&capabilities(None), None)
    }
}

impl Picker {
    pub(super) fn new(caps: &[EngineCapability], current: Option<&str>) -> Self {
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false, notice: None, models: None, model_watch: discovery::Watch::default(), flow: None, effort_choice: None, tabs: Vec::new(), tab: 0, purpose: String::new(), choices: Vec::new(), command: String::new() }
    }

    /// A picker that is one list (`step`) from the start: the effort modal, a launch choice.
    fn of_step(step: ModelStep, notice: Option<String>) -> Self {
        Self { models: Some(step), notice, ..Self::new(&[], None) }
    }

    /// The engines of step 1.
    #[cfg(test)]
    pub(super) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The effort modal (T6, S6): the levels of one model as rows, in the order given, with the cursor on `current` (else on `default`,
    /// else on the first row). Unless the level is part of the model id (AGY), a last `default` row hands the choice back to the model's
    /// default. `None` without levels: there is nothing to pick. The cursor and the marks only read what the caller passes: this
    /// modal never saves anything itself, the loop applies the row through the panel's `/effort` path.
    pub(super) fn for_efforts(engine: &'static str, title: String, levels: &[&'static str], default: Option<&str>, current: Option<&str>) -> Option<Self> {
        if levels.is_empty() {
            return None;
        }
        let in_model = models::effort_is_in_model(engine);
        let default = default.filter(|_| !in_model);
        let mut rows: Vec<ModelRow> = levels.iter().map(|l| ModelRow { default: default == Some(*l), ..ModelRow::plain(*l, *l) }).collect();
        if !in_model {
            rows.push(ModelRow::plain(DEFAULT_ROW, DEFAULT_ROW));
        }
        let saved = current.filter(|c| levels.contains(c)).map(str::to_owned);
        let cursor = saved.as_deref().or(default).and_then(|l| rows.iter().position(|r| r.name == l)).unwrap_or(0);
        let step = ModelStep { engine, rows, saved, cursor, top: Cell::new(0), query: None, list: Some((ListKind::Effort, title)), launch: None, note: None, crumb: Vec::new(), why: String::new(), more: false, filter: None };
        Some(Self::of_step(step, None))
    }

    /// The launch choice of a pending request: the model of its program in one step, with the families of its catalogue
    /// as an optional filter, or, for Gentle Shell, the profile, the model and the effort in three (`Flow`), with the
    /// providers as the filter of the profiles. What the request asked for is marked « (solicitado)» and starts under
    /// the cursor.
    /// With agent tabs (`LaunchSelection::tabs`) it opens on the request's own agent, its tab among the others.
    pub(super) fn for_launch(mut view: crate::aether::LaunchSelection) -> Self {
        let tabs = std::mem::take(&mut view.tabs);
        let tab = tabs.iter().position(|t| t.program == view.program).unwrap_or(0);
        let purpose = view.task.clone();
        let mut picker = Self::launch_choice(view);
        picker.tabs = tabs;
        picker.tab = tab;
        picker.purpose = purpose;
        picker
    }

    /// ←/→ in a launch choice with agent tabs: the next (`forward`) or previous agent's choice opens from its first step,
    /// wrapping around; what was picked on the tab left is not kept. False, and nothing changes, with nothing to move to.
    pub(super) fn switch_tab(&mut self, forward: bool) -> bool {
        let len = self.tabs.len();
        if len < 2 || self.launch_id().is_none() { return false; }
        let tab = if forward { (self.tab + 1) % len } else { (self.tab + len - 1) % len };
        let tabs = std::mem::take(&mut self.tabs);
        let mut next = Self::launch_choice(tabs[tab].clone());
        next.purpose = std::mem::take(&mut self.purpose);
        next.tabs = tabs;
        next.tab = tab;
        *self = next;
        true
    }

    /// The agent the open tab launches; `None` for a choice without tabs (the request's own agent launches).
    pub(super) fn launch_program(&self) -> Option<&str> {
        self.tabs.get(self.tab).map(|t| t.program.as_str())
    }

    /// The choice of one agent, without tabs.
    fn launch_choice(mut view: crate::aether::LaunchSelection) -> Self {
        if let Some(catalog) = view.catalog_note.take() {
            view.note = Some(match view.note {
                Some(note) => format!("{note} · {catalog}"),
                None => catalog,
            });
        }
        let label = crate::assistant::actions::launch::label(&view.program);
        if let Some(choice) = view.gentle {
            let flow = Flow { id: view.id, label: label.to_owned(), models: view.models, choice, note: view.note, brief: view.brief, profile: None, model: None };
            return Self { flow: Some(flow.clone()), ..Self::of_step(flow.step(), None) };
        }
        let engine = crate::assistant::actions::launch::engine_for(&view.program).unwrap_or("gentle-shell");
        let chooses_effort = view.chooses_effort();
        let recommended = view.recommended.as_deref();
        // The whole catalogue is always listed; its families only filter it, and no family is made up for its models.
        let opencode = view.program == crate::terminal::protocol::PROGRAM_OPENCODE;
        let mut models = view.models;
        let has_models = !models.is_empty();
        if opencode { models.insert(0, String::new()); }
        let filter = Filter::families(engine, &models, recommended);
        let rows: Vec<_> = models.into_iter().map(|id| {
            if opencode && id.is_empty() { return ModelRow::plain("", "Sin elegir modelo"); }
            ModelRow { recommended: recommended == Some(id.as_str()), ..ModelRow::plain(id.clone(), id) }
        }).collect();
        // OpenCode only highlights a model when requested; other agents still start on the recommendation or first row.
        let fallback = if opencode { None } else { recommended };
        let cursor = [view.preferred.as_deref(), fallback].into_iter().flatten().find_map(|p| rows.iter().position(|r| r.name == p)).unwrap_or(0);
        let notice = if !view.catalog_available {
            Some("Catálogo no disponible para este agente.")
        } else if !has_models {
            Some("No hay modelos disponibles para este agente.")
        } else {
            None
        };
        // A catalog that confirms efforts: the effort of the model chosen is the second step.
        let effort_choice = chooses_effort.then(|| EffortChoice {
            id: view.id.clone(), label: label.to_owned(), engine, models: rows.iter().map(|r| r.name.to_string()).collect(),
            efforts: view.efforts, asked: view.effort, note: view.note.clone(), model: None,
        });
        let title = if effort_choice.is_some() { format!("Modelo de inicio · {label} (1/2)") } else { format!("Modelo de inicio · {label}") };
        let step = ModelStep { engine, rows, saved: view.preferred, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((view.id, title)), note: view.note, crumb: Vec::new(), why: view.brief, more: effort_choice.is_some(), filter };
        Self { effort_choice, ..Self::of_step(step, notice.map(str::to_owned)) }
    }

    pub(super) fn launch_id(&self) -> Option<&str> {
        Some(&self.models.as_ref()?.launch.as_ref()?.0)
    }

    /// The model the launch choice stands on: the row under the cursor of its model step, the model already chosen once
    /// a Gentle Shell choice is past it, none before it (on a profile).
    #[cfg(test)]
    pub(super) fn launch_model(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        match (&self.flow, &self.effort_choice) {
            (Some(Flow { profile: None, .. }), _) => None,
            (Some(Flow { model: Some(model), .. }), _) | (_, Some(EffortChoice { model: Some(model), .. })) => Some(model),
            _ => step.current().map(|row| row.name.as_ref()),
        }
    }

    /// Enter in a launch choice. On its last step: what to launch, whatever its filter says (the row under the cursor
    /// is one the filter leaves). On an earlier step (the profile and the model of a Gentle Shell choice): the row
    /// under the cursor is kept, the next step opens with its own preselection, and nothing is chosen yet.
    pub(super) fn launch_enter(&mut self) -> Option<Launch> {
        let program = self.launch_program().map(str::to_owned);
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        let name = step.current()?.name.to_string();
        if let Some(choice) = self.effort_choice.as_mut() {
            // The effort step: the model chosen with this level (empty: the model's default) and no profile.
            if let Some(model) = &choice.model { return Some(Launch { model: model.clone(), rest: Some((name, String::new())), program }) }
            // A model without levels launches as before; any other opens its effort step.
            if choice.levels(&name).is_empty() { return Some(Launch { model: name, rest: None, program }) }
            self.models = Some(choice.step(&name));
            choice.model = Some(name);
            self.notice = None;
            return None;
        }
        let Some(flow) = self.flow.as_mut() else { return Some(Launch { model: name, rest: None, program }) };
        match (&flow.profile, &flow.model) {
            (None, _) => flow.profile = Some(name),
            (Some(_), None) => flow.model = Some(name),
            (Some(profile), Some(model)) => return Some(Launch { model: model.clone(), rest: Some((name, profile.clone())), program }),
        }
        self.models = Some(flow.step());
        self.notice = None;
        None
    }

    /// Tab and Shift+Tab in a launch choice with a filter: the next (`forward`) or the previous button is on, wrapping
    /// around through «todas». False, and nothing changes, in a list without a filter.
    pub(super) fn cycle_group(&mut self, forward: bool) -> bool {
        let Some(step) = self.models.as_mut() else { return false };
        let Some(filter) = step.filter.as_ref() else { return false };
        let (len, at) = (filter.groups.len() + 1, filter.on.map_or(0, |group| group + 1));
        step.turn_on(if forward { (at + 1) % len } else { (at + len - 1) % len })
    }

    /// A click on button `chip` of a launch choice's filter (`chip_at`): it is on, and the one that already was goes
    /// off, so every row is listed again. False, and nothing changes, without a filter and for a button it does not have.
    pub(super) fn toggle_group(&mut self, chip: usize) -> bool {
        let Some(step) = self.models.as_mut() else { return false };
        let on = chip > 0 && step.filter.as_ref().is_some_and(|f| f.is_on(chip));
        step.turn_on(if on { 0 } else { chip })
    }

    /// The button of the open launch choice's filter that is on, as `toggle_group` counts them (0: «todas»); `None`
    /// without a filter.
    #[cfg(test)]
    pub(super) fn group_on(&self) -> Option<usize> {
        self.models.as_ref()?.filter.as_ref().map(|f| f.on.map_or(0, |group| group + 1))
    }

    /// The search of the open list (`None`: no search): it narrows the rows to what matches, and the cursor moves to the
    /// first row left when its own is hidden. False, and nothing changes, when the open step has no list to search (the
    /// providers of the `/model` picker).
    pub(super) fn set_filter(&mut self, query: Option<&str>) -> bool {
        let Some(step) = self.models.as_mut() else { return false };
        if step.query.as_deref() == query {
            return true;
        }
        step.query = query.map(str::to_owned);
        step.top.set(0);
        let visible = step.visible();
        if !visible.contains(&step.cursor) {
            if let Some(&first) = visible.first() {
                step.cursor = first;
            }
        }
        true
    }

    /// Whether the search of the open list hides every row (Enter has nothing to choose).
    pub(super) fn no_match(&self) -> bool {
        !self.manual_only() && self.models.as_ref().is_some_and(|m| m.visible().is_empty())
    }

    /// Rows of the step that is open, hidden ones included (the modal keeps its size while a search narrows them).
    pub(super) fn len(&self) -> usize {
        self.models.as_ref().map_or(self.rows.len(), |m| m.rows.len())
    }

    /// Back to the first engine with no footer (the tests open a modal this way; the loop rebuilds the picker instead).
    #[cfg(test)]
    pub(super) fn reset(&mut self) {
        self.cursor = 0;
        self.chose = false;
        self.notice = None;
        self.models = None;
        self.flow = None;
        self.effort_choice = None;
    }

    /// The engine under the cursor of step 1.
    pub(super) fn cursor_label(&self) -> Option<&'static str> {
        self.rows.get(self.cursor).map(|r| r.label)
    }

    /// Whether Esc goes back a step: step 2 of the `/model` picker, or a selector's choices one level below the first
    /// (the effort modal is not a step: Esc closes it).
    pub(super) fn in_models(&self) -> bool {
        self.choices.len() > 1 || self.models.as_ref().is_some_and(|m| m.list.is_none() && m.launch.is_none())
    }

    /// The engine and the model under the cursor of step 2.
    pub(super) fn cursor_model(&self) -> Option<(&'static str, &str)> {
        let step = self.models.as_ref().filter(|m| m.list.is_none() && m.launch.is_none())?;
        step.current().map(|m| (step.engine, m.name.as_ref()))
    }

    /// The level under the cursor of the effort modal (`default` for its last row); `None` in any other picker.
    pub(super) fn cursor_effort(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| matches!(m.list, Some((ListKind::Effort, _))))?;
        step.current().map(|m| m.name.as_ref())
    }

    /// A command's choices (a bare `/theme`, `/key`, `/roots`…): one row per `items`, titled `title`, the cursor on the
    /// first one marked `current` (else on the first). `command` is the word whose choices these are. It runs nothing: the
    /// loop runs the line of the row Enter chose, as typed, or opens its next choices, or puts it in the input to finish.
    pub(super) fn for_choices(command: &str, title: String, items: Vec<Choice>) -> Self {
        let level = Level { title, items, cursor: 0 };
        let mut picker = Self { choices: vec![level], command: command.to_owned(), ..Self::new(&[], None) };
        let first = picker.choices[0].items.iter().position(|c| c.current).unwrap_or(0);
        picker.choices[0].cursor = first;
        picker.models = Some(picker.choice_step());
        picker
    }

    /// The choices one level deeper (Enter on a `Then::Next` row): Esc comes back to the row that opened them.
    pub(super) fn open_choices(&mut self, title: String, items: Vec<Choice>) {
        if let (Some(level), Some(step)) = (self.choices.last_mut(), self.models.as_ref()) {
            level.cursor = step.cursor;
        }
        let cursor = items.iter().position(|c| c.current).unwrap_or(0);
        self.choices.push(Level { title, items, cursor });
        self.models = Some(self.choice_step());
        self.notice = None;
    }

    /// The command whose choices are open (`theme`, `key`…); `None` in any other picker.
    pub(super) fn choice_command(&self) -> Option<&str> {
        (!self.choices.is_empty()).then_some(self.command.as_str())
    }

    /// The choice under the cursor of the open level; `None` in any other picker and when the search hides every row.
    pub(super) fn cursor_choice(&self) -> Option<&Choice> {
        let step = self.models.as_ref().filter(|m| matches!(m.list, Some((ListKind::Choice { .. }, _))))?;
        let row = step.current()?;
        self.choices.last()?.items.iter().find(|c| c.line == row.name)
    }

    /// The step of the open level of choices: its rows, the current one marked, its cursor.
    fn choice_step(&self) -> ModelStep {
        let level = self.choices.last().expect("a level of choices is open");
        let rows = level.items.iter().map(|c| ModelRow::plain(c.line.clone(), c.said())).collect();
        let saved = level.items.iter().find(|c| c.current).map(|c| c.line.clone());
        let kind = ListKind::Choice { nested: self.choices.len() > 1 };
        ModelStep {
            engine: "", rows, saved, cursor: level.cursor, top: Cell::new(0), query: None, list: Some((kind, level.title.clone())),
            launch: None, note: None, crumb: Vec::new(), why: String::new(), more: false, filter: None,
        }
    }

    /// Open the provider's snapshot, even if it contains only a status and no selectable models.
    pub(super) fn open_models(&mut self, engine: &'static str, saved: Option<&str>) -> bool {
        if engine == "auto" { return false; }
        self.model_watch = discovery::Watch::default();
        let (models, note) = models::selection_with(engine, |s| self.model_watch.snapshot(s));
        let rows = Self::provider_rows(engine, models).collect::<Vec<_>>();
        let cursor = saved.and_then(|s| rows.iter().position(|r| r.name == s)).unwrap_or(0);
        self.models = Some(ModelStep {
            engine, rows, saved: saved.map(str::to_owned), cursor, top: Cell::new(0), query: None,
            list: None, launch: None, note: Some(note), crumb: Vec::new(), why: String::new(), more: false, filter: None,
        });
        self.chose = false;
        self.notice = None;
        true
    }

    fn provider_rows(engine: &str, models: &'static [models::Model]) -> impl Iterator<Item = ModelRow> + Clone {
        let default = models::default_model(engine);
        models.iter().map(move |m| ModelRow {
            default: Some(m.name) == default, efforts: m.efforts, ..ModelRow::plain(m.name, m.display)
        })
    }

    /// A settled list can change while the picker stays open. Do not disturb the other modals.
    pub(super) fn refresh_models(&mut self) -> bool {
        let Some(step) = self.models.as_mut().filter(|m| m.launch.is_none() && m.list.is_none()) else { return false };
        let (models, note) = models::selection_with(step.engine, |s| self.model_watch.snapshot(s));
        let rows = Self::provider_rows(step.engine, models);
        if rows.clone().eq(step.rows.iter().cloned()) {
            if step.note.as_ref() == Some(&note) { return false; }
            step.note = Some(note);
            return true;
        }
        let preferred = step.current().map(|r| r.name.clone());
        let query = step.query.take();
        step.rows = rows.collect();
        step.note = Some(note);
        let at = |id: &str| step.rows.iter().position(|r| r.name == id);
        step.cursor = preferred.as_deref().and_then(at).or_else(|| step.saved.as_deref().and_then(at)).unwrap_or(0);
        step.top.set(0);
        self.set_filter(query.as_deref());
        true
    }

    pub(super) fn manual_only(&self) -> bool {
        self.models.as_ref().is_some_and(|s| s.list.is_none() && s.launch.is_none() && s.rows.is_empty() && models::is_free(s.engine))
    }

    /// Esc in step 2: back to step 1 (cursor on the provider that was opened, nothing saved). False in step 1: the caller closes.
    pub(super) fn back(&mut self) -> bool {
        // A level of choices opened by a row goes back to the level of that row, its cursor where it was.
        if self.choices.len() > 1 {
            self.choices.pop();
            self.models = Some(self.choice_step());
            self.notice = None;
            return true;
        }
        if self.models.as_ref().is_some_and(|m| m.list.is_some() || m.launch.is_some()) {
            return false;
        }
        let was = self.models.take().is_some();
        if was {
            self.chose = false;
            self.notice = None;
        }
        was
    }

    /// Rebuilds the rows and the saved engine from `caps`/`saved`, keeping the cursor, the footer and the notice.
    pub(super) fn refresh(&mut self, caps: &[EngineCapability], saved: &str) {
        self.rows = caps.iter().map(row).collect();
        self.current = Some(saved.to_owned());
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    /// Enter on a row that was applied or refused: the footer and what the panel answered.
    pub(super) fn answered(&mut self, note: Option<&str>) {
        self.chose = true;
        self.notice = note.map(str::to_owned);
    }

    /// Moves the cursor of the open step one row among those the search leaves; it clamps at both ends.
    pub(super) fn step(&mut self, dir: Dir) {
        if let Some(m) = self.models.as_mut() {
            let visible = m.visible();
            let Some(last) = visible.len().checked_sub(1) else { return };
            let at = visible.iter().position(|&i| i == m.cursor).unwrap_or(0);
            let to = match dir {
                Dir::Up => at.saturating_sub(1),
                Dir::Down => (at + 1).min(last),
            };
            m.cursor = visible[to];
            return;
        }
        let (cursor, len) = (&mut self.cursor, self.rows.len());
        *cursor = match dir {
            Dir::Up => cursor.saturating_sub(1),
            Dir::Down => (*cursor + 1).min(len.saturating_sub(1)),
        };
    }

    /// Moves the cursor of the open step to row `i` (a click); true when it moved. An index past the last row changes nothing.
    pub(super) fn pick(&mut self, i: usize) -> bool {
        let (reachable, cursor) = match self.models.as_mut() {
            Some(m) => (m.visible().contains(&i), &mut m.cursor),
            None => (i < self.rows.len(), &mut self.cursor),
        };
        let moved = reachable && i != *cursor;
        if moved {
            *cursor = i;
        }
        moved
    }

    /// Enter without a chat to apply it: only shows the footer. Nothing is chosen or saved.
    pub(super) fn choose(&mut self) {
        self.chose = true;
    }

    fn notice_lines(&self, width: usize) -> Vec<String> {
        let step = self.models.as_ref().filter(|s| s.launch.is_none() && s.list.is_none());
        let note = step.and_then(|s| s.note.as_deref());
        let manual = self.manual_only().then_some("Enter activa el proveedor · /model <nombre> (sin verificar)");
        note.into_iter().chain(manual).chain(self.notice.as_deref()).flat_map(|n| wrap(n, width)).collect()
    }

    /// The recommended row of the open launch step whose reason does not fit beside it in `inner` cells. `None` when it
    /// fits, when nothing is recommended and when the search hides that row.
    fn long_reason(&self, inner: usize) -> Option<usize> {
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        step.visible().into_iter().find(|&i| step.rows[i].recommended).filter(|&i| self.row_text(i).chars().count() > inner)
    }

    /// The lines above the rows. A launch choice: its agent tabs and a rule (when it has tabs), why what the request chose
    /// was dropped (a warning of at most `HEAD_LINES` lines, so the rows always keep room), then its path in one line
    /// (a choice of several steps), the buttons of its filter (when its rows have groups), and a rule before the rows.
    /// Any list being searched: its search line.
    fn head_lines(&self, width: usize) -> Vec<Head> {
        let Some(step) = self.models.as_ref() else { return Vec::new() };
        let search = step.query.is_some().then_some(Head::Search);
        if step.launch.is_none() {
            return search.into_iter().collect();
        }
        let mut purpose = if self.purpose.is_empty() { Vec::new() } else { wrap(&format!("{PURPOSE_LABEL}{}", self.purpose), width) };
        let cut = purpose.len() > PURPOSE_LINES;
        purpose.truncate(PURPOSE_LINES);
        let purpose = purpose_cut(purpose, cut, width).into_iter().map(Head::Purpose);
        let tabs = (!self.tabs.is_empty()).then_some([Head::Tabs, Head::Rule]).into_iter().flatten();
        let note = step.note.iter().flat_map(|text| wrap(text, width)).map(Head::Warn).take(HEAD_LINES);
        let groups = step.filter.iter().flat_map(|filter| 0..filter.lines(width)).map(Head::Groups);
        let said: Vec<Head> = note.chain((!step.crumb.is_empty()).then_some(Head::Crumb)).chain(groups).collect();
        let split = (!said.is_empty()).then_some(Head::Split);
        purpose.chain(tabs).chain(said).chain(split).chain(search).collect()
    }

    /// The tab strip of a choice with agent tabs: each agent's label (★ on the router's first), the open one bracketed.
    /// The text with where each tab starts and ends, in characters.
    fn tab_strip(&self) -> (String, Vec<(usize, usize)>) {
        let mut text = String::new();
        let mut spans = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            if i > 0 { text.push_str("  "); }
            let label = format!("{}{}", if tab.star { STAR } else { "" }, crate::assistant::actions::launch::label(&tab.program));
            let cell = if i == self.tab { format!("[{label}]") } else { format!(" {label} ") };
            let start = text.chars().count();
            text.push_str(&cell);
            spans.push((start, text.chars().count()));
        }
        (text, spans)
    }

    fn selection(&self) -> String {
        match &self.current {
            Some(c) => format!("Selección actual: {c}"),
            None => SELECTION_UNKNOWN.to_owned(),
        }
    }

    /// Lines of text besides the rows: step 1 has the selection copy and the notice under them, step 2 only the notice; a
    /// launch choice also has its head lines above them.
    fn extra_lines(&self, inner: usize) -> usize {
        let selection = if self.models.is_some() { 0 } else { wrap(&self.selection(), inner).len() };
        selection + self.notice_lines(inner).len() + self.head_lines(inner).len()
    }

    /// One text line per row of the open step. Step 1: gutter, label, «(actual)» only for a known selection, availability.
    /// Step 2: gutter, display name, id, «(predeterminado)» on the default, «(actual)» on the saved model. A launch
    /// choice: gutter, name, « (solicitado)» on what the request asked for and, last on the recommended row, the star
    /// and what it is recommended for.
    pub(super) fn row_text(&self, i: usize) -> String {
        self.row_said(i, true)
    }

    /// `row_text`, with the star and the reason of a launch choice's recommended row (`reason`) or without them (they
    /// are then drawn on a line of their own under the row).
    fn row_said(&self, i: usize, reason: bool) -> String {
        if let Some(step) = &self.models {
            let m = &step.rows[i];
            let gutter = if i == step.cursor { CURSOR } else { "  " };
            let default = if m.default { " (predeterminado)" } else { "" };
            if step.launch.is_some() {
                let mark = if step.saved.as_deref() == Some(m.name.as_ref()) { REQUESTED } else { "" };
                let best = if m.recommended && reason { format!("{BEST} {}", step.reason()) } else { String::new() };
                return format!("{gutter}{}{mark}{best}", m.display);
            }
            // A command's choice says it all itself (`Choice::said`): its words, what it does, its mark.
            if matches!(step.list, Some((ListKind::Choice { .. }, _))) {
                return format!("{gutter}{}", m.display);
            }
            let mark = if step.saved.as_deref() == Some(m.name.as_ref()) { " (actual)" } else { "" };
            if step.list.is_some() {
                let about = if m.name == DEFAULT_ROW { " (vuelve al predeterminado del modelo)" } else { "" };
                return format!("{gutter}{}{about}{default}{mark}", m.display);
            }
            return format!("{gutter}{} · {}{default}{mark}", m.display, m.name);
        }
        let r = &self.rows[i];
        let gutter = if i == self.cursor { CURSOR } else { "  " };
        let mark = if self.current.as_deref() == Some(r.label) { " (actual)" } else { "" };
        let transport = registry::get(r.label).map_or("", |engine| engine.transport);
        format!("{gutter}{}{mark}: {transport}{}", r.label, r.word)
    }
}

fn row(c: &EngineCapability) -> Row {
    let word = if c.supported && c.ready == Some(true) {
        AVAILABLE.to_owned()
    } else if let Some(reason) = c.reason {
        reason.to_owned()
    } else if c.supported {
        UNCHECKED.to_owned()
    } else {
        UNAVAILABLE.to_owned()
    };
    Row { label: c.engine, word }
}

/// `text` cut to `width` characters, ending in «…» when something was dropped.
fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let keep = width.saturating_sub(1);
    text.chars().take(keep).chain(std::iter::once('…').filter(|_| width > 0)).collect()
}

/// Greedy word wrap to `width` characters per line; a word longer than a line is split.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            lines.push(word.drain(..width).collect());
        }
        let word: String = word.into_iter().collect();
        if word.is_empty() {
            continue;
        }
        let needed = if line.is_empty() { word.chars().count() } else { line.chars().count() + 1 + word.chars().count() };
        if needed > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Where the modal sits inside `body`: centred, `BASE_WIDTH` wide (up to `MAX_WIDTH` when a row needs it and the two shadow columns still fit), and as tall as its text needs (never taller than `body`).
pub(super) fn modal_area(body: Rect, picker: &Picker) -> Rect {
    let longest = (0..picker.len()).map(|i| picker.row_text(i).chars().count() + 2).max().unwrap_or(0);
    // The border text of step 2 (hint and efforts, a space on each side, the two corners) fits too, up to `MAX_WIDTH`.
    let tabs_hint = if picker.tabs.len() > 1 { TABS_HINT.chars().count() } else { 0 };
    let longest = longest.max(picker.models.as_ref().map_or(0, |m| widest_border(m) + tabs_hint + 4));
    // Keep the source status on one line when the terminal has room for it.
    let status = picker.models.as_ref().filter(|m| m.launch.is_none()).and_then(|m| m.note.as_ref());
    let longest = longest.max(status.map_or(0, |text| text.chars().count() + 2));
    // And the tab strip and the path of a launch choice, whole when they can be.
    let longest = if picker.tabs.is_empty() { longest } else { longest.max(picker.tab_strip().0.chars().count() + 2) };
    let longest = longest.max(picker.models.as_ref().map_or(0, |m| m.crumb.join(CRUMB).chars().count() + 2));
    // And the buttons of its filter in one line; past `MAX_WIDTH` they wrap.
    let longest = longest.max(picker.models.as_ref().and_then(|m| m.filter.as_ref()).map_or(0, |f| f.width() + 2));
    // And what its agent is for, in as few lines as it can.
    let longest = longest.max(if picker.purpose.is_empty() { 0 } else { PURPOSE_LABEL.chars().count() + picker.purpose.chars().count() + 2 });
    let base = body.width.min(BASE_WIDTH);
    let room = body.width.saturating_sub(4).max(base);
    let width = u16::try_from(longest).unwrap_or(MAX_WIDTH).clamp(base, MAX_WIDTH).min(room);
    let inner = usize::from(width.saturating_sub(2));
    // A reason too long for its row takes a line of its own under it.
    let hung = usize::from(picker.long_reason(inner).is_some());
    let height = u16::try_from(2 + picker.len() + picker.extra_lines(inner) + hung).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// The efforts of `name` as the border lists them: `esfuerzos low · medium`. Empty for AGY (each id already carries its level) and for a
/// model without any.
fn efforts_text(engine: &str, row: &ModelRow) -> String {
    if models::effort_is_in_model(engine) || row.efforts.is_empty() { String::new() } else { format!("esfuerzos {}", row.efforts.join(" · ")) }
}

/// The text of step 2's bottom border: the rows hidden above and below the window (only the parts that apply), the keys and the
/// efforts of the model under the cursor. The efforts come last: a narrow modal clips them first.
fn models_border(step: &ModelStep, top: usize, shown: usize, tabs: bool) -> String {
    let (above, below) = (top, step.visible().len().saturating_sub(top + shown));
    let mut parts: Vec<String> = Vec::new();
    if above > 0 {
        parts.push(format!("▲ {above} más"));
    }
    if below > 0 {
        parts.push(format!("▼ {below} más"));
    }
    let keys = if step.launch.is_some() {
        if step.rows.is_empty() { "Esc cancela" } else if step.more { LAUNCH_NEXT_HINT } else { "Enter elige · Esc cancela" }
    } else if let Some((kind, _)) = &step.list { kind.hint() }
    else if step.rows.is_empty() { "Esc vuelve" } else { MODELS_HINT };
    parts.push(if tabs { format!("{TABS_HINT}{keys}") } else { keys.to_owned() });
    if step.filter.is_some() {
        parts.push(GROUP_HINT.to_owned());
    }
    // The rows of the effort modal are the efforts themselves: there is no list to add.
    if let Some(row) = step.current().filter(|_| step.list.is_none() && step.launch.is_none()) {
        let efforts = efforts_text(step.engine, row);
        if !efforts.is_empty() {
            parts.push(efforts);
        }
    }
    if !step.rows.is_empty() {
        parts.push(SEARCH_HINT.to_owned());
    }
    parts.join(" · ")
}

/// The widest the border of step 2 gets for any cursor and window, so the modal does not change width while the cursor moves.
fn widest_border(step: &ModelStep) -> usize {
    let search = 3 + SEARCH_HINT.chars().count();
    if step.launch.is_some() {
        let group = if step.filter.is_some() { 3 + GROUP_HINT.chars().count() } else { 0 };
        return "Enter elige · Esc cancela".chars().count() + group + search;
    }
    if let Some((kind, _)) = &step.list {
        return kind.hint().chars().count().max(CHOICE_BACK_HINT.chars().count()) + search;
    }
    let efforts = step.rows.iter().map(|r| efforts_text(step.engine, r).chars().count()).max().unwrap_or(0);
    MODELS_HINT.chars().count() + search + if efforts > 0 { 3 + efforts } else { 0 }
}

/// The title of the modal's frame: the step 1 word, the name of the provider whose models step 2 lists, or the effort modal's own.
fn title(picker: &Picker) -> String {
    match picker.models.as_ref() {
        Some(step) => step.launch.as_ref().map(|(_, title)| title.clone()).or_else(|| step.list.as_ref().map(|(_, title)| title.clone())).unwrap_or_else(|| step.engine.to_owned()),
        None => TITLE.to_owned(),
    }
}

/// How many model rows fit inside the modal `area` (the notice and a launch choice's head lines, when there are any, keep
/// their lines); at least one.
fn capacity(picker: &Picker, area: Rect) -> usize {
    let hung = usize::from(hanging(picker, area).is_some());
    rows_room(picker, area).saturating_sub(hung).max(1)
}

/// The lines the modal `area` leaves for its rows, under its head lines and above its notice.
fn rows_room(picker: &Picker, area: Rect) -> usize {
    let inner = theme::block(TITLE).inner(area);
    let width = usize::from(inner.width);
    usize::from(inner.height).saturating_sub(picker.notice_lines(width).len() + head_in(picker, area).len())
}

/// The recommended row whose reason is drawn on a line of its own under it in the modal `area`: the reason does not fit
/// beside the row (`Picker::long_reason`) and every row the search leaves is on screen with a line to spare. In a list
/// that scrolls the reason stays on its row, cut: the window keeps one line per row.
fn hanging(picker: &Picker, area: Rect) -> Option<usize> {
    let width = usize::from(theme::block(TITLE).inner(area).width);
    let row = picker.long_reason(width)?;
    let shown = picker.models.as_ref()?.visible().len();
    (shown < rows_room(picker, area)).then_some(row)
}

/// The head lines that fit in the modal `area` beside its notice with one row still drawn under them: on a short screen the
/// rule before the rows goes first, then the warning from its end, then the path, then the buttons of the filter from
/// their last line (Tab still turns them on), then the rule under the tabs; the tabs and the search line stay. The row
/// under the cursor is never pushed out of sight.
fn head_in(picker: &Picker, area: Rect) -> Vec<Head> {
    let inner = theme::block(TITLE).inner(area);
    let width = usize::from(inner.width);
    let room = usize::from(inner.height).saturating_sub(picker.notice_lines(width).len() + 1);
    let mut head = picker.head_lines(width);
    let mut cut = false;
    while head.len() > room {
        let drop = head.iter().position(|h| *h == Head::Split)
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Warn(_))))
            .or_else(|| head.iter().position(|h| *h == Head::Crumb))
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Groups(_))))
            .or_else(|| head.iter().position(|h| *h == Head::Rule))
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Purpose(_))))
            .unwrap_or(0);
        cut |= matches!(head.remove(drop), Head::Purpose(_));
    }
    // What the agent is for, cut by the screen, says so on its last line left.
    if let Some(Head::Purpose(last)) = head.iter_mut().rfind(|h| matches!(h, Head::Purpose(_))).filter(|_| cut) {
        *last = purpose_cut(vec![std::mem::take(last)], true, width).remove(0);
    }
    head
}

/// First model row drawn when `cap` fit: the window moves only when the cursor leaves it, so moving back up does not shift the list.
fn window_top(step: &ModelStep, cap: usize) -> usize {
    let visible = step.visible();
    let at = visible.iter().position(|&i| i == step.cursor).unwrap_or(0);
    let top = step.top.get().min(visible.len().saturating_sub(cap));
    let top = if at < top { at } else if at >= top + cap { at + 1 - cap } else { top };
    step.top.set(top);
    top
}

/// The row of the open step under `at` (a click): step 1's rows start under the modal's top border; step 2's also hold the window
/// the last frame drew, so a click lands on the model that was shown there. `None` on the border, on the text under the rows
/// and past the last row.
pub(super) fn row_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> Option<usize> {
    let inner = theme::block(TITLE).inner(modal);
    if !inner.contains(at) {
        return None;
    }
    // The head lines of a launch choice sit above its rows and are not rows.
    let visual = usize::from(at.y - inner.y).checked_sub(head_in(picker, modal).len())?;
    match &picker.models {
        None => (visual < picker.rows.len()).then_some(visual),
        Some(step) => {
            let (cap, visible) = (capacity(picker, modal), step.visible());
            let top = step.top.get().min(visible.len().saturating_sub(cap));
            // The line a reason hangs on belongs to the row above it: a click there lands on that row.
            let hung = hanging(picker, modal).and_then(|row| visible.iter().position(|&i| i == row));
            let visual = visual - usize::from(hung.is_some_and(|at| visual > at));
            visible.get(top + visual).copied().filter(|_| visual < cap)
        }
    }
}

/// The button of the open launch choice's filter under `at` (a click), as `Picker::toggle_group` counts them (0:
/// «todas»). `None` anywhere else: on the word before the buttons, between two of them, on any other line of the modal.
pub(super) fn chip_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> Option<usize> {
    let inner = theme::block(TITLE).inner(modal);
    if !inner.contains(at) {
        return None;
    }
    let filter = picker.models.as_ref()?.filter.as_ref()?;
    // The head lines are drawn from the first line of the modal, in order.
    let Some(Head::Groups(line)) = head_in(picker, modal).get(usize::from(at.y - inner.y)).cloned() else { return None };
    let x = usize::from(at.x - inner.x);
    filter.chips(usize::from(inner.width)).iter().position(|chip| chip.line == line && (chip.start..chip.end).contains(&x))
}

/// One engine row as drawn (S19, S26): the text of `row_text` clipped to `width`, with the label (and its «(actual)» mark)
/// in the provider's brand colour and the availability in its own hue. The cursor row has the bright `❯`, is bold and
/// sits on the active background across the whole row (never REVERSED).
fn row_line(picker: &Picker, i: usize, width: usize) -> Line<'static> {
    let text = clip(&picker.row_text(i), width);
    let row = &picker.rows[i];
    let color = if row.label == "auto" { theme::NEUTRAL } else { theme::identity(row.label).color };
    let selected = i == picker.cursor;
    let mark = if picker.current.as_deref() == Some(row.label) { " (actual)".chars().count() } else { 0 };
    let label_end = 2 + row.label.chars().count() + mark;
    let chars: Vec<char> = text.chars().collect();
    let (gutter, rest) = chars.split_at(2.min(chars.len()));
    let (label, rest) = rest.split_at((label_end - 2).min(rest.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let word = match row.word.as_str() {
        AVAILABLE => theme::EMERALD,
        UNAVAILABLE => theme::RUBY,
        _ if selected => theme::TEXT,
        _ => theme::MUTED,
    };
    let line = Line::from(vec![
        Span::styled(gutter.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(label.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
        Span::styled(rest.iter().collect::<String>(), Style::new().fg(word)),
        Span::raw(" ".repeat(width.saturating_sub(chars.len()))),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// One model row of step 2: the display name in the provider's brand colour, the id and the marks after it, cut to `width` with the
/// same cursor styling as the engine rows. `hung`: the star and the reason of this recommended row are drawn under it
/// (`reason_line`), not on it.
fn model_line(picker: &Picker, step: &ModelStep, i: usize, width: usize, hung: bool) -> Line<'static> {
    let text = clip(&picker.row_said(i, !hung), width);
    let color = theme::identity(step.engine).color;
    let selected = i == step.cursor;
    let chars: Vec<char> = text.chars().collect();
    let (gutter, rest) = chars.split_at(2.min(chars.len()));
    let (name, rest) = rest.split_at(step.rows[i].display.chars().count().min(rest.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let mut spans = vec![
        Span::styled(gutter.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(name.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
    ];
    spans.extend(marked(&rest.iter().collect::<String>(), if selected { theme::TEXT } else { theme::MUTED }));
    spans.push(Span::raw(" ".repeat(width.saturating_sub(chars.len()))));
    let line = Line::from(spans);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// The rest of a model row in `base`, each of its `MARKS` in its own colour and bold (a mark the clip cut stays `base`),
/// and from the star of a recommended row to its end in the colour of what is recommended (the star bold).
fn marked(rest: &str, base: Color) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let (mut rest, best) = rest.split_at(rest.find(BEST).unwrap_or(rest.len()));
    while let Some((at, mark, color)) = MARKS.iter().filter_map(|(m, c)| rest.find(m).map(|at| (at, *m, *c))).min_by_key(|(at, ..)| *at) {
        if at > 0 {
            out.push(Span::styled(rest[..at].to_owned(), Style::new().fg(base)));
        }
        out.push(Span::styled(mark.to_owned(), Style::new().fg(color).add_modifier(Modifier::BOLD)));
        rest = &rest[at + mark.len()..];
    }
    if !rest.is_empty() {
        out.push(Span::styled(rest.to_owned(), Style::new().fg(base)));
    }
    if let Some(reason) = best.strip_prefix(BEST) {
        out.push(Span::styled(BEST, Style::new().fg(theme::EMERALD).add_modifier(Modifier::BOLD)));
        out.push(Span::styled(reason.to_owned(), Style::new().fg(theme::EMERALD)));
    }
    out
}

/// The star and the reason of a recommended row on a line of their own under it (`hanging`): under the row's name, in
/// the colour of what is recommended, cut to `width`; on the active background when its row is the one under the cursor.
fn reason_line(step: &ModelStep, selected: bool, width: usize) -> Line<'static> {
    let text = clip(&format!("  {BEST} {}", step.reason()), width);
    let pad = " ".repeat(width.saturating_sub(text.chars().count()));
    let mut spans = marked(&text, theme::EMERALD);
    spans.push(Span::raw(pad));
    let line = Line::from(spans);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// The path of a launch choice in one line of `width` cells: the agent bold in its brand colour, what was already chosen
/// in the bright ink, what this step chooses muted, cut at the right edge when it does not fit.
fn crumb_line(step: &ModelStep, width: usize) -> Line<'static> {
    let last = step.crumb.len().saturating_sub(1);
    let mut room = width;
    let mut out = Vec::new();
    for (i, part) in step.crumb.iter().enumerate() {
        let style = match i {
            0 => Style::new().fg(theme::identity(step.engine).color).add_modifier(Modifier::BOLD),
            i if i == last => Style::new().fg(theme::MUTED),
            _ => Style::new().fg(theme::TEXT),
        };
        for (text, style) in [(if i == 0 { "" } else { CRUMB }, Style::new().fg(theme::FAINT)), (part.as_str(), style)] {
            let text = clip(text, room);
            room -= text.chars().count();
            if !text.is_empty() { out.push(Span::styled(text, style)); }
        }
    }
    Line::from(out)
}

/// Line `line` of the buttons of a launch choice's filter, in `width` cells: the word they narrow by first, muted, then
/// the buttons. The one that is on is lit on its own colour (its provider's, else the agent's brand; «todas» on the
/// bright ink) and bracketed; the others are muted, a provider in its own colour, with the star of the one that holds
/// the recommended row in the colour of what is recommended. A button the line cannot hold whole is cut at the edge.
fn group_line(step: &ModelStep, filter: &Filter, line: usize, width: usize) -> Line<'static> {
    let brand = theme::identity(step.engine).color;
    let mut out = Vec::new();
    let mut at = 0;
    if line == 0 {
        let word = clip(filter.word, width);
        at = word.chars().count();
        out.push(Span::styled(word, Style::new().fg(theme::MUTED)));
    }
    for (chip, cell) in filter.chips(width).into_iter().enumerate().filter(|(_, cell)| cell.line == line) {
        if cell.start >= width {
            break;
        }
        out.push(Span::raw(" ".repeat(cell.start - at)));
        let text = clip(&cell.text, width - cell.start);
        at = cell.start + text.chars().count();
        let group = chip.checked_sub(1).and_then(|group| filter.groups.get(group));
        let tint = group.and_then(|group| group.tint);
        if filter.is_on(chip) {
            let lit = if chip == 0 { theme::TEXT } else { tint.unwrap_or(brand) };
            out.push(Span::styled(text, Style::new().fg(theme::SURFACE).bg(lit).add_modifier(Modifier::BOLD)));
            continue;
        }
        let ink = Style::new().fg(tint.unwrap_or(theme::MUTED));
        match text.split_once(STAR.trim_end()).filter(|_| group.is_some_and(|group| group.recommended)) {
            Some((before, after)) => {
                out.push(Span::styled(before.to_owned(), ink));
                out.push(Span::styled(STAR.trim_end(), Style::new().fg(theme::EMERALD).add_modifier(Modifier::BOLD)));
                out.push(Span::styled(after.to_owned(), ink));
            }
            None => out.push(Span::styled(text, ink)),
        }
    }
    Line::from(out)
}

/// The search line of a list being searched: what was typed, a caret, and how many rows it leaves of how many.
fn search_line(step: &ModelStep, width: usize) -> Line<'static> {
    let query = step.query.as_deref().unwrap_or_default();
    let count = format!("  · {} de {}", step.visible().len(), step.rows.len());
    let room = width.saturating_sub("Buscar: ▏".chars().count() + count.chars().count());
    // A query longer than the line keeps its end: what is being typed stays in sight.
    let shown: String = query.chars().skip(query.chars().count().saturating_sub(room)).collect();
    Line::from(vec![
        Span::styled("Buscar: ", Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(shown, Style::new().fg(theme::TEXT)),
        Span::styled("▏", Style::new().fg(theme::CYAN)),
        Span::styled(count, Style::new().fg(theme::MUTED)),
    ])
}

/// Dims what is under the modal (S26): every cell of `body` keeps its symbol and loses most of its colour, so the
/// floating window is the one bright thing on screen.
pub(super) fn dim_backdrop(buf: &mut Buffer, body: Rect) {
    let body = body.intersection(buf.area);
    for y in body.y..body.y + body.height {
        for x in body.x..body.x + body.width {
            let cell = &mut buf[(x, y)];
            cell.fg = theme::mix(cell.fg, theme::CANVAS, 0.62);
            cell.bg = theme::mix(cell.bg, theme::SHADOW, 0.5);
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}

/// The shadow the window casts on the backdrop: two columns to its right and one row under it, shifted like a light
/// from the upper left. Only cells inside `body` are touched.
pub(super) fn cast_shadow(buf: &mut Buffer, body: Rect, area: Rect) {
    let body = body.intersection(buf.area);
    let right = Rect::new(area.x + area.width, area.y + 1, 2, area.height);
    let under = Rect::new(area.x + 2, area.y + area.height, area.width.saturating_sub(2), 1);
    for part in [right, under] {
        let part = part.intersection(body);
        for y in part.y..part.y + part.height {
            for x in part.x..part.x + part.width {
                let cell = &mut buf[(x, y)];
                cell.fg = theme::mix(cell.fg, theme::SHADOW, 0.7);
                cell.bg = theme::SHADOW;
            }
        }
    }
}

/// The tab strip as one line of `inner` cells: the open agent lit on the halo's lavender, the others muted, clipped at
/// the right edge when they do not all fit.
fn tab_line(picker: &Picker, inner: usize) -> Line<'static> {
    let (text, spans) = picker.tab_strip();
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    for (i, (start, end)) in spans.into_iter().enumerate() {
        let (start, end) = (start.min(inner), end.min(inner));
        if at < start { out.push(Span::raw(chars[at..start].iter().collect::<String>())); }
        let style = if i == picker.tab { Style::new().fg(theme::SURFACE).bg(theme::LAVENDER).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme::MUTED) };
        if start < end { out.push(Span::styled(chars[start..end].iter().collect::<String>(), style)); }
        at = end;
    }
    Line::from(out)
}

/// Draws the modal inside `body` (the area between the HUD and the input row) as a floating window (S26): the backdrop
/// is dimmed, the window casts a shadow, wears the lavender halo and sits on the lifted surface colour. Outside the
/// returned area only colours change, never a symbol.
pub(super) fn render(frame: &mut Frame, body: Rect, picker: &Picker) {
    let area = modal_area(body, picker);
    let inner = usize::from(area.width.saturating_sub(2));
    let mut border = None;
    let mut lines: Vec<Line> = match &picker.models {
        Some(step) => {
            let top = window_top(step, capacity(picker, area));
            let visible = step.visible();
            let hung = hanging(picker, area);
            let shown: Vec<usize> = visible.iter().skip(top).take(capacity(picker, area)).copied().collect();
            let mut rows: Vec<Line> = shown.iter().flat_map(|&i| {
                let under = (hung == Some(i)).then(|| reason_line(step, i == step.cursor, inner));
                std::iter::once(model_line(picker, step, i, inner, hung == Some(i))).chain(under)
            }).collect();
            border = Some(models_border(step, top, shown.len(), picker.tabs.len() > 1));
            if visible.is_empty() && !step.rows.is_empty() {
                let query = step.query.as_deref().unwrap_or_default();
                rows.push(Line::styled(clip(&format!("  Sin coincidencias para «{query}»"), inner), Style::new().fg(theme::MUTED).add_modifier(Modifier::ITALIC)));
            }
            let head = head_in(picker, area).into_iter().map(|head| match head {
                Head::Purpose(l) => purpose_line(&l),
                Head::Tabs => tab_line(picker, inner),
                Head::Rule => Line::styled("─".repeat(inner), Style::new().fg(theme::MUTED)),
                Head::Split => Line::styled("─".repeat(inner), Style::new().fg(theme::FAINT)),
                Head::Warn(l) => Line::styled(l, Style::new().fg(theme::AMBER)),
                Head::Crumb => crumb_line(step, inner),
                Head::Groups(line) => step.filter.as_ref().map_or_else(Line::default, |filter| group_line(step, filter, line, inner)),
                Head::Search => search_line(step, inner),
            });
            head.chain(rows).collect()
        }
        None => {
            let mut lines: Vec<Line> = (0..picker.rows.len()).map(|i| row_line(picker, i, inner)).collect();
            lines.extend(wrap(&picker.selection(), inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::MUTED))));
            lines
        }
    };
    lines.extend(picker.notice_lines(inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::AMBER))));
    let mut block = theme::panel(&title(picker), theme::Halo::Lavender);
    if let Some(text) = border {
        block = block.title_bottom(Span::styled(format!(" {} ", clip(&text, inner.saturating_sub(2))), Style::new().fg(theme::AMBER)));
    } else if picker.chose {
        block = block.title_bottom(Span::styled(format!(" {CHOOSE_LATER} "), Style::new().fg(theme::AMBER)));
    }
    dim_backdrop(frame.buffer_mut(), body);
    cast_shadow(frame.buffer_mut(), body, area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}

#[cfg(test)]
mod registry_pins {
    use super::*;

    #[test]
    fn the_transport_note_of_every_row_is_what_it_was() {
        let notes = [("auto", ""), ("claude", "sesión CLI · "), ("openai", "sesión CLI · "), ("deepseek", ""), ("agy", ""), ("anthropic-api", "cobro por clave API · "), ("openai-api", "cobro por clave API · "), ("opencode", "sesión CLI · "), ("codex", ""), ("Claude", "")];
        let caps: Vec<EngineCapability> = notes.iter().map(|(engine, _)| EngineCapability { engine, supported: true, ready: Some(true), reason: None }).collect();
        let picker = Picker::new(&caps, None);
        for (i, (engine, note)) in notes.iter().enumerate() {
            let text = picker.row_text(i);
            assert!(text.ends_with(&format!("{engine}: {note}{AVAILABLE}")), "{text}");
        }
    }
}

/// What the provider picker says of an engine's state (`Disponible`, its reason, «Disponibilidad no comprobada.»): the
/// words the key selector shows beside each engine.
pub(super) fn state_word(c: &EngineCapability) -> String {
    row(c).word
}
