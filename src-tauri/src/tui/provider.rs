//! The `/model` picker (T8d, T9; S10, S17): two modal steps drawn by one `Picker`. Step 1 lists the engines the assistant knows
//! (`assistant::engine::capabilities`, the one fixed table) and moves a cursor over them; Enter on one that has
//! models closes it and opens step 2, which lists EVERY model of that engine (`assistant::models`, a static table: opening the picker
//! spawns no CLI). The picker never saves anything itself: the loop applies the choice through `Panel` and closes it.
//! A third mode (T6, S6) is the effort modal of a bare `/effort`: the same step machinery, frame and window over the levels of one model
//! (`Picker::for_efforts`), with its own title and keys; Esc closes it (there is no step 1 to go back to).
//! A fourth mode is the launch choice of a pending `start_agent` or `dispatch_mission` (`Picker::for_launch`): the family and
//! then the model of the program in two steps (`Families`: Claude's fable, opus, haiku and sonnet, Codex's astra, sol, terra
//! and luna, Antigravity's models without their level) or, for Gentle Shell, its provider, profile, model and effort in four
//! (`Flow`: only the profiles that use the provider chosen are listed), with what is recommended and what the request asked
//! for marked. The families come from the catalogue (`assistant::models::family`) and the providers from the models each
//! profile gives its roles (`GentleLaunchChoice::providers`): nothing is listed by hand or read from a profile's name. A
//! catalogue that names no family is listed whole in one step, and says so. The last row of a family's models and of a
//! provider's profiles goes back to the step before. It chooses nothing by itself either: Enter on its last step hands the
//! loop a `Launch`.
//!
//! The terminal has no providers and no Memory, so two facts are deliberately unknown here: DeepSeek's readiness
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «(actual)»).
//! With a chat the rows come from the passive probe (`assistant::availability`): opening the modal only stats files.
//!
//! Every list of models, profiles or efforts can be searched (`Picker::set_filter`, typed after `/`): only the rows whose
//! name matches, without minding case or accents, are drawn, moved over, clicked and chosen.
//!
//! A launch choice explains itself in two places and nowhere else. Above its rows, one line of path (`Head::Crumb`): the
//! agent, what was chosen in the steps already passed, and what this step chooses («Gentle Shell › Claude › perfil»). And
//! beside the recommended row, after a ★, what the recommendation is for in a few words (`LaunchSelection::brief`: «para
//! interfaz»), so the reason is always about the row it is written on; a modal too narrow to hold it there draws it on
//! a line of its own under that row.

use super::keys::Dir;
use super::theme;
use crate::assistant::engine::{capabilities, EngineCapability};
use super::tree::CURSOR;
use crate::assistant::models;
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

/// One model of step 2.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelRow {
    name: Cow<'static, str>,
    display: Cow<'static, str>,
    /// The first model of the table: what the provider uses when none is saved.
    default: bool,
    /// A launch choice: what AETHER recommends for the task (« (recomendado)»).
    recommended: bool,
    /// A launch choice: what follows the name in the muted ink (how many models a family holds, how many profiles use
    /// a provider). Empty for every other row.
    detail: Cow<'static, str>,
    /// A launch choice: the row's own colour instead of the step's brand (each provider wears its own).
    tint: Option<Color>,
    /// A launch choice: Enter on this row goes back to the step before instead of choosing.
    back: bool,
}

impl ModelRow {
    /// A row with nothing marked.
    fn plain(name: impl Into<Cow<'static, str>>, display: impl Into<Cow<'static, str>>) -> Self {
        Self { name: name.into(), display: display.into(), default: false, recommended: false, detail: Cow::Borrowed(""), tint: None, back: false }
    }

    /// The last row of a group's list: back to the step that chose the group.
    fn back(display: &'static str) -> Self {
        Self { tint: Some(theme::MUTED), back: true, ..Self::plain("", display) }
    }
}

/// `n` of something, as a row's detail: ` · 1 modelo`, ` · 3 modelos`.
fn counted(n: usize, one: &str, many: &str) -> String {
    format!(" · {n} {}", if n == 1 { one } else { many })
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
/// The most lines of warning a launch choice draws above its rows (its tab strip, its path and its rules are apart).
const HEAD_LINES: usize = 6;
/// What a list that can be searched adds last to its bottom border (a narrow modal clips it first).
const SEARCH_HINT: &str = "/ busca";
/// The marks of a row that wear their own colour: what the request asked for, what is saved. What is recommended is
/// marked with `BEST`, last on its row.
const MARKS: [(&str, Color); 2] = [(REQUESTED, theme::CYAN), (" (actual)", theme::GOLD)];
/// What marks the tab of the agent the router puts first for the task.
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
/// The rows that go back to the step before: the last one of a family's models and of a provider's profiles.
const OTHER_FAMILY: &str = "‹ otra familia";
const OTHER_PROVIDER: &str = "‹ otro proveedor";
/// The group of the models that name no family, last among the families of a catalogue that names some.
const NO_FAMILY: &str = "sin familia";
/// The group of the profiles none of whose models says a provider.
const NO_PROVIDER: &str = "sin proveedor identificado";
/// What a launch choice says under its models when its catalogue names no family at all: they are listed whole.
const NO_FAMILIES: &str = "El catálogo de este agente no trae familias: se listan todos sus modelos.";
/// The providers AETHER has an agent for, as `GentleLaunchChoice::providers` names them, with what the provider step
/// calls each; they are listed first and in this order. Any other provider keeps its own name, after them.
const PROVIDERS: [(&str, &str); 4] = [("claude", "Claude"), ("codex", "Codex"), ("agy", "Gemini (Antigravity)"), ("deepseek", "DeepSeek")];

/// What the provider step calls the provider `key` (the empty one: the profiles without an identified provider).
fn provider_label(key: &str) -> &str {
    if key.is_empty() { return NO_PROVIDER; }
    PROVIDERS.iter().find(|(k, _)| *k == key).map_or(key, |(_, label)| label)
}

/// A launch choice of a program whose catalogue names families (Claude Code, Codex, Antigravity): two steps of the same
/// modal, the family and then the models of that family alone, each with its recommended row and the row the request asked
/// for marked. The cursor starts on the family of the model the request asked for, else on the recommended one's, and
/// then on that model: Enter through the two launches exactly what the one list used to preselect.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Families {
    id: String,
    label: String,
    engine: &'static str,
    /// Each family with its models, in the catalogue's order; the models that name none go last, under the empty name.
    groups: Vec<(String, Vec<String>)>,
    /// What the request asked for and what is recommended for the task.
    preferred: Option<String>,
    recommended: Option<String>,
    /// Why what the request chose was dropped, above both steps.
    note: Option<String>,
    /// What the recommendation is for (`LaunchSelection::brief`), beside the recommended row of both steps.
    brief: String,
    /// Chosen in the step already passed.
    family: Option<String>,
}

impl Families {
    /// The models of a catalogue by family, each family where its first model is listed. `None` when no model names one
    /// (a program without a catalogue of its own, or models the table does not list): there is nothing to group.
    fn groups(engine: &str, models: &[String]) -> Option<Vec<(String, Vec<String>)>> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        let mut loose: Vec<String> = Vec::new();
        for model in models {
            let Some(family) = models::family(engine, model) else { loose.push(model.clone()); continue };
            match groups.iter_mut().find(|(name, _)| name == family) {
                Some((_, list)) => list.push(model.clone()),
                None => groups.push((family.to_owned(), vec![model.clone()])),
            }
        }
        if groups.is_empty() { return None; }
        if !loose.is_empty() { groups.push((String::new(), loose)); }
        Some(groups)
    }

    /// The family that holds `model`.
    fn family_of(&self, model: Option<&str>) -> Option<String> {
        let model = model?;
        self.groups.iter().find(|(_, list)| list.iter().any(|m| m == model)).map(|(family, _)| family.clone())
    }

    /// The step that is open, with its cursor on the preselected row.
    fn step(&self) -> ModelStep {
        let said = |family: &str| if family.is_empty() { NO_FAMILY.to_owned() } else { family.to_owned() };
        let (preferred, recommended) = (self.preferred.as_deref(), self.recommended.as_deref());
        // `passed`: what the steps already passed chose, for the path above the rows.
        let (n, title, rows, saved, wanted, passed): (u8, &str, Vec<ModelRow>, Option<String>, [Option<String>; 2], Vec<String>) = match &self.family {
            None => {
                let rows = self.groups.iter().map(|(family, list)| ModelRow {
                    recommended: recommended.is_some_and(|r| list.iter().any(|m| m == r)),
                    detail: counted(list.len(), "modelo", "modelos").into(),
                    ..ModelRow::plain(family.clone(), said(family))
                }).collect();
                let asked = self.family_of(preferred);
                (1, "Familia", rows, asked.clone(), [asked, self.family_of(recommended)], Vec::new())
            }
            Some(family) => {
                let list = self.groups.iter().find(|(name, _)| name == family).map_or(&[][..], |(_, list)| list.as_slice());
                let mut rows: Vec<ModelRow> = list.iter().map(|m| ModelRow { recommended: recommended == Some(m.as_str()), ..ModelRow::plain(m.clone(), m.clone()) }).collect();
                rows.push(ModelRow::back(OTHER_FAMILY));
                (2, "Modelo", rows, self.preferred.clone(), [self.preferred.clone(), self.recommended.clone()], vec![said(family)])
            }
        };
        let cursor = wanted.into_iter().flatten().find_map(|w| rows.iter().position(|r| !r.back && r.name == w)).unwrap_or(0);
        ModelStep {
            engine: self.engine, rows, saved, cursor, top: Cell::new(0), query: None, effort: None,
            launch: Some((self.id.clone(), format!("{title} de inicio · {} ({n}/2)", self.label))),
            note: self.note.clone(), crumb: crumb(&self.label, passed, title), why: self.brief.clone(), more: n < 2,
        }
    }
}

/// A Gentle Shell launch choice: four steps of the same modal (provider, profile, model, effort), each with its recommended
/// row and the row the request asked for marked. The profile step lists only the profiles that use the provider chosen
/// (`GentleLaunchChoice::providers`: what the models of their roles say, never their names); the profiles whose models say
/// none are one more group, «sin proveedor identificado». Without saved profiles there is no provider to choose and the
/// steps are the last three. The cursor of each step starts on what the request asked for, else on what the profile just
/// chosen brings (its orchestrator's model and thinking, when the request named no model), else on the recommended
/// value: Enter through the four launches exactly that.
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
    /// Chosen in the steps already passed: the provider (empty for the profiles without one; already chosen when there
    /// are no profiles), the profile (empty for none), then the model.
    provider: Option<String>,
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

    /// Every provider the saved profiles use, with how many profiles use it: the known ones first (`PROVIDERS`), then
    /// the others by name, then the group of the profiles without an identified provider (the empty name).
    fn providers(&self) -> Vec<(String, usize)> {
        let count = |provider: &str| (0..self.choice.profiles.len()).filter(|&i| self.uses(i, provider)).count();
        let mut others: Vec<&str> = self.choice.providers.iter().flatten().map(String::as_str).filter(|p| !p.is_empty() && PROVIDERS.iter().all(|(k, _)| k != p)).collect();
        others.sort_unstable();
        others.dedup();
        PROVIDERS.iter().map(|(key, _)| *key).chain(others).chain(std::iter::once(""))
            .map(|key| (key.to_owned(), count(key))).filter(|(_, n)| *n > 0).collect()
    }

    /// The provider profile `name` is first listed under: its orchestrator's (the empty one when its models say none).
    fn home(&self, name: Option<&str>) -> Option<String> {
        let i = self.choice.profiles.iter().position(|p| Some(p.name.as_str()) == name)?;
        Some(self.providers_of(i).first().cloned().unwrap_or_default())
    }

    /// How many steps the choice has: the provider is one of them only when there are profiles to list under it.
    fn steps(&self) -> u8 {
        if self.choice.profiles.is_empty() { 3 } else { 4 }
    }

    /// The step that is open, with its cursor on the preselected row.
    fn step(&self) -> ModelStep {
        use crate::terminal::gentle_profiles::canonical_model;
        let (asked, rec) = (&self.choice.asked, &self.choice.recommended);
        let row = |name: &str, display: String, recommended: bool| ModelRow { recommended, ..ModelRow::plain(name.to_owned(), display) };
        let said = |profile: &str| if profile.is_empty() { NO_PROFILE.to_owned() } else { profile.to_owned() };
        // `wanted`: the rows to start on, best first. `last`: with none of them listed the step starts on its last row
        // (the default effort) instead of its first. `passed`: what the steps already passed chose, for the path above
        // the rows. `why`: what the recommended row says after its star: the provider says which profile it is
        // recommended for, the profile what the recommendation is for; a model and an effort say nothing more.
        let (n, title, rows, saved, wanted, last, passed, why): (u8, &str, Vec<ModelRow>, Option<String>, [Option<String>; 3], bool, Vec<String>, String) = match (&self.provider, &self.profile, &self.model) {
            (None, ..) => {
                let (asked, recommended) = (self.home(asked.profile.as_deref()), self.home(rec.profile.as_deref()));
                let rows = self.providers().into_iter().map(|(key, n)| ModelRow {
                    recommended: recommended.as_deref() == Some(key.as_str()),
                    detail: counted(n, "perfil", "perfiles").into(),
                    tint: Some(if key.is_empty() { theme::NEUTRAL } else { theme::identity(&key).color }),
                    ..ModelRow::plain(key.clone(), provider_label(&key).to_owned())
                }).collect();
                (1, "Proveedor", rows, asked.clone(), [asked, recommended, None], false, Vec::new(), rec.profile.clone().unwrap_or_default())
            }
            (Some(provider), None, _) => {
                let mut rows: Vec<ModelRow> = self.choice.profiles.iter().enumerate().filter(|(i, _)| self.uses(*i, provider)).map(|(_, p)| {
                    let orchestrator: Vec<String> = [p.orchestrator_model.as_deref().map(canonical_model), p.orchestrator_thinking.clone()].into_iter().flatten().collect();
                    let display = std::iter::once(p.name.clone()).chain(orchestrator).collect::<Vec<_>>().join(" · ");
                    row(&p.name, display, rec.is_profile(&p.name))
                }).collect();
                rows.push(row("", NO_PROFILE.into(), false));
                // With profiles there was a provider step to go back to.
                let chosen = (self.steps() == 4).then(|| { rows.push(ModelRow::back(OTHER_PROVIDER)); provider_label(provider).to_owned() });
                (2, "Perfil", rows, asked.profile.clone(), [asked.profile.clone(), rec.profile.clone(), None], false, chosen.into_iter().collect(), self.brief.clone())
            }
            (_, Some(profile), None) => {
                let rows = self.models.iter().map(|m| row(m, m.clone(), rec.is_model(m))).collect();
                let orchestrator = self.profile_info().and_then(|p| p.orchestrator_model.as_deref().map(canonical_model));
                (3, "Modelo", rows, asked.model.clone(), [asked.model.clone(), orchestrator, rec.model.clone()], false, vec![said(profile)], String::new())
            }
            (_, Some(profile), Some(model)) => {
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
                (4, "Esfuerzo", rows, asked.effort.clone(), [asked.effort.clone(), thinking, rec.effort.clone()], true, vec![said(profile), model.clone()], String::new())
            }
        };
        // The empty name is a row of its own only among the providers (the profiles without one).
        let cursor = wanted.into_iter().flatten().filter(|w| n == 1 || !w.is_empty()).find_map(|w| rows.iter().position(|r| !r.back && r.name == w))
            .unwrap_or(if last { rows.len() - 1 } else { 0 });
        let (steps, n) = (self.steps(), n - (4 - self.steps()));
        ModelStep {
            engine: "gentle-shell", rows, saved, cursor, top: Cell::new(0), query: None, effort: None,
            launch: Some((self.id.clone(), format!("{title} de inicio · {} ({n}/{steps})", self.label))),
            note: self.note.clone(), crumb: crumb(&self.label, passed, title), why, more: n < steps,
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
    /// `Some` when this step is the effort modal (T6): its title. The rows are then the levels of one model (`name` is the level,
    /// or `default`), not models: the same frame, window, cursor and click mapping, with its own title, keys and row text.
    effort: Option<String>,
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
}

impl ModelStep {
    /// The rows the search leaves, in order: every row without a search (or with an empty one).
    fn visible(&self) -> Vec<usize> {
        let query = self.query.as_deref().map(super::radar::fold).filter(|q| !q.is_empty());
        let Some(query) = query else { return (0..self.rows.len()).collect() };
        (0..self.rows.len()).filter(|&i| super::radar::fold(&format!("{} {}", self.rows[i].display, self.rows[i].name)).contains(&query)).collect()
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
    /// `Some` while a Gentle Shell launch choice is open: `models` is then the step it is on.
    flow: Option<Flow>,
    /// `Some` while the launch choice of a program whose catalogue names families is open: `models` is then its step.
    families: Option<Families>,
    /// A launch choice with agent tabs: every agent offered for the task, in its chain's order, each its own choice of
    /// the same request; `tab` is the one open. Empty for every other picker and for a choice of one program alone.
    tabs: Vec<crate::aether::LaunchSelection>,
    tab: usize,
}

/// One line above the rows: a launch choice's agent tabs and the rule under them, a warning, its path, the rule before
/// its rows; and the search line of any list being searched.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Head {
    Tabs,
    Rule,
    Warn(String),
    /// The path of a launch choice of several steps (`ModelStep::crumb`).
    Crumb,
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
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false, notice: None, models: None, flow: None, families: None, tabs: Vec::new(), tab: 0 }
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
        let step = ModelStep { engine, rows, saved, cursor, top: Cell::new(0), query: None, effort: Some(title), launch: None, note: None, crumb: Vec::new(), why: String::new(), more: false };
        Some(Self::of_step(step, None))
    }

    /// The launch choice of a pending request: the family and the model of its program in two steps (`Families`) or, for
    /// Gentle Shell, the provider, the profile, the model and the effort in four (`Flow`). What the request asked for is
    /// marked « (solicitado)» and starts under the cursor.
    /// With agent tabs (`LaunchSelection::tabs`) it opens on the request's own agent, its tab among the others.
    pub(super) fn for_launch(mut view: crate::aether::LaunchSelection) -> Self {
        let tabs = std::mem::take(&mut view.tabs);
        let tab = tabs.iter().position(|t| t.program == view.program).unwrap_or(0);
        let mut picker = Self::launch_choice(view);
        picker.tabs = tabs;
        picker.tab = tab;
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
    fn launch_choice(view: crate::aether::LaunchSelection) -> Self {
        let label = crate::assistant::actions::launch::label(&view.program);
        if let Some(choice) = view.gentle {
            // Without profiles there is no provider to choose: the choice opens on its profile step («sin perfil»).
            let provider = choice.profiles.is_empty().then(String::new);
            let flow = Flow { id: view.id, label: label.to_owned(), models: view.models, choice, note: view.note, brief: view.brief, provider, profile: None, model: None };
            return Self { flow: Some(flow.clone()), ..Self::of_step(flow.step(), None) };
        }
        let engine = crate::assistant::actions::launch::engine_for(&view.program).unwrap_or("gentle-shell");
        if let Some(groups) = Families::groups(engine, &view.models) {
            let families = Families {
                id: view.id, label: label.to_owned(), engine, groups, preferred: view.preferred, recommended: view.recommended,
                note: view.note, brief: view.brief, family: None,
            };
            return Self { families: Some(families.clone()), ..Self::of_step(families.step(), None) };
        }
        let recommended = view.recommended.as_deref();
        let rows: Vec<_> = view.models.into_iter().map(|id| ModelRow { recommended: recommended == Some(id.as_str()), ..ModelRow::plain(id.clone(), id) }).collect();
        // What the request asked for, else the recommended model, else the first.
        let cursor = [view.preferred.as_deref(), recommended].into_iter().flatten().find_map(|p| rows.iter().position(|r| r.name == p)).unwrap_or(0);
        // A catalogue without families is listed whole, and says so: no family is made up for its models.
        let notice = if !view.catalog_available {
            "Catálogo no disponible para este agente."
        } else if rows.is_empty() {
            "No hay modelos disponibles para este agente."
        } else {
            NO_FAMILIES
        };
        let step = ModelStep { engine, rows, saved: view.preferred, cursor, top: Cell::new(0), query: None, effort: None,
            launch: Some((view.id, format!("Modelo de inicio · {label}"))), note: view.note, crumb: Vec::new(), why: view.brief, more: false };
        Self::of_step(step, Some(notice.to_owned()))
    }

    pub(super) fn launch_id(&self) -> Option<&str> {
        Some(&self.models.as_ref()?.launch.as_ref()?.0)
    }

    /// The model the launch choice stands on: the row under the cursor of its model step, the model already chosen once
    /// a Gentle Shell choice is past it, none before it (on a family, a provider or a profile, or on a row that goes back).
    #[cfg(test)]
    pub(super) fn launch_model(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        match (&self.flow, &self.families) {
            (Some(Flow { profile: None, .. }), _) | (_, Some(Families { family: None, .. })) => None,
            (Some(Flow { model: Some(model), .. }), _) => Some(model),
            _ => step.rows.get(step.cursor).filter(|row| !row.back).map(|row| row.name.as_ref()),
        }
    }

    /// Enter in a launch choice. On its last step: what to launch. On an earlier step (a family, or the provider, the
    /// profile and the model of a Gentle Shell choice): the row under the cursor is kept, the next step opens with its own
    /// preselection, and nothing is chosen yet. On the row that goes back: the step before opens again, on what was chosen
    /// in it, and nothing is chosen either.
    pub(super) fn launch_enter(&mut self) -> Option<Launch> {
        let program = self.launch_program().map(str::to_owned);
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        let row = step.current()?;
        let (name, back) = (row.name.to_string(), row.back);
        // What the step gone back to starts on: the group that was open.
        let mut left = None;
        let next = if let Some(families) = self.families.as_mut() {
            match &families.family {
                None => families.family = Some(name),
                Some(_) if back => left = families.family.take(),
                Some(_) => return Some(Launch { model: name, rest: None, program }),
            }
            families.step()
        } else if let Some(flow) = self.flow.as_mut() {
            match (&flow.provider, &flow.profile, &flow.model) {
                (None, ..) => flow.provider = Some(name),
                (Some(_), None, _) if back => left = flow.provider.take(),
                (Some(_), None, _) => flow.profile = Some(name),
                (_, Some(_), None) => flow.model = Some(name),
                (_, Some(profile), Some(model)) => return Some(Launch { model: model.clone(), rest: Some((name, profile.clone())), program }),
            }
            flow.step()
        } else {
            return Some(Launch { model: name, rest: None, program });
        };
        let at = left.and_then(|left| next.rows.iter().position(|r| r.name == left));
        self.models = Some(ModelStep { cursor: at.unwrap_or(next.cursor), ..next });
        self.notice = None;
        None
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
        self.models.as_ref().is_some_and(|m| m.visible().is_empty())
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
        self.families = None;
    }

    /// The engine under the cursor of step 1.
    pub(super) fn cursor_label(&self) -> Option<&'static str> {
        self.rows.get(self.cursor).map(|r| r.label)
    }

    /// Whether step 2 of the `/model` picker is open (the effort modal is not a step: Esc closes it).
    pub(super) fn in_models(&self) -> bool {
        self.models.as_ref().is_some_and(|m| m.effort.is_none() && m.launch.is_none())
    }

    /// The engine and the model under the cursor of step 2.
    pub(super) fn cursor_model(&self) -> Option<(&'static str, &str)> {
        let step = self.models.as_ref().filter(|m| m.effort.is_none() && m.launch.is_none())?;
        step.current().map(|m| (step.engine, m.name.as_ref()))
    }

    /// The level under the cursor of the effort modal (`default` for its last row); `None` in any other picker.
    pub(super) fn cursor_effort(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| m.effort.is_some())?;
        step.current().map(|m| m.name.as_ref())
    }

    /// Closes step 1 and opens step 2 for `engine`: every model of its table, the cursor on `saved` (else on the default).
    /// False, and nothing changes, for an engine without models (`auto`).
    pub(super) fn open_models(&mut self, engine: &'static str, saved: Option<&str>) -> bool {
        let rows: Vec<ModelRow> = models::models_for(engine).iter().enumerate().map(|(i, m)| ModelRow { default: i == 0, ..ModelRow::plain(m.name, m.display) }).collect();
        if rows.is_empty() {
            return false;
        }
        let saved = saved.filter(|s| rows.iter().any(|r| r.name == *s)).map(str::to_owned);
        let cursor = saved.as_deref().and_then(|s| rows.iter().position(|r| r.name == s)).unwrap_or(0);
        self.models = Some(ModelStep { engine, rows, saved, cursor, top: Cell::new(0), query: None, effort: None, launch: None, note: None, crumb: Vec::new(), why: String::new(), more: false });
        self.chose = false;
        self.notice = None;
        true
    }

    /// Esc in step 2: back to step 1 (cursor on the provider that was opened, nothing saved). False in step 1: the caller closes.
    pub(super) fn back(&mut self) -> bool {
        if self.models.as_ref().is_some_and(|m| m.effort.is_some() || m.launch.is_some()) {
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
        self.notice.as_deref().map(|n| wrap(n, width)).unwrap_or_default()
    }

    /// The recommended row of the open launch step whose reason does not fit beside it in `inner` cells. `None` when it
    /// fits, when nothing is recommended and when the search hides that row.
    fn long_reason(&self, inner: usize) -> Option<usize> {
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        step.visible().into_iter().find(|&i| step.rows[i].recommended).filter(|&i| self.row_text(i).chars().count() > inner)
    }

    /// The lines above the rows. A launch choice: its agent tabs and a rule (when it has tabs), why what the request chose
    /// was dropped (a warning of at most `HEAD_LINES` lines, so the rows always keep room), then its path in one line
    /// (a choice of several steps), and a rule before the rows. Any list being searched: its search line.
    fn head_lines(&self, width: usize) -> Vec<Head> {
        let Some(step) = self.models.as_ref() else { return Vec::new() };
        let search = step.query.is_some().then_some(Head::Search);
        if step.launch.is_none() {
            return search.into_iter().collect();
        }
        let tabs = (!self.tabs.is_empty()).then_some([Head::Tabs, Head::Rule]).into_iter().flatten();
        let note = step.note.iter().flat_map(|text| wrap(text, width)).map(Head::Warn).take(HEAD_LINES);
        let said: Vec<Head> = note.chain((!step.crumb.is_empty()).then_some(Head::Crumb)).collect();
        let split = (!said.is_empty()).then_some(Head::Split);
        tabs.chain(said).chain(split).chain(search).collect()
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
    /// choice: gutter, name, how many it holds, « (solicitado)» on what the request asked for and, last on the
    /// recommended row, the star and what it is recommended for.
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
                let mark = if !m.back && step.saved.as_deref() == Some(m.name.as_ref()) { REQUESTED } else { "" };
                let best = if m.recommended && reason { format!("{BEST} {}", step.reason()) } else { String::new() };
                return format!("{gutter}{}{}{mark}{best}", m.display, m.detail);
            }
            let mark = if step.saved.as_deref() == Some(m.name.as_ref()) { " (actual)" } else { "" };
            if step.effort.is_some() {
                let about = if m.name == DEFAULT_ROW { " (vuelve al predeterminado del modelo)" } else { "" };
                return format!("{gutter}{}{about}{default}{mark}", m.display);
            }
            return format!("{gutter}{} · {}{default}{mark}", m.display, m.name);
        }
        let r = &self.rows[i];
        let gutter = if i == self.cursor { CURSOR } else { "  " };
        let mark = if self.current.as_deref() == Some(r.label) { " (actual)" } else { "" };
        let transport = match r.label {
            "claude" | "openai" => "sesión CLI · ",
            "anthropic-api" | "openai-api" => "cobro por clave API · ",
            _ => "",
        };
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
    // And the tab strip and the path of a launch choice, whole when they can be.
    let longest = if picker.tabs.is_empty() { longest } else { longest.max(picker.tab_strip().0.chars().count() + 2) };
    let longest = longest.max(picker.models.as_ref().map_or(0, |m| m.crumb.join(CRUMB).chars().count() + 2));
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
fn efforts_text(engine: &str, name: &str) -> String {
    let levels = models::efforts_for(engine, name);
    if models::effort_is_in_model(engine) || levels.is_empty() { String::new() } else { format!("esfuerzos {}", levels.join(" · ")) }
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
    } else if step.effort.is_some() { EFFORT_HINT } else { MODELS_HINT };
    parts.push(if tabs { format!("{TABS_HINT}{keys}") } else { keys.to_owned() });
    // The rows of the effort modal are the efforts themselves: there is no list to add.
    if let Some(row) = step.current().filter(|_| step.effort.is_none() && step.launch.is_none()) {
        let efforts = efforts_text(step.engine, row.name.as_ref());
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
    if step.launch.is_some() { return "Enter elige · Esc cancela".chars().count() + search; }
    if step.effort.is_some() {
        return EFFORT_HINT.chars().count() + search;
    }
    let efforts = step.rows.iter().map(|r| efforts_text(step.engine, r.name.as_ref()).chars().count()).max().unwrap_or(0);
    MODELS_HINT.chars().count() + search + if efforts > 0 { 3 + efforts } else { 0 }
}

/// The title of the modal's frame: the step 1 word, the name of the provider whose models step 2 lists, or the effort modal's own.
fn title(picker: &Picker) -> String {
    match picker.models.as_ref() {
        Some(step) => step.launch.as_ref().map(|(_, title)| title.clone()).or_else(|| step.effort.clone()).unwrap_or_else(|| step.engine.to_owned()),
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
/// rule before the rows goes first, then the warning from its end, then the path, then the rule under the tabs; the tabs
/// and the search line stay. The row under the cursor is never pushed out of sight.
fn head_in(picker: &Picker, area: Rect) -> Vec<Head> {
    let inner = theme::block(TITLE).inner(area);
    let width = usize::from(inner.width);
    let room = usize::from(inner.height).saturating_sub(picker.notice_lines(width).len() + 1);
    let mut head = picker.head_lines(width);
    while head.len() > room {
        let drop = head.iter().position(|h| *h == Head::Split)
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Warn(_))))
            .or_else(|| head.iter().position(|h| *h == Head::Crumb))
            .or_else(|| head.iter().position(|h| *h == Head::Rule))
            .unwrap_or(0);
        head.remove(drop);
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
    let color = step.rows[i].tint.unwrap_or_else(|| theme::identity(step.engine).color);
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
fn dim_backdrop(buf: &mut Buffer, body: Rect) {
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
fn cast_shadow(buf: &mut Buffer, body: Rect, area: Rect) {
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
                Head::Tabs => tab_line(picker, inner),
                Head::Rule => Line::styled("─".repeat(inner), Style::new().fg(theme::MUTED)),
                Head::Split => Line::styled("─".repeat(inner), Style::new().fg(theme::FAINT)),
                Head::Warn(l) => Line::styled(l, Style::new().fg(theme::AMBER)),
                Head::Crumb => crumb_line(step, inner),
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
