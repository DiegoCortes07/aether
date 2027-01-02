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
//! On that step a launch mode, where supported, can be switched with M or a click without changing the model or effort.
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
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «✓ actual»).
//! With a chat the rows come from the passive probe (`assistant::availability`): opening the modal only stats files.
//!
//! Every list of models, profiles or efforts can be searched (`Picker::set_filter`, typed after `/`): only the rows whose
//! name matches, without minding case or accents, are drawn, moved over, clicked and chosen. The search and the buttons
//! of a launch choice narrow together.
//!
//! A launch choice explains itself in two places and nowhere else. Above its rows, one line of steps (`Head::Path`, a
//! choice of several): what was chosen in the ones passed, the one that is open and the ones to come («✓
//! opus-sonnet-deepseek › ● Modelo › ○ Esfuerzo»). And on the recommended row, after a ★, what the recommendation is for
//! in a few words (`LaunchSelection::brief`: «para interfaz»), so the reason is always about the row it is written on; a
//! modal too narrow to hold it there draws it on a line of its own under that row.
//!
//! Enter on its last step launches: nothing is asked after it, so the modal also says what that Enter settles
//! (`LaunchSelection::facts`) — what the agent is for, where it works, what goes with it, what else starts and the risks
//! of the task. On a screen too short for all of it nothing is settled: that Enter only chooses, and the chat asks for the
//! rest (`Picker::launch_accepts`). As it opens by itself, it takes no key until the user stops typing for the chat
//! (`Picker::takes_key`).
//!
//! A launch that the virtual machine can take too is asked first where the agent starts (`place`, `Picker::location_step`).
//! The pictures of the two places give way before anything the window says: a screen too short or too narrow for them
//! lists the same two rows plain. The window keeps its size and its place while the cursor moves between them.
//!
//! How a row looks, its columns, its marks, the keys of the border and the scroll bar are `select`'s, the same for every
//! list of the terminal. What is drawn line by line is decided once (`plan`), for the draw and for the clicks.

use super::commands::choices::Choice;
use super::keys::Dir;
use super::select::{self, Brand, Columns, Item};
use super::theme;
use crate::assistant::actions::launch::ULTRACODE;
use crate::assistant::engine::{capabilities, EngineCapability};
use crate::assistant::{discovery, models, registry, vision};
use aether_run::agent::LaunchMode;
use ratatui::buffer::Buffer;
use std::{borrow::Cow, cell::Cell, time::{Duration, Instant}};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

mod place;
#[cfg(test)]
mod tests;

pub(super) const SELECTION_UNKNOWN: &str = "Selección actual: no disponible en la terminal";
pub(super) const CHOOSE_LATER: &str = "Enter elige · /provider <motor>";
/// The keys of step 1, in its bottom border.
const PROVIDERS_HINT: &str = "Enter sigue · Esc cierra";
/// What the model step of a provider without a list says: how to name a model by hand.
const MANUAL: &str = "Enter activa el proveedor · /model <nombre> (sin verificar)";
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
pub(super) const MAX_WIDTH: u16 = 92;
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
    /// It is known not to see images (`assistant::vision`).
    blind: bool,
    /// A launch choice: what AETHER recommends for the task.
    recommended: bool,
    /// Its place among the best answers to the task, when it is another of them and not what is recommended of its agent.
    place: Option<usize>,
    /// The brand of what it stands for: the agent of a model (its provider when the id names one), the agent of a choice.
    icon: Option<Brand>,
    /// What is said of it after its name, a column each.
    cells: Vec<Vec<select::Ink>>,
    /// Its name is a path or a `provider/model`: what comes before the last part is quiet.
    path: bool,
    /// What marks a command's choice that Enter does not run (`choices::Then::mark`).
    then: &'static str,
    /// What Enter does with it, said under the rows while the cursor is on it.
    note: String,
}

/// A quiet column of a row.
fn quiet(text: impl Into<String>) -> Vec<select::Ink> {
    vec![(text.into(), theme::MUTED)]
}

/// The meter of level `i` of `levels`, from the least to the most, in the colour of the agent they are of (`brand`);
/// `none`, which is no effort at all, is an empty one.
fn level_meter<L: AsRef<str>>(i: usize, levels: &[L], brand: Brand) -> Vec<select::Ink> {
    let none = usize::from(levels.first().is_some_and(|first| first.as_ref() == "none"));
    select::meter(i + 1 - none, levels.len() - none, brand.1)
}

impl ModelRow {
    /// A row with nothing marked.
    fn plain(name: impl Into<Cow<'static, str>>, display: impl Into<Cow<'static, str>>) -> Self {
        Self { name: name.into(), display: display.into(), efforts: &[], default: false, blind: false, recommended: false, place: None, icon: None, cells: Vec::new(), path: false, then: "", note: String::new() }
    }

    /// What a search looks in: its name, its id and what is said of it.
    fn words(&self) -> String {
        let said = self.cells.iter().flatten().map(|(text, _)| text.as_str());
        [self.display.as_ref(), self.name.as_ref()].into_iter().chain(said).collect::<Vec<_>>().join(" ")
    }

    /// A model of `engine` in a launch choice of the agent `brand` is of: its name as `/model` says it and its id beside it.
    /// One the table does not list is named by its id.
    fn launched(engine: &str, brand: Brand, id: &str, recommended: bool) -> Self {
        let row = Self { recommended, icon: Some(model_brand(brand, id)), ..Self::plain(id.to_owned(), id.to_owned()) };
        match models::display_name(engine, id).filter(|display| *display != id) {
            Some(display) => Self { display: display.into(), cells: vec![quiet(id)], ..row },
            None => Self { path: id.contains('/'), ..row },
        }
    }
}

/// The brand a model of the agent `agent` is of wears: a `provider/model` the one of its provider, any other the agent's.
fn model_brand(agent: Brand, id: &str) -> Brand {
    id.split_once('/').map_or(agent, |(provider, _)| provider_brand(provider))
}

/// The brand of a provider as Gentle Shell names it (`claude-bridge`, `antigravity`…).
fn provider_brand(provider: &str) -> Brand {
    use crate::model::Agent;
    select::brand(match crate::pi_session::agent_for_provider(provider) {
        Some(Agent::Claude) => "claude",
        Some(Agent::Codex) => "codex",
        Some(Agent::Agy) => "agy",
        Some(Agent::Deepseek) => "deepseek",
        Some(Agent::Opencode) => "opencode",
        None => provider,
    })
}

/// What Enter on the last step of a launch picker hands the engine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Launch {
    pub(super) model: String,
    /// The effort and the profile chosen beside the model (a Gentle Shell launch; an empty one is "none"). `None`: only the
    /// model was chosen, and the rest stays as the request asked.
    pub(super) rest: Option<(String, String)>,
    /// The final state of the launch switch. None explicitly turns off any mode from the request.
    pub(super) mode: Option<LaunchMode>,
    /// The agent of the open tab, for a choice with agent tabs: it is what launches, whichever agent the request named.
    /// `None` without tabs: the request's own agent.
    pub(super) program: Option<String>,
    pub(super) location: Location,
}

impl Launch {
    pub(super) fn effort_profile(&self) -> (Option<&str>, Option<&str>) {
        self.rest.as_ref().map_or((None, None), |(effort, profile)| (Some(effort.as_str()), Some(profile.as_str())))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Location { #[default] Local, VirtualMachine }

/// The keys of a launch choice's step that another step, or a question in the chat, follows, in its bottom border (as wide
/// as the last step's).
const LAUNCH_NEXT_HINT: &str = "Enter sigue · Esc cancela";
/// The keys of its last step: that Enter starts the agent.
const LAUNCH_HINT: &str = "Enter lanza · Esc cancela";
/// The same for a task with a risk (`Head::Risk`), which that Enter authorizes too.
const LAUNCH_RISK_HINT: &str = "Enter autoriza y lanza · Esc cancela";
/// What the bottom border of a choice with agent tabs adds before its other keys.
const TABS_HINT: &str = "←/→ agente";
/// What heads the lines that say what the agent of a launch choice is for, and the most lines of them (a longer one
/// ends in «…» on its last line, as does one a short screen cuts: `purpose_cut`).
const PURPOSE_LABEL: &str = "Para qué: ";
const PURPOSE_LINES: usize = 10;
/// What heads the lines of what launching settles besides the choice: where the agent works, what goes with it, and every
/// launch that starts with this one. The most lines of the place and of each launch, which say first what counts; what goes
/// with the agent is several things in one text, and a cut would hide one of them.
const PLACE_LABEL: &str = "Dónde: ";
const ALSO_LABEL: &str = "Además: ";
const QUEUED_LABEL: &str = "También lanza: ";
const FACT_LINES: usize = 2;
/// What heads the risks of the task: every one is said whole, because Enter authorizes them.
const RISK_LABEL: &str = "Riesgo: ";
/// How long a launch choice that opened by itself takes no key, counted again from every character typed meanwhile
/// (`Picker::takes_key`): longer than the gap between two keys of someone who is typing.
#[cfg(test)]
const LAUNCH_SETTLE: Duration = Duration::from_millis(500);
#[cfg(not(test))]
const LAUNCH_SETTLE: Duration = Duration::from_millis(150);

/// `lines` of what the agent is for, the last one ending in «…» when `cut`: the reader sees the text goes on.
fn purpose_cut(mut lines: Vec<String>, cut: bool, width: usize) -> Vec<String> {
    if let Some(last) = lines.last_mut().filter(|_| cut) {
        *last = select::clip(&format!("{} …", last.trim_end()), width.max(1));
    }
    lines
}

/// The most lines of warning a launch choice draws above its rows (its tab strip, its path and its rules are apart).
const HEAD_LINES: usize = 6;
/// What a list that can be searched adds last to its bottom border (a narrow modal clips it first).
const SEARCH_HINT: &str = "/ busca";
/// What a launch choice with a filter adds to its bottom border, after its other keys.
const GROUP_HINT: &str = "Tab filtra";
/// The marks of a row: the value in use, what the request asked for, what its source starts with.
const ACTUAL: &str = "✓ actual";
const REQUESTED: &str = "✓ solicitado";
const BY_DEFAULT: &str = "predeterminado";
/// The mark of a model that does not see images: another one reads them for it (`/vision`).
const BLIND: &str = "sin visión";
/// What marks what is recommended: the row (with what it is recommended for after it, `ModelStep::why`), the button of a
/// filter that holds it, the tab of the agent the router puts first for the task.
const STAR: &str = "★ ";
/// What the efforts of the model under the cursor are said after.
const EFFORTS_LABEL: &str = "Esfuerzo  ";
/// The rows a list keeps in sight before it gives up its free lines, and before it gives up what is said above them.
const ROOMY: usize = 8;
const LEAST_ROWS: usize = 3;
/// The fewest cells a reason is worth cutting to; with less the star stays alone.
const REASON_LEAST: usize = 10;
/// The profile row that starts Gentle Shell with no profile, and the effort row that leaves the effort to the model.
const NO_PROFILE: &str = "sin perfil";
const DEFAULT_EFFORT: &str = "por defecto";
/// What the recommended row says when the step has no reason to give.
const RECOMMENDED: &str = "recomendado";
/// What joins the steps of a launch choice.
const PATH_JOIN: &str = " › ";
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

    /// What button `chip` says, a free cell at each side: «todas», or its group with the star when it holds the
    /// recommended row. The one that is on is told by its colours (`group_line`).
    fn cell(&self, chip: usize) -> String {
        let label = match chip.checked_sub(1).and_then(|group| self.groups.get(group)) {
            Some(group) if group.recommended => format!("{STAR}{}", group.label),
            Some(group) => group.label.clone(),
            None => self.all.to_owned(),
        };
        format!(" {label} ")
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
                tint: Some(select::brand(&key).1),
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
        let brand = select::brand("gentle-shell");
        let said = |profile: &str| if profile.is_empty() { NO_PROFILE.to_owned() } else { profile.to_owned() };
        // `wanted`: the rows to start on, best first. `last`: with none of them listed the step starts on its last row
        // (the default effort) instead of its first. `passed`: what the steps already passed chose, for the line of steps
        // above the rows. `why`: what the recommended row says after its star: the profile says what the recommendation is
        // for; a model and an effort say nothing more.
        let (n, title, rows, saved, wanted, last, passed, why): (u8, &str, Vec<ModelRow>, Option<String>, [Option<String>; 3], bool, Vec<String>, String) = match (&self.profile, &self.model) {
            (None, _) => {
                let mut rows: Vec<ModelRow> = self.choice.profiles.iter().map(|p| {
                    let orchestrator = p.orchestrator_model.as_deref().map(canonical_model);
                    ModelRow {
                        recommended: rec.is_profile(&p.name),
                        icon: orchestrator.as_deref().and_then(|model| model.split_once('/')).map(|(provider, _)| provider_brand(provider)),
                        cells: vec![quiet(orchestrator.unwrap_or_default()), quiet(p.orchestrator_thinking.clone().unwrap_or_default())],
                        ..ModelRow::plain(p.name.clone(), p.name.clone())
                    }
                }).collect();
                rows.push(ModelRow::plain("", NO_PROFILE));
                (1, "Perfil", rows, asked.profile.clone(), [asked.profile.clone(), rec.profile.clone(), None], false, Vec::new(), self.brief.clone())
            }
            (Some(profile), None) => {
                let rows = self.models.iter().map(|m| ModelRow::launched("gentle-shell", brand, m, rec.is_model(m))).collect();
                let orchestrator = self.profile_info().and_then(|p| p.orchestrator_model.as_deref().map(canonical_model));
                (2, "Modelo", rows, asked.model.clone(), [asked.model.clone(), orchestrator, rec.model.clone()], false, vec![said(profile)], String::new())
            }
            (Some(profile), Some(model)) => {
                let levels = self.models.iter().position(|m| m == model).and_then(|i| self.choice.efforts.get(i)).cloned().unwrap_or_default();
                let mut rows: Vec<ModelRow> = levels.iter().enumerate().map(|(i, l)| ModelRow { recommended: rec.is_effort(l), cells: vec![level_meter(i, &levels, brand)], ..ModelRow::plain(l.clone(), l.clone()) }).collect();
                // With a profile and no effort the host starts with the profile's thinking: the row says so.
                let own = self.profile_info().and_then(|p| p.orchestrator_thinking.as_deref()).map(|thinking| quiet(format!("el del perfil: {thinking}")));
                rows.push(ModelRow { cells: own.into_iter().collect(), ..ModelRow::plain("", DEFAULT_EFFORT) });
                // The profile's thinking goes with its orchestrator: a model the request named keeps the recommended effort.
                let thinking = self.profile_info().filter(|_| asked.model.is_none()).and_then(|p| p.orchestrator_thinking.clone());
                (3, "Esfuerzo", rows, asked.effort.clone(), [asked.effort.clone(), thinking, rec.effort.clone()], true, vec![said(profile), model.clone()], String::new())
            }
        };
        // The empty name («sin perfil», the default effort) is never what a step starts on because it was asked for.
        let cursor = wanted.into_iter().flatten().filter(|w| !w.is_empty()).find_map(|w| rows.iter().position(|r| r.name == w))
            .unwrap_or(if last { rows.len() - 1 } else { 0 });
        ModelStep {
            engine: "gentle-shell", brand: Some(brand), rows, saved, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((self.id.clone(), format!("{title} de inicio · {} ({n}/{STEPS})", self.label))),
            note: self.note.clone(), path: path(passed, &["Perfil", "Modelo", "Esfuerzo"]), why, more: n < STEPS,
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
    brand: Brand,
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
        // The launch catalog includes Claude's ultracode flag. It gets its own switch beside the real levels.
        let scale: Vec<&str> = levels.iter().map(String::as_str).filter(|l| self.engine != "claude" || *l != ULTRACODE).collect();
        let mut rows: Vec<ModelRow> = scale.iter().enumerate().map(|(i, l)| {
            ModelRow { cells: vec![level_meter(i, &scale, self.brand)], ..ModelRow::plain(l.to_string(), l.to_string()) }
        }).collect();
        // No effort: the agent starts with the model's own default, which the row names when the catalog says it.
        let own = models::default_effort(self.engine, model).map(|own| quiet(format!("el del modelo: {own}")));
        rows.push(ModelRow { cells: own.into_iter().collect(), ..ModelRow::plain("", DEFAULT_EFFORT) });
        let asked = self.asked.clone().filter(|a| scale.contains(&a.as_str()));
        let cursor = asked.as_deref().and_then(|a| rows.iter().position(|r| r.name == a)).unwrap_or(rows.len() - 1);
        ModelStep {
            engine: self.engine, brand: Some(self.brand), rows, saved: asked, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((self.id.clone(), format!("Esfuerzo de inicio · {} (2/2)", self.label))),
            note: self.note.clone(), path: path(vec![models::display_name(self.engine, model).unwrap_or(model).to_owned()], &EFFORT_STEPS), why: String::new(), more: false, filter: None,
        }
    }
}

/// The steps of a launch choice whose catalog confirms efforts.
const EFFORT_STEPS: [&str; 2] = ["Modelo", "Esfuerzo"];

/// Where a step of a launch choice stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Passed,
    Open,
    Ahead,
}

/// The steps of a launch choice: what the ones already passed chose, then the one that is open and the ones to come, by
/// what they choose (`steps`, every one in order).
fn path(passed: Vec<String>, steps: &[&str]) -> Vec<(Stage, String)> {
    let ahead = steps.iter().skip(passed.len()).enumerate().map(|(i, step)| (if i == 0 { Stage::Open } else { Stage::Ahead }, (*step).to_owned()));
    let mut path: Vec<(Stage, String)> = passed.into_iter().map(|chosen| (Stage::Passed, chosen)).collect();
    path.extend(ahead);
    path
}

/// Step 2: the models of one engine, its saved model (the «✓ actual» one) and where the cursor and the visible window are.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelStep {
    engine: &'static str,
    /// The agent the window is about: its frame, the cursor's mark, the open step and the buttons wear its colour. `None`
    /// for a command's choices, which are about none or mix several.
    brand: Option<Brand>,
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
    /// A launch choice of several steps: what was already chosen, the step that is open and the ones to come, drawn in one
    /// line above the rows. Empty for every other list.
    path: Vec<(Stage, String)>,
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
            .filter(|&i| query.as_ref().is_none_or(|q| super::radar::fold(&self.rows[i].words()).contains(q.as_str())))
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
    /// Each tab gets the mode from its own request. Only the open step's supported mode can reach the launch.
    mode: Option<LaunchMode>,
    swarm_available: bool,
    /// Before the model picker: the explicit choice between this PC and the prepared VM. Both follow the same
    /// model, effort and profile selection steps once the location is chosen.
    location_step: bool,
    chosen_location: Location,
    after_location: Option<ModelStep>,
    /// The program of the agent that step is about: who is in the picture of the place chosen.
    guest: String,
    cloud_available: bool,
    cloud_note: Option<String>,
    /// A launch choice with agent tabs: every agent offered for the task, in its chain's order, each its own choice of
    /// the same request; `tab` is the one open. Empty for every other picker and for a choice of one program alone.
    tabs: Vec<crate::aether::LaunchSelection>,
    /// VM-only profile choices; never mixed into the host-local ranked tabs.
    cloud_tabs: Vec<crate::aether::LaunchSelection>,
    tab: usize,
    /// What the agent of a launch choice is for (`LaunchSelection::task`), said above its rows.
    purpose: String,
    /// What else launching settles, said after it: the same on every tab, but for the queued launches that follow the
    /// choice of one agent.
    facts: crate::aether::LaunchFacts,
    /// The last frame said everything that launching settles (`launch_accepts`).
    told: Cell<bool>,
    /// A launch choice that opened by itself: when it starts taking keys (`takes_key`).
    settles: Option<Instant>,
    /// The levels of a command's choices, the open one last; empty for every other picker.
    choices: Vec<Level>,
    /// The command whose choices are open; empty for every other picker.
    command: String,
}

/// One line above the rows: what a launch choice is for, its agent tabs and the rule under them, a warning, its steps, the
/// buttons of its filter; the search line of any list being searched; and the free lines between them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Head {
    /// A free line.
    Gap,
    /// A line of what the agent of a launch choice is for (`Picker::purpose`).
    Purpose(String),
    /// A line of what else launching settles (`Picker::facts`).
    Fact(String),
    /// A line of the risks that launching authorizes.
    Risk(String),
    Tabs,
    Rule,
    Warn(String),
    /// The steps of a launch choice of several (`ModelStep::path`).
    Path,
    /// This line of the buttons of a launch choice's filter (`Filter::chips`).
    Groups(usize),
    Mode(LaunchMode),
    Search,
}

/// One line under the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Foot {
    /// A free line.
    Gap,
    /// What Enter does with the row under the cursor (`ModelRow::note`).
    Note,
    /// The efforts of the model under the cursor.
    Efforts,
    /// Where the list comes from, or that the selection is unknown: good to know, nothing to do.
    Quiet(String),
    /// What to do in a list with nothing to choose.
    Plain(String),
    /// What the last Enter answered, or why there is nothing to choose.
    Loud(String),
}

impl Default for Picker {
    /// The terminal's picker: readiness unchecked, selection unknown.
    fn default() -> Self {
        Self::new(&capabilities(None), None)
    }
}

impl Picker {
    pub(super) fn new(caps: &[EngineCapability], current: Option<&str>) -> Self {
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false, notice: None, models: None, model_watch: discovery::Watch::default(), flow: None, effort_choice: None, mode: None, swarm_available: false, location_step: false, chosen_location: Location::Local, after_location: None, guest: String::new(), cloud_available: false, cloud_note: None, tabs: Vec::new(), cloud_tabs: Vec::new(), tab: 0, purpose: String::new(), facts: Default::default(), told: Cell::new(false), settles: None, choices: Vec::new(), command: String::new() }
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
        let brand = select::brand(engine);
        let default = default.filter(|_| !in_model);
        let mut rows: Vec<ModelRow> = levels.iter().enumerate().map(|(i, l)| ModelRow { default: default == Some(*l), cells: vec![level_meter(i, levels, brand)], ..ModelRow::plain(*l, *l) }).collect();
        if !in_model {
            rows.push(ModelRow { cells: vec![quiet("vuelve al predeterminado del modelo")], ..ModelRow::plain(DEFAULT_ROW, DEFAULT_ROW) });
        }
        let saved = current.filter(|c| levels.contains(c)).map(str::to_owned);
        let cursor = saved.as_deref().or(default).and_then(|l| rows.iter().position(|r| r.name == l)).unwrap_or(0);
        let step = ModelStep { engine, brand: Some(brand), rows, saved, cursor, top: Cell::new(0), query: None, list: Some((ListKind::Effort, title)), launch: None, note: None, path: Vec::new(), why: String::new(), more: false, filter: None };
        Some(Self::of_step(step, None))
    }

    /// The launch choice of a pending request: the model of its program in one step, with the families of its catalogue
    /// as an optional filter, or, for Gentle Shell, the profile, the model and the effort in three (`Flow`), with the
    /// providers as the filter of the profiles. What the request asked for is marked «✓ solicitado» and starts under
    /// the cursor.
    /// With agent tabs (`LaunchSelection::tabs`) it opens on the request's own agent, its tab among the others.
    pub(super) fn for_launch(mut view: crate::aether::LaunchSelection) -> Self {
        let tabs = std::mem::take(&mut view.tabs);
        let cloud_tabs = std::mem::take(&mut view.cloud_tabs);
        let tab = tabs.iter().position(|t| t.program == view.program).unwrap_or(0);
        let purpose = view.task.clone();
        let mut facts = std::mem::take(&mut view.facts);
        // Without tabs the agent is the request's own: a queued launch that follows another one's choice does not start.
        if tabs.is_empty() { facts.queued.retain(|queued| queued.follows.as_deref().is_none_or(|program| program == view.program)); }
        let mut picker = Self::launch_choice(view);
        picker.tabs = tabs;
        picker.cloud_tabs = cloud_tabs;
        picker.tab = tab;
        picker.purpose = purpose;
        picker.facts = facts;
        if !picker.facts.queued.is_empty() || !picker.facts.danger.is_empty() {
            picker.cloud_available = false;
            picker.cloud_note = Some(if !picker.facts.queued.is_empty() {
                "La máquina virtual no se ofrece si esta elección también lanza encargos en cola.".into()
            } else {
                "La máquina virtual no se ofrece para encargos que requieren esta confirmación de riesgo.".into()
            });
            picker.use_local_model_step();
        }
        picker
    }

    /// Existing picker tests concerned with local model selection answer the new, default-local location first.
    #[cfg(test)]
    pub(super) fn for_local_launch(view: crate::aether::LaunchSelection) -> Self {
        let mut picker = Self::for_launch(view);
        if picker.location_step { let _ = picker.launch_enter(); }
        picker
    }

    /// Local-only requests keep the original one-step model picker; the location step exists only when VM is eligible.
    fn use_local_model_step(&mut self) {
        if self.location_step {
            self.models = self.after_location.take();
            self.location_step = false;
        }
        if let (Some(step), Some(reason)) = (self.models.as_mut(), self.cloud_note.clone()) {
            step.note = Some(match step.note.take() {
                Some(note) if !note.is_empty() => format!("{note} · {reason}"),
                _ => reason,
            });
        }
    }

    /// This launch choice opened by itself `now`, maybe while the user was typing in the chat: see `takes_key`.
    pub(super) fn settle(&mut self, now: Instant) { self.settles = Some(now + LAUNCH_SETTLE); }

    /// Whether a key pressed `now` is for this launch choice. Not until it has been open for `LAUNCH_SETTLE`, nor while the
    /// user goes on typing (`typed`: the key is a character) what was for the chat: such a key neither moves the choice nor
    /// closes it, and an Enter launches nothing.
    pub(super) fn takes_key(&mut self, typed: bool, now: Instant) -> bool {
        if self.settles.is_none_or(|settles| now >= settles) {
            self.settles = None;
            return true;
        }
        if typed { self.settle(now); }
        false
    }

    /// The risks of the task that launching from here authorizes. `None` when the last frame had no room for everything that
    /// launching settles: what else starts or goes with the agent was not said, so the choice is only a choice and the chat
    /// asks for the rest.
    pub(super) fn launch_accepts(&self) -> Option<&[String]> {
        (!self.location_step && self.chosen_location == Location::Local && self.told.get()).then_some(self.facts.danger.as_slice())
    }

    /// The VM picker can authorize the displayed task, never an additional risk or decision.
    pub(super) fn cloud_launch_shown(&self) -> bool {
        self.chosen_location == Location::VirtualMachine && !self.location_step && self.told.get()
            && !self.facts.asks && self.facts.danger.is_empty()
    }

    pub(super) fn in_location_step(&self) -> bool { self.location_step }

    pub(super) fn chosen_location(&self) -> Location { self.chosen_location }

    /// Draws this picker on a screen of its own, as the loop does before it waits for a key: what Enter settles is what the
    /// last frame said.
    #[cfg(test)]
    pub(super) fn show(&self, w: u16, h: u16) {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| render(frame, Rect::new(0, 0, w, h), self)).unwrap();
    }

    /// ←/→ in a launch choice with agent tabs: the next (`forward`) or previous agent's choice opens from its first step,
    /// wrapping around; what was picked on the tab left is not kept, but for the place, which is of the launch and not of
    /// its agent. False, and nothing changes, with nothing to move to.
    pub(super) fn switch_tab(&mut self, forward: bool) -> bool {
        let len = self.tabs.len();
        if len < 2 || self.launch_id().is_none() { return false; }
        let tab = if forward { (self.tab + 1) % len } else { (self.tab + len - 1) % len };
        let choosing_location = self.location_step;
        let chosen_location = self.chosen_location;
        let location_was_available = self.cloud_available;
        let tabs = std::mem::take(&mut self.tabs);
        let mut next = Self::launch_choice(tabs[tab].clone());
        if !self.facts.queued.is_empty() || !self.facts.danger.is_empty() {
            next.cloud_available = false;
            next.cloud_note = Some(if !self.facts.queued.is_empty() {
                "La máquina virtual no se ofrece si esta elección también lanza encargos en cola.".into()
            } else {
                "La máquina virtual no se ofrece para encargos que requieren esta confirmación de riesgo.".into()
            });
            next.use_local_model_step();
        }
        if !choosing_location && location_was_available && next.cloud_available {
            next.chosen_location = chosen_location;
            next.location_step = false;
            next.models = next.after_location.take();
            next.notice = None;
        }
        if choosing_location && next.location_step {
            if let (Some(step), Some(left)) = (next.models.as_mut(), self.models.as_ref()) { step.cursor = left.cursor; }
        }
        next.purpose = std::mem::take(&mut self.purpose);
        next.facts = std::mem::take(&mut self.facts);
        next.settles = self.settles;
        next.cloud_tabs = std::mem::take(&mut self.cloud_tabs);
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
        let id = view.id.clone();
        if let Some(catalog) = view.catalog_note.take() {
            view.note = Some(match view.note {
                Some(note) => format!("{note} · {catalog}"),
                None => catalog,
            });
        }
        let label = crate::assistant::actions::launch::label(&view.program);
        if let Some(choice) = view.gentle {
            let flow = Flow { id: view.id, label: label.to_owned(), models: view.models, choice, note: view.note, brief: view.brief, profile: None, model: None };
            return Self::with_location(Self { cloud_available: view.cloud_available, cloud_note: view.cloud_note, flow: Some(flow.clone()), ..Self::of_step(flow.step(), None) }, id, &view.program);
        }
        let engine = crate::assistant::actions::launch::engine_for(&view.program).unwrap_or("gentle-shell");
        let brand = select::brand(&view.program);
        let chooses_effort = view.chooses_effort();
        let mode = if engine == "claude" && view.effort.as_deref() == Some(ULTRACODE) {
            Some(LaunchMode::Ultracode)
        } else { view.mode };
        let recommended = view.recommended.as_deref();
        // The whole catalogue is always listed; its families only filter it, and no family is made up for its models.
        let opencode = view.program == crate::terminal::protocol::PROGRAM_OPENCODE;
        let mut models = view.models;
        let has_models = !models.is_empty();
        if opencode || view.cloud_default {
            models.insert(0, String::new());
            // EffortChoice indexes levels by the displayed model row, including the default.
            view.efforts.insert(0, Vec::new());
        }
        let filter = Filter::families(engine, &models, recommended);
        let rows: Vec<_> = models.into_iter().map(|id| {
            if view.cloud_default && id.is_empty() { return ModelRow::plain("", "Usar configuración de la VM"); }
            if opencode && id.is_empty() { return ModelRow::plain("", "Sin elegir modelo"); }
            let place = view.places.iter().find(|(model, _)| *model == id).map(|(_, place)| *place);
            ModelRow { place, ..ModelRow::launched(engine, brand, &id, recommended == Some(id.as_str())) }
        }).collect();
        // Keep "Sin elegir modelo" available, but start on a valid recommendation when one exists.
        let cursor = [view.preferred.as_deref(), recommended].into_iter().flatten().find_map(|p| rows.iter().position(|r| r.name == p)).unwrap_or(0);
        let notice = if view.cloud_default {
            None
        } else if !view.catalog_available {
            Some("Catálogo no disponible para este agente.")
        } else if !has_models {
            Some("No hay modelos disponibles para este agente.")
        } else {
            None
        };
        // A catalog that confirms efforts: the effort of the model chosen is the second step.
        let effort_choice = chooses_effort.then(|| EffortChoice {
            id: view.id.clone(), label: label.to_owned(), engine, brand, models: rows.iter().map(|r| r.name.to_string()).collect(),
            efforts: view.efforts, asked: view.effort, note: view.note.clone(), model: None,
        });
        let title = if effort_choice.is_some() { format!("Modelo de inicio · {label} (1/2)") } else { format!("Modelo de inicio · {label}") };
        let step = ModelStep { engine, brand: Some(brand), rows, saved: view.preferred, cursor, top: Cell::new(0), query: None, list: None,
            launch: Some((view.id, title)), note: view.note, path: if effort_choice.is_some() { path(Vec::new(), &EFFORT_STEPS) } else { Vec::new() },
            why: view.brief, more: effort_choice.is_some(), filter };
        Self::with_location(Self { cloud_available: view.cloud_available, cloud_note: view.cloud_note, effort_choice, mode,
            swarm_available: view.swarm_available, ..Self::of_step(step, notice.map(str::to_owned)) }, id, &view.program)
    }

    /// Asks first where the agent of `program` starts, when the virtual machine can take the launch.
    fn with_location(mut picker: Self, id: String, program: &str) -> Self {
        if !picker.cloud_available {
            picker.use_local_model_step();
            return picker;
        }
        picker.location_step = true;
        picker.after_location = picker.models.take();
        picker.guest = program.to_owned();
        picker.models = Some(ModelStep {
            engine: "gentle-shell", brand: Some(select::brand(program)),
            rows: place::PLACES.iter().map(|place| ModelRow { cells: vec![quiet(place.short)], ..ModelRow::plain(place.key, place.name) }).collect(),
            saved: None, cursor: 0, top: Cell::new(0), query: None,
            list: None, launch: Some((id, format!("Lugar de inicio · {}", crate::assistant::actions::launch::label(program)))), note: None,
            path: Vec::new(), why: String::new(), more: false, filter: None,
        });
        picker
    }

    /// The place under the cursor, while where the agent starts is being chosen.
    fn place(&self) -> Option<&'static place::Place> {
        let step = self.models.as_ref().filter(|_| self.location_step)?;
        place::PLACES.get(step.cursor)
    }

    /// Where the agent works when it starts in `place`.
    fn works_in<'a>(&'a self, place: &'a place::Place) -> &'a str {
        place.works.unwrap_or(&self.facts.place)
    }

    pub(super) fn launch_id(&self) -> Option<&str> {
        Some(&self.models.as_ref()?.launch.as_ref()?.0)
    }

    /// Swarm belongs to the AGY task, ultracode to the capabilities of the chosen Claude model.
    fn offered_mode(&self) -> Option<LaunchMode> {
        let step = self.models.as_ref()?;
        if self.location_step || step.launch.is_none() || step.rows.is_empty() { return None; }
        match step.engine {
            "agy" if self.swarm_available && self.last_step(step) => Some(LaunchMode::Swarm),
            "claude" => {
                let choice = self.effort_choice.as_ref()?;
                choice.levels(choice.model.as_deref()?).iter().any(|l| l == ULTRACODE).then_some(LaunchMode::Ultracode)
            }
            _ => None,
        }
    }

    pub(super) fn toggle_mode(&mut self) -> bool {
        let Some(mode) = self.offered_mode() else { return false };
        self.mode = (self.mode != Some(mode)).then_some(mode);
        self.told.set(false);
        true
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
        if self.location_step {
            self.chosen_location = if name == place::VM { Location::VirtualMachine } else { Location::Local };
            self.location_step = false;
            if self.chosen_location == Location::VirtualMachine { self.told.set(false); }
            if self.chosen_location == Location::VirtualMachine && !self.cloud_tabs.is_empty() {
                let tabs = std::mem::take(&mut self.cloud_tabs);
                let tab = tabs.iter().position(|view| view.program == self.guest).unwrap_or(0);
                let mut next = Self::launch_choice(tabs[tab].clone());
                next.tabs = tabs;
                next.tab = tab;
                next.purpose = std::mem::take(&mut self.purpose);
                next.facts = std::mem::take(&mut self.facts);
                next.settles = self.settles;
                next.chosen_location = Location::VirtualMachine;
                next.location_step = false;
                next.models = next.after_location.take();
                *self = next;
                return None;
            }
            self.models = self.after_location.take();
            self.notice = None;
            return None;
        }
        let location = self.chosen_location;
        let mode = self.offered_mode().filter(|&mode| self.mode == Some(mode));
        if let Some(choice) = self.effort_choice.as_mut() {
            // The effort step: the model chosen with this level (empty: the model's default) and no profile.
            if let Some(model) = &choice.model { return Some(Launch { model: model.clone(), rest: Some((name, String::new())), mode, program, location }) }
            // A model without levels launches as before; any other opens its effort step.
            if choice.levels(&name).is_empty() { return Some(Launch { model: name, rest: None, mode, program, location }) }
            self.models = Some(choice.step(&name));
            choice.model = Some(name);
            self.notice = None;
            return None;
        }
        let Some(flow) = self.flow.as_mut() else { return Some(Launch { model: name, rest: None, mode, program, location }) };
        match (&flow.profile, &flow.model) {
            (None, _) => flow.profile = Some(name),
            (Some(_), None) => flow.model = Some(name),
            (Some(profile), Some(model)) => return Some(Launch { model: model.clone(), rest: Some((name, profile.clone())), mode, program, location }),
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
    /// providers of the `/model` picker, the two places a launch starts in).
    pub(super) fn set_filter(&mut self, query: Option<&str>) -> bool {
        let Some(step) = self.models.as_mut().filter(|_| !self.location_step) else { return false };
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
        self.mode = None;
        self.swarm_available = false;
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

    /// The sky and two accent chips, with one free cell on either side. Names take priority.
    fn sample_width(&self, width: usize) -> usize {
        match (self.choice_command(), width) {
            (Some("theme"), 56..) => 13,
            (Some("theme"), 30..) => 7,
            _ => 0,
        }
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
        let rows = level.items.iter().map(|c| ModelRow {
            icon: (!c.brand.is_empty()).then(|| select::brand(&c.brand)),
            // The state of an engine looks as it does among the providers.
            cells: vec![if c.state { state_inks(&c.about) } else { quiet(c.about.clone()) }, quiet(c.more.clone()), quiet(c.code.clone())],
            path: c.path,
            then: c.then.mark(),
            note: c.note.clone(),
            ..ModelRow::plain(c.line.clone(), c.label.clone())
        }).collect();
        let saved = level.items.iter().find(|c| c.current).map(|c| c.line.clone());
        let kind = ListKind::Choice { nested: self.choices.len() > 1 };
        ModelStep {
            engine: "", brand: None, rows, saved, cursor: level.cursor, top: Cell::new(0), query: None, list: Some((kind, level.title.clone())),
            launch: None, note: None, path: Vec::new(), why: String::new(), more: false, filter: None,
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
            engine, brand: Some(select::brand(engine)), rows, saved: saved.map(str::to_owned), cursor, top: Cell::new(0), query: None,
            list: None, launch: None, note: Some(note), path: Vec::new(), why: String::new(), more: false, filter: None,
        });
        self.chose = false;
        self.notice = None;
        true
    }

    fn provider_rows(engine: &'static str, models: &'static [models::Model]) -> impl Iterator<Item = ModelRow> + Clone {
        let default = models::default_model(engine);
        let brand = select::brand(engine);
        models.iter().map(move |m| ModelRow {
            icon: Some(model_brand(brand, m.name)),
            default: Some(m.name) == default, efforts: m.efforts, path: m.display.contains('/'),
            blind: vision::sight(engine, m.name) == vision::Sight::No,
            cells: if m.display == m.name { Vec::new() } else { vec![quiet(m.name)] }, ..ModelRow::plain(m.name, m.display)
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

    /// The rows the open step lists now, in order: every engine, or what the filter and the search of a list leave.
    fn visible(&self) -> Vec<usize> {
        self.models.as_ref().map_or_else(|| (0..self.rows.len()).collect(), ModelStep::visible)
    }

    /// The row under the cursor of the open step, whether the search hides it or not.
    fn at(&self) -> usize {
        self.models.as_ref().map_or(self.cursor, |step| step.cursor)
    }

    /// The first listed row drawn when `cap` fit. A list of models keeps the window of the last frame (`window_top`, which
    /// the draw moves); the engines follow their cursor.
    fn top(&self, cap: usize) -> usize {
        match &self.models {
            Some(step) => step.top.get().min(step.visible().len().saturating_sub(cap)),
            None => (self.cursor + 1).saturating_sub(cap),
        }
    }

    /// The colour of the agent the open step is about; none in a window about no agent, or about several (the engines of
    /// `/model`, a command's choices).
    fn accent(&self) -> Option<Color> {
        self.models.as_ref()?.brand.map(|(_, ink)| ink)
    }

    /// The rows of the open step as the list draws them, hidden ones included: what their columns and marks say.
    /// `reason`: how much the recommended row of a launch choice says of what it is recommended for.
    fn items(&self, reason: Reason) -> Vec<Item> {
        let Some(step) = &self.models else {
            return self.rows.iter().map(|row| {
                let transport = registry::get(row.label).map_or("", |engine| engine.transport).trim_end_matches(" · ");
                let mut item = Item::new(row.label).of_agent(select::brand(row.label));
                item.cells = vec![state_inks(&row.word), quiet(transport)];
                if self.current.as_deref() == Some(row.label) { item.marks.push((ACTUAL.to_owned(), theme::GOLD)); }
                item
            }).collect();
        };
        let ultracode = self.mode == Some(LaunchMode::Ultracode) && self.offered_mode() == self.mode;
        step.rows.iter().map(|row| {
            let mut item = if row.path { Item::path(&row.display) } else { Item::new(row.display.as_ref()) };
            // Without an agent of its own the list is of agents, not of models: each is named in its colour.
            match row.icon {
                Some(brand) if step.brand.is_none() => item = item.of_agent(brand),
                icon => item.icon = icon,
            }
            item.cells.clone_from(&row.cells);
            if ultracode && row.name.is_empty() { item.cells = vec![quiet("xhigh con /ultracode")]; }
            if row.default { item.marks.push((BY_DEFAULT.to_owned(), theme::MUTED)); }
            if row.blind { item.marks.push((BLIND.to_owned(), theme::MUTED)); }
            if step.saved.as_deref() == Some(row.name.as_ref()) {
                let (mark, ink) = if step.launch.is_some() { (REQUESTED, theme::CYAN) } else { (ACTUAL, theme::GOLD) };
                item.marks.push((mark.to_owned(), ink));
            }
            if row.recommended {
                let said = format!("{STAR}{}", step.reason());
                item.marks.push((match reason {
                    Reason::Whole => said,
                    Reason::Cut(width) => select::clip(&said, width),
                    Reason::Star => STAR.trim_end().to_owned(),
                }, theme::EMERALD));
            }
            if let Some(place) = row.place.filter(|_| !row.recommended) { item.marks.push((format!("{place}.º"), theme::EMERALD)); }
            if !row.then.is_empty() { item.marks.push((row.then.to_owned(), theme::MUTED)); }
            item
        }).collect()
    }

    /// The rows and their columns in `width` cells. When the words of the marks do not fit, the recommended row keeps its
    /// star alone and, when it is listed, its index says whose reason has to be told on a line of its own.
    fn columns(&self, width: usize) -> (Vec<Item>, Columns, Option<usize>) {
        let items = self.items(Reason::Whole);
        let columns = Columns::of(&items).fit(width);
        let star = self.models.as_ref().filter(|step| columns.short && step.rows.iter().any(|row| row.recommended));
        let Some(step) = star else { return (items, columns, None) };
        let items = self.items(Reason::Star);
        let columns = Columns::of(&items).fit(width);
        (items, columns, step.visible().into_iter().find(|&i| step.rows[i].recommended))
    }

    /// What launching settles besides the choice, each fact with its label: where the agent works (in the place under the
    /// cursor while it is being chosen), what goes with it and the launches that start with the one of the open tab.
    fn fact_texts(&self) -> Vec<String> {
        let mut texts = Vec::new();
        let works = self.place()
            .or_else(|| (self.chosen_location == Location::VirtualMachine).then_some(&place::PLACES[1]))
            .map_or(self.facts.place.as_str(), |place| self.works_in(place));
        if !works.is_empty() { texts.push(format!("{PLACE_LABEL}{works}")); }
        if !self.facts.also.is_empty() { texts.push(format!("{ALSO_LABEL}{}", self.facts.also.join(" · "))); }
        // Without tabs `for_launch` already left only the ones that start.
        let starts = |follows: Option<&str>| follows.is_none() || self.tabs.is_empty() || follows == self.launch_program();
        texts.extend(self.facts.queued.iter().filter(|queued| starts(queued.follows.as_deref())).map(|queued| format!("{QUEUED_LABEL}{}", queued.text)));
        texts
    }

    /// The risks of the task in one text with their label; `None` for a task without any.
    fn risk_text(&self) -> Option<String> {
        (!self.facts.danger.is_empty()).then(|| format!("{RISK_LABEL}el encargo {}", self.facts.danger.join("; ")))
    }

    /// The lines above the rows. A launch choice: what its agent is for, what else launching settles and the risks it
    /// authorizes, its agent tabs and the rule under them, why what the request chose was dropped (at most `HEAD_LINES`
    /// lines), its steps and the buttons of its filter. Any list being searched: its search line. A free line parts each
    /// group from the next and all of them from the rows.
    fn head_lines(&self, width: usize) -> Vec<Head> {
        let mut out = vec![Head::Gap];
        let Some(step) = self.models.as_ref() else { return out };
        let mut group = |lines: Vec<Head>| if !lines.is_empty() {
            out.extend(lines);
            out.push(Head::Gap);
        };
        if step.launch.is_some() {
            // At most `most` lines of a text; one cut there says it goes on.
            let short = |text: &str, most: usize| {
                let mut lines = wrap(text, width);
                let cut = lines.len() > most;
                lines.truncate(most);
                purpose_cut(lines, cut, width)
            };
            let purpose = if self.purpose.is_empty() { Vec::new() } else { short(&format!("{PURPOSE_LABEL}{}", self.purpose), PURPOSE_LINES) };
            let most = |fact: &str| if fact.starts_with(ALSO_LABEL) { usize::MAX } else { FACT_LINES };
            let mut facts: Vec<Head> = self.fact_texts().into_iter().flat_map(|fact| short(&fact, most(&fact))).map(Head::Fact).collect();
            if let Some(place) = self.place() {
                // «Dónde» takes the lines of the longer of the two places: nothing moves when the cursor does.
                let lines = |place: &place::Place| match self.works_in(place) {
                    "" => 0,
                    works => short(&format!("{PLACE_LABEL}{works}"), FACT_LINES).len(),
                };
                let (said, most) = (lines(place), place::PLACES.iter().map(lines).max().unwrap_or(0));
                facts.splice(said..said, (said..most).map(|_| Head::Fact(String::new())));
            }
            group(purpose.into_iter().map(Head::Purpose).chain(facts).collect());
            group(self.risk_text().iter().flat_map(|risk| wrap(risk, width)).map(Head::Risk).collect());
            if !self.tabs.is_empty() { group(vec![Head::Tabs, Head::Rule]); }
            group(step.note.iter().flat_map(|text| wrap(text, width)).map(Head::Warn).take(HEAD_LINES).collect());
            if !step.path.is_empty() { group(vec![Head::Path]); }
            group(step.filter.iter().flat_map(|filter| 0..filter.lines(width)).map(Head::Groups).collect());
            if let Some(mode) = self.offered_mode() { group(vec![Head::Mode(mode)]); }
        }
        if step.query.is_some() { group(vec![Head::Search]); }
        out
    }

    /// The lines under the rows: what Enter does with the row under the cursor, the efforts of its model, where the list
    /// comes from, and what the last Enter answered. A free line parts them from the rows and from the border.
    fn foot_lines(&self, width: usize) -> Vec<Foot> {
        let mut said = Vec::new();
        match &self.models {
            None if self.current.is_none() => said.extend(wrap(SELECTION_UNKNOWN, width).into_iter().map(Foot::Quiet)),
            None => {}
            Some(step) => {
                if step.rows.iter().any(|row| !row.note.is_empty()) { said.push(Foot::Note); }
                if step.launch.is_none() && step.list.is_none() {
                    if step.rows.iter().any(|row| !efforts_text(step.engine, row).is_empty()) { said.push(Foot::Efforts); }
                    said.extend(step.note.iter().flat_map(|note| wrap(note, width)).map(Foot::Quiet));
                }
            }
        }
        if self.manual_only() { said.extend(wrap(MANUAL, width).into_iter().map(Foot::Plain)); }
        said.extend(self.notice.iter().flat_map(|notice| wrap(notice, width)).map(Foot::Loud));
        if said.is_empty() { return vec![Foot::Gap]; }
        std::iter::once(Foot::Gap).chain(said).chain(std::iter::once(Foot::Gap)).collect()
    }

    /// The agent tabs in `width` cells, each with the cells it starts and ends on: every one, or the ones around the open
    /// tab that fit, so the open one is always in sight.
    fn tab_strip(&self, width: usize) -> Vec<Tab> {
        let mut tabs: Vec<Tab> = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            let label = crate::assistant::actions::launch::label(&tab.program).to_owned();
            let start = tabs.last().map_or(0, |last| last.end + 1);
            let end = start + select::cells(&label) + if tab.star { 6 } else { 4 };
            tabs.push(Tab { index, start, end, label, star: tab.star, brand: select::brand(&tab.program) });
        }
        let over = tabs.get(self.tab).map_or(0, |open| open.end.saturating_sub(width));
        let from = tabs.iter().take(self.tab + 1).find(|tab| tab.start >= over).or(tabs.get(self.tab)).map_or(0, |tab| tab.start);
        tabs.into_iter().filter(|tab| tab.start >= from).map(|tab| Tab { start: tab.start - from, end: tab.end - from, ..tab })
            .take_while(|tab| tab.index == self.tab || tab.end <= width).collect()
    }

    /// Whether Enter on the open step of a launch choice ends it: it is the last step, or the model under the cursor takes
    /// no effort and so has no step after it.
    fn last_step(&self, step: &ModelStep) -> bool {
        let no_effort = |choice: &EffortChoice| choice.model.is_none() && step.current().is_some_and(|row| choice.levels(&row.name).is_empty());
        !step.more || self.effort_choice.as_ref().is_some_and(no_effort)
    }

    /// What Enter does on the open step, with its Esc.
    fn hint(&self, step: &ModelStep) -> &'static str {
        if let Some(place) = self.place() { return place.hint; }
        match (&step.launch, &step.list) {
            (Some(_), _) if step.rows.is_empty() => "Esc cancela",
            // A choice that starts nothing yet goes on in the chat: one with a decision of its own (`LaunchFacts::asks`) or
            // with something that this screen had no room to say (`launch_accepts`).
            (Some(_), _) if self.facts.asks || !self.last_step(step) || !self.told.get() => LAUNCH_NEXT_HINT,
            (Some(_), _) if self.facts.danger.is_empty() => LAUNCH_HINT,
            (Some(_), _) => LAUNCH_RISK_HINT,
            (None, Some((kind, _))) => kind.hint(),
            (None, None) if step.rows.is_empty() => "Esc vuelve",
            (None, None) => MODELS_HINT,
        }
    }

    /// The keys of the open step, for the bottom border.
    fn keys(&self) -> String {
        let Some(step) = &self.models else { return if self.chose { CHOOSE_LATER } else { PROVIDERS_HINT }.to_owned() };
        self.keys_saying(step, self.hint(step))
    }

    /// The bottom border of `step` with `hint` as what its Enter does.
    fn keys_saying(&self, step: &ModelStep, hint: &'static str) -> String {
        let tabs = (self.tabs.len() > 1).then_some(TABS_HINT);
        let group = step.filter.is_some().then_some(GROUP_HINT);
        let search = (!step.rows.is_empty() && !self.location_step).then_some(SEARCH_HINT);
        tabs.into_iter().chain([hint]).chain(group).chain(search).collect::<Vec<_>>().join(" · ")
    }

    /// Row `i` of the open step as plain words: its name and what is said of it joined by «·», what is marked in
    /// parentheses, the star and its reason last. What the tests read of a row whatever its place on the screen.
    #[cfg(test)]
    pub(super) fn row_text(&self, i: usize) -> String {
        let item = self.items(Reason::Whole).remove(i);
        let said = |inks: &[select::Ink]| inks.iter().map(|(text, _)| text.as_str()).collect::<String>();
        let words = std::iter::once(said(&item.name)).chain(item.cells.iter().map(|cell| said(cell)))
            .filter(|text| !text.is_empty() && !text.starts_with('━')).collect::<Vec<_>>().join(" · ");
        let marks: String = item.marks.iter().map(|(mark, _)| match mark.strip_prefix("✓ ") {
            Some(mark) => format!(" ({mark})"),
            None if mark.starts_with('★') => format!("  {mark}"),
            None if mark.chars().count() == 1 => format!(" {mark}"),
            None => format!(" ({mark})"),
        }).collect();
        format!("{}{words}{marks}", if i == self.at() { super::tree::CURSOR } else { "  " })
    }
}

/// How much the recommended row of a launch choice says of what it is recommended for.
#[derive(Clone, Copy)]
enum Reason {
    /// All of it, beside its star.
    Whole,
    /// What fits in so many cells, the star included.
    Cut(usize),
    /// The star alone: the reason is told on a line of its own, or there is no room for it.
    Star,
}

/// One agent tab as drawn: which one it is, its cells, and what it says.
struct Tab {
    index: usize,
    start: usize,
    end: usize,
    label: String,
    star: bool,
    brand: Brand,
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

/// The state of an engine with its dot: full when it is ready, empty when nobody looked, amber when it needs something (a
/// key, its CLI).
fn state_inks(word: &str) -> Vec<select::Ink> {
    let (dot, ink) = match word {
        AVAILABLE => ("●", theme::EMERALD),
        UNAVAILABLE => ("✕", theme::RUBY),
        UNCHECKED => ("○", theme::MUTED),
        _ => ("○", theme::AMBER),
    };
    vec![(format!("{dot} "), ink), (word.to_owned(), if word == AVAILABLE { theme::NEUTRAL } else { theme::MUTED })]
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

/// Where the modal sits inside `body`: centred, as wide as its text needs between `BASE_WIDTH` and `MAX_WIDTH` (while the
/// two shadow columns still fit), and as tall as its text needs, free lines included (never taller than `body`). It does
/// not change while the cursor moves or a search narrows the rows.
pub(super) fn modal_area(body: Rect, picker: &Picker) -> Rect {
    let margin = select::PAD + select::EDGE;
    let mut inner = Columns::of(&picker.items(Reason::Whole)).width();
    inner += picker.sample_width(usize::MAX);
    let mut fit = |cells: usize| inner = inner.max(cells);
    fit(select::cells(&picker.keys()) + 2);
    fit(select::cells(&title(picker)) + 4);
    fit(picker.tab_strip(usize::MAX).last().map_or(0, |tab| tab.end + margin));
    if !picker.purpose.is_empty() { fit(select::cells(PURPOSE_LABEL) + select::cells(&picker.purpose) + margin); }
    for said in picker.fact_texts().into_iter().chain(picker.risk_text()) { fit(select::cells(&said) + margin); }
    if picker.location_step {
        fit(place::width());
        for place in &place::PLACES { fit(select::cells(PLACE_LABEL) + select::cells(picker.works_in(place)) + margin); }
    }
    if let Some(step) = &picker.models {
        // The longest thing Enter says on any of its rows.
        if picker.risk_text().is_some() { fit(select::cells(&picker.keys_saying(step, LAUNCH_RISK_HINT)) + 2); }
        fit(path_width(step) + margin);
        fit(step.filter.as_ref().map_or(0, |filter| filter.width() + margin));
        // The source of a list stays on one line when the terminal has room for it.
        if step.launch.is_none() { fit(step.note.as_deref().map_or(0, |note| select::cells(note) + margin)); }
        fit(step.rows.iter().map(|row| select::cells(&row.note).max(select::cells(&efforts_text(step.engine, row)))).max().unwrap_or(0) + margin);
    }
    let base = body.width.min(BASE_WIDTH);
    let room = body.width.saturating_sub(4).max(base);
    let width = u16::try_from(inner + 2).unwrap_or(MAX_WIDTH).clamp(base, MAX_WIDTH).min(room);
    let inner = usize::from(width.saturating_sub(2));
    let text = select::text_width(inner);
    // A reason too long for its row takes a line of its own under it.
    let hung = usize::from(picker.columns(inner - picker.sample_width(inner)).2.is_some());
    let around = 2 + picker.head_lines(text).len() + picker.foot_lines(text).len();
    // The pictures of the places leave a free line above the window and another one under it.
    let pictured = pictured(picker, inner, usize::from(body.height).saturating_sub(around + 2));
    let lines = around + if pictured { place::HEIGHT } else { picker.len() + hung };
    let height = u16::try_from(lines).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// Whether the rows of the open step are the two places with their pictures, in `width` cells and `room` lines for them.
fn pictured(picker: &Picker, width: usize, room: usize) -> bool {
    picker.location_step && width >= place::width() && room >= place::HEIGHT
}

/// The efforts of a model as the line under the rows says them: `Esfuerzo  low · medium`. Empty for AGY (each id already
/// carries its level) and for a model without any.
fn efforts_text(engine: &str, row: &ModelRow) -> String {
    if models::effort_is_in_model(engine) || row.efforts.is_empty() { String::new() } else { format!("{EFFORTS_LABEL}{}", row.efforts.join(" · ")) }
}

/// The title of the modal's frame: what is chosen in it.
fn title(picker: &Picker) -> String {
    match picker.models.as_ref() {
        Some(step) => step.launch.as_ref().map(|(_, title)| title.clone()).or_else(|| step.list.as_ref().map(|(_, title)| title.clone())).unwrap_or_else(|| format!("Modelo · {}", step.engine)),
        None => TITLE.to_owned(),
    }
}

/// What the modal draws in an area, line by line: what it says above its rows, the rows, what it says under them. The draw
/// and the two click mappings read the same plan, so a click lands on what is seen.
struct Plan {
    inner: Rect,
    sample: usize,
    head: Vec<Head>,
    foot: Vec<Foot>,
    /// How many rows fit.
    cap: usize,
    items: Vec<Item>,
    columns: Columns,
    /// The recommended row whose reason is told on a line of its own under it.
    hung: Option<usize>,
    /// The rows are the two places with their pictures (`place::lines`).
    pictured: bool,
}

/// Lays the modal out in `area`. On a screen too short for everything the free lines go first, until `ROOMY` rows fit;
/// then what is said gives way until `LEAST_ROWS` fit: the warning from its end, the steps, the buttons of the filter from
/// their last line (Tab still turns them on), the rule under the tabs, what the agent is for, the quiet lines under the
/// rows, and what else launching settles. The tabs, the search line, what the last Enter answered and, after all of them,
/// the risks that launching authorizes are the last to go: the row under the cursor is never pushed out of sight.
fn plan(picker: &Picker, area: Rect) -> Plan {
    let inner = theme::block(TITLE).inner(area);
    let (width, height) = (usize::from(inner.width), usize::from(inner.height));
    let text = select::text_width(width);
    let (mut head, mut foot) = (picker.head_lines(text), picker.foot_lines(text));
    let pictured = pictured(picker, width, height.saturating_sub(head.len() + foot.len()));
    let len = picker.len();
    while height < head.len() + foot.len() + len.min(ROOMY) && drop_gap(&mut head, &mut foot) {}
    let mut cut = false;
    while height < head.len() + foot.len() + len.min(LEAST_ROWS) {
        let said = head.iter().rposition(|h| matches!(h, Head::Warn(_)))
            .or_else(|| head.iter().position(|h| *h == Head::Path))
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Groups(_))))
            .or_else(|| head.iter().position(|h| *h == Head::Rule))
            .or_else(|| head.iter().rposition(|h| matches!(h, Head::Purpose(_))));
        if let Some(at) = said {
            cut |= matches!(head.remove(at), Head::Purpose(_));
        } else if let Some(at) = foot.iter().rposition(|f| !matches!(f, Foot::Loud(_) | Foot::Plain(_))) {
            foot.remove(at);
        } else if let Some(at) = head.iter().rposition(|h| matches!(h, Head::Fact(_))) {
            head.remove(at);
        } else if height > head.len() + foot.len() {
            break;
        } else if let Some(at) = head.iter().position(|h| !matches!(h, Head::Risk(_))) {
            head.remove(at);
        } else if foot.pop().is_none() && head.pop().is_none() {
            break;
        }
    }
    // What the agent is for, cut by the screen, says so on its last line left.
    if let Some(Head::Purpose(last)) = head.iter_mut().rfind(|h| matches!(h, Head::Purpose(_))).filter(|_| cut) {
        *last = purpose_cut(vec![std::mem::take(last)], true, text).remove(0);
    }
    let room = height.saturating_sub(head.len() + foot.len());
    let sample = picker.sample_width(width);
    let width = width - sample;
    let (mut items, mut columns, reason) = picker.columns(width);
    let hung = reason.filter(|_| picker.visible().len() < room);
    // In a list that scrolls the window keeps one line per row: the reason stays on its row, cut.
    let spare = width.saturating_sub(columns.width());
    if reason.is_some() && hung.is_none() && spare >= REASON_LEAST {
        items = picker.items(Reason::Cut(spare + 1));
        columns = Columns::of(&items).fit(width);
    }
    Plan { inner, sample, head, foot, cap: room.saturating_sub(usize::from(hung.is_some())).max(1), items, columns, hung, pictured }
}

/// Takes free lines away: the ones that only keep the window still, then the two at the borders, together, then any other.
/// False when there is none left.
fn drop_gap(head: &mut Vec<Head>, foot: &mut Vec<Foot>) -> bool {
    if let Some(at) = head.iter().position(|h| matches!(h, Head::Fact(said) if said.is_empty())) {
        head.remove(at);
        return true;
    }
    let (top, bottom) = (head.first() == Some(&Head::Gap), foot.last() == Some(&Foot::Gap));
    if top { head.remove(0); }
    if bottom { foot.pop(); }
    if top || bottom { return true; }
    if let Some(at) = head.iter().position(|h| *h == Head::Gap) {
        head.remove(at);
        return true;
    }
    let gap = foot.iter().position(|f| *f == Foot::Gap);
    if let Some(at) = gap { foot.remove(at); }
    gap.is_some()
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

/// The row of the open step under `at` (a click): the window the last frame drew, so a click lands on the row that was
/// shown there. `None` on the border, on the text above and under the rows and past the last row.
pub(super) fn row_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> Option<usize> {
    let plan = plan(picker, modal);
    if !plan.inner.contains(at) {
        return None;
    }
    let line = usize::from(at.y - plan.inner.y).checked_sub(plan.head.len())?;
    if plan.pictured {
        // Every line of a place is the place; the free one between them is none.
        let each = place::ROWS + 1;
        return Some(line / each).filter(|&row| row < picker.len() && line % each < place::ROWS);
    }
    let visible = picker.visible();
    // The line a reason hangs on belongs to the row above it: a click there lands on that row.
    let hung = plan.hung.and_then(|row| visible.iter().position(|&i| i == row));
    let line = line - usize::from(hung.is_some_and(|at| line > at));
    visible.get(picker.top(plan.cap) + line).copied().filter(|_| line < plan.cap)
}

/// The button of the open launch choice's filter under `at` (a click), as `Picker::toggle_group` counts them (0:
/// «todas»). `None` anywhere else: on the word before the buttons, between two of them, on any other line of the modal.
pub(super) fn chip_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> Option<usize> {
    let filter = picker.models.as_ref()?.filter.as_ref()?;
    let plan = plan(picker, modal);
    if !plan.inner.contains(at) {
        return None;
    }
    let Some(Head::Groups(line)) = plan.head.get(usize::from(at.y - plan.inner.y)) else { return None };
    let x = usize::from(at.x - plan.inner.x).checked_sub(select::PAD)?;
    filter.chips(select::text_width(usize::from(plan.inner.width))).iter().position(|chip| chip.line == *line && (chip.start..chip.end).contains(&x))
}

/// A click on the same launch switch that M toggles, including while searching the rows.
pub(super) fn mode_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> bool {
    let Some(mode) = picker.offered_mode() else { return false };
    let plan = plan(picker, modal);
    if !plan.inner.contains(at) || plan.head.get(usize::from(at.y - plan.inner.y)) != Some(&Head::Mode(mode)) { return false; }
    let width = select::text_width(usize::from(plan.inner.width));
    let len = select::cells(&mode_button(picker, mode)).min(width);
    (select::PAD..select::PAD + len).contains(&usize::from(at.x - plan.inner.x))
}

fn mode_button(picker: &Picker, mode: LaunchMode) -> String {
    let (mark, action) = if picker.mode == Some(mode) { ("✓", "desactivar") } else { (" ", "activar") };
    let key = if picker.models.as_ref().is_some_and(|step| step.query.is_some()) { "Esc y M" } else { "M" };
    format!(" [{mark}] /{}  {key} {action} ", mode.as_str())
}

fn mode_line(picker: &Picker, mode: LaunchMode, width: usize) -> Line<'static> {
    let style = if picker.mode == Some(mode) {
        Style::new().fg(theme::SURFACE).bg(picker.accent().unwrap_or(theme::TEXT))
    } else {
        Style::new().fg(theme::TEXT).bg(theme::PILL_BG)
    };
    let button = select::clip(&mode_button(picker, mode), width);
    let detail = match mode {
        LaunchMode::Swarm => "  Subagentes de Antigravity",
        LaunchMode::Ultracode => "  xhigh por defecto · más cuota",
    };
    let beside = select::clip(detail, width.saturating_sub(select::cells(&button)));
    select::indented(Line::from(vec![
        Span::styled(button, style.add_modifier(Modifier::BOLD)),
        Span::styled(beside, Style::new().fg(theme::MUTED)),
    ]))
}

/// The reason of a recommended row on a line of its own under it (`Plan::hung`): under the row's name, in the colour of
/// what is recommended; on the selection tint when its row is the one under the cursor.
fn reason_line(step: &ModelStep, icon: bool, selected: bool, width: usize) -> Line<'static> {
    let from = select::PAD + if icon { 2 } else { 0 };
    let text = select::clip(step.reason(), width.saturating_sub(from + select::EDGE));
    let rest = width.saturating_sub(from + select::cells(&text));
    let line = Line::from(vec![Span::raw(" ".repeat(from)), Span::styled(text, Style::new().fg(theme::EMERALD)), Span::raw(" ".repeat(rest))]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// The glyph of a step (passed, open, still to come) with its colour, and the style of its word.
fn stage_look(stage: Stage, brand: Color) -> (&'static str, Color, Style) {
    match stage {
        Stage::Passed => ("✓", theme::EMERALD, Style::new().fg(theme::NEUTRAL)),
        Stage::Open => ("●", brand, Style::new().fg(theme::TEXT).bg(theme::PILL_BG).add_modifier(Modifier::BOLD)),
        Stage::Ahead => ("○", theme::MUTED, Style::new().fg(theme::MUTED)),
    }
}

/// The cells the steps of a launch choice take whole.
fn path_width(step: &ModelStep) -> usize {
    step.path.iter().map(|(_, text)| select::cells(text) + 2).sum::<usize>() + select::cells(PATH_JOIN) * step.path.len().saturating_sub(1)
}

/// The steps of a launch choice in one line of `width` cells: what was chosen in the ones passed, then the one that is
/// open and the ones to come. What was chosen gives way when they do not all fit.
fn path_line(step: &ModelStep, width: usize) -> Line<'static> {
    let passed: Vec<usize> = step.path.iter().filter(|(stage, _)| *stage == Stage::Passed).map(|(_, text)| select::cells(text)).collect();
    let fixed = path_width(step) - passed.iter().sum::<usize>();
    let each = if path_width(step) > width { width.saturating_sub(fixed).checked_div(passed.len()).unwrap_or(0).max(4) } else { usize::MAX };
    let mut out = Vec::new();
    for (i, (stage, text)) in step.path.iter().enumerate() {
        if i > 0 { out.push(Span::styled(PATH_JOIN, Style::new().fg(theme::FAINT))); }
        let (glyph, ink, style) = stage_look(*stage, step.brand.map_or(theme::NEUTRAL, |(_, ink)| ink));
        let mut marker = Style::new().fg(ink);
        if *stage == Stage::Open { marker = marker.bg(theme::PILL_BG); }
        out.push(Span::styled(format!("{glyph} "), marker));
        out.push(Span::styled(if *stage == Stage::Passed { select::clip(text, each) } else { text.clone() }, style));
    }
    Line::from(out)
}

/// Line `line` of the buttons of a launch choice's filter, in `width` cells: the word they narrow by first, muted, then
/// the buttons, each in its own colour (its provider's, else the agent's), with the star of the one that holds the
/// recommended row in the colour of what is recommended. The one that is on is lit on that colour. «todas» is muted, and
/// lit on the bright ink. A button the line cannot hold whole is cut at the edge.
fn group_line(step: &ModelStep, filter: &Filter, line: usize, width: usize) -> Line<'static> {
    let brand = step.brand.map_or(theme::NEUTRAL, |(_, ink)| ink);
    let mut out = Vec::new();
    let mut at = 0;
    if line == 0 {
        let word = select::clip(filter.word, width);
        at = word.chars().count();
        out.push(Span::styled(word, Style::new().fg(theme::MUTED)));
    }
    for (chip, cell) in filter.chips(width).into_iter().enumerate().filter(|(_, cell)| cell.line == line) {
        if cell.start >= width {
            break;
        }
        out.push(Span::raw(" ".repeat(cell.start - at)));
        let text = select::clip(&cell.text, width - cell.start);
        at = cell.start + text.chars().count();
        let group = chip.checked_sub(1).and_then(|group| filter.groups.get(group));
        let tint = group.map(|group| group.tint.unwrap_or(brand));
        if filter.is_on(chip) {
            let lit = tint.unwrap_or(theme::TEXT);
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
    let count = format!("   {} de {}", step.visible().len(), step.rows.len());
    let mut line = select::field("Buscar: ", step.query.as_deref().unwrap_or_default(), width.saturating_sub(select::cells(&count)));
    line.spans.push(Span::styled(count, Style::new().fg(theme::MUTED)));
    line
}

/// The tab strip in `width` cells: each agent in its own colour and ★ on the one the router puts first, the open one bold
/// on the pill colour.
fn tab_line(picker: &Picker, width: usize) -> Line<'static> {
    let mut out = Vec::new();
    for (i, tab) in picker.tab_strip(width).into_iter().enumerate() {
        if i > 0 { out.push(Span::raw(" ")); }
        let open = tab.index == picker.tab;
        let base = if open { Style::new().bg(theme::PILL_BG) } else { Style::new() };
        let name = if open { base.fg(tab.brand.1).add_modifier(Modifier::BOLD) } else { base.fg(tab.brand.1) };
        out.push(Span::styled(format!(" {} ", tab.brand.0), base.fg(tab.brand.1)));
        out.push(Span::styled(tab.label, name));
        if tab.star { out.push(Span::styled(format!(" {}", STAR.trim_end()), base.fg(theme::EMERALD).add_modifier(Modifier::BOLD))); }
        out.push(Span::styled(" ", base));
    }
    Line::from(out)
}

/// The rule under the tabs, heavy and in the brand colour of the open one under it.
fn rule_line(picker: &Picker, width: usize) -> Line<'static> {
    let open = picker.tab_strip(width).into_iter().find(|tab| tab.index == picker.tab);
    let (start, end, ink) = open.map_or((0, 0, theme::FAINT), |tab| (tab.start.min(width), tab.end.min(width), tab.brand.1));
    let quiet = Style::new().fg(theme::FAINT);
    Line::from(vec![Span::styled("─".repeat(start), quiet), Span::styled("━".repeat(end - start), Style::new().fg(ink)), Span::styled("─".repeat(width - end), quiet)])
}

/// A line that opens with a label: the label in `ink`, the rest in `rest`.
fn labelled(line: &str, label: &'static str, ink: Style, rest: Style) -> Line<'static> {
    match line.strip_prefix(label) {
        Some(text) => Line::from(vec![Span::styled(label, ink), Span::styled(text.to_owned(), rest)]),
        None => Line::styled(line.to_owned(), rest),
    }
}

/// A line of what launching settles (`Head::Fact`): its label muted, so what the agent is for stays the first thing read.
fn fact_line(line: &str) -> Line<'static> {
    let label = [PLACE_LABEL, ALSO_LABEL, QUEUED_LABEL].into_iter().find(|label| line.starts_with(*label)).unwrap_or_default();
    labelled(line, label, Style::new().fg(theme::MUTED), Style::new().fg(theme::NEUTRAL))
}

/// Use the existing indent for a coloured rail. The launch summary keeps every cell of its text budget.
fn launch_band(mut line: Line<'static>, rail: Color, ground: Color) -> Line<'static> {
    line.style = line.style.bg(ground);
    line.spans.insert(0, Span::raw(" ".repeat(select::PAD - 2)));
    line.spans.insert(0, Span::styled(" ", Style::new().bg(rail)));
    line.spans.insert(0, Span::raw(" "));
    line
}

/// Dims what is under the modal (S26): every cell of `body` keeps its symbol and loses most of its colour, so the
/// floating window is the one bright thing on screen.
pub(super) fn dim_backdrop(buf: &mut Buffer, body: Rect) {
    let body = body.intersection(buf.area);
    // A scene is in the theme's final colours already: it goes towards the final ones of the backdrop, and stays final.
    let (canvas, shadow) = (theme::drawn(theme::CANVAS), theme::drawn(theme::SHADOW));
    for y in body.y..body.y + body.height {
        for x in body.x..body.x + body.width {
            let cell = &mut buf[(x, y)];
            let (ink, ground) = theme::kept(x, y, cell);
            cell.fg = theme::mix(cell.fg, if ink { canvas } else { theme::CANVAS }, 0.62);
            cell.bg = theme::mix(cell.bg, if ground { shadow } else { theme::SHADOW }, 0.5);
            cell.modifier.remove(Modifier::BOLD);
            if ink || ground { theme::keep(x, y, ink.then_some(cell.fg), ground.then_some(cell.bg)); }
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
                let ink = theme::kept(x, y, cell).0;
                cell.fg = theme::mix(cell.fg, if ink { theme::drawn(theme::SHADOW) } else { theme::SHADOW }, 0.7);
                cell.bg = theme::SHADOW;
                if ink { theme::keep(x, y, Some(cell.fg), None); }
            }
        }
    }
}

/// Draws the modal inside `body` (the area between the HUD and the input row) as a floating window (S26): the backdrop
/// is dimmed, the window casts a shadow, wears the halo of the agent it is about (lavender for none) and sits on the
/// lifted surface colour. Outside the returned area only colours change, never a symbol.
pub(super) fn render(frame: &mut Frame, body: Rect, picker: &Picker) {
    let area = modal_area(body, picker);
    let plan = plan(picker, area);
    let width = usize::from(plan.inner.width);
    let text = select::text_width(width);
    // Enter settles what the screen says and nothing else: every line of the facts and of the risks, and at least the first
    // one of what the agent is for.
    let drawn = &plan.head[..plan.head.len().min(usize::from(plan.inner.height))];
    let settled = |head: &[Head]| head.iter().filter(|line| matches!(line, Head::Fact(_) | Head::Risk(_) | Head::Mode(_))).count();
    let purpose = picker.purpose.is_empty() || drawn.iter().any(|line| matches!(line, Head::Purpose(_)));
    // Two Enters can arrive between frames. A place/model frame cannot approve a preselected mode on the next step.
    // Leave room for the ellipsis too when the button is clipped.
    let mode_shown = picker.mode.is_none_or(|mode| drawn.contains(&Head::Mode(mode))
        && text > select::cells(&format!(" [✓] /{}", mode.as_str())));
    picker.told.set(purpose && mode_shown && settled(drawn) == settled(&picker.head_lines(text)));
    let step = picker.models.as_ref();
    if let Some(step) = step { window_top(step, plan.cap); }
    let (top, visible, cursor) = (picker.top(plan.cap), picker.visible(), picker.at());
    let quiet = Style::new().fg(theme::MUTED);
    let accent = picker.accent();
    // The tabs are cells with a free one at each side: they start before the names so that what they say does not.
    let tabs_width = width.saturating_sub(select::PAD - 1 + select::EDGE);
    let tabbed = |mut line: Line<'static>| {
        line.spans.insert(0, Span::raw(" ".repeat(select::PAD - 1)));
        line
    };
    let mut lines: Vec<Line> = plan.head.iter().map(|head| match head {
        Head::Gap => Line::default(),
        Head::Purpose(line) => {
            let brand = accent.unwrap_or(theme::LAVENDER);
            let label = Style::new().fg(brand).add_modifier(Modifier::BOLD);
            launch_band(labelled(line, PURPOSE_LABEL, label, Style::new().fg(theme::TEXT)), brand, theme::USER_BG)
        }
        Head::Fact(line) => launch_band(fact_line(line), accent.unwrap_or(theme::LAVENDER), theme::CANVAS),
        Head::Risk(line) => {
            let label = Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD);
            launch_band(labelled(line, RISK_LABEL, label, Style::new().fg(theme::TEXT)), theme::RUBY, theme::tint(theme::RUBY))
        }
        Head::Tabs => tabbed(tab_line(picker, tabs_width)),
        Head::Rule => tabbed(rule_line(picker, tabs_width)),
        Head::Warn(line) => select::indented(Line::styled(line.clone(), Style::new().fg(theme::AMBER))),
        Head::Path => step.map_or_else(Line::default, |step| select::indented(path_line(step, text))),
        Head::Groups(line) => step.and_then(|step| Some(select::indented(group_line(step, step.filter.as_ref()?, *line, text)))).unwrap_or_default(),
        Head::Mode(mode) => mode_line(picker, *mode, text),
        Head::Search => step.map_or_else(Line::default, |step| select::indented(search_line(step, text))),
    }).collect();
    let shown: Vec<usize> = visible.iter().skip(top).take(plan.cap).copied().collect();
    let row_width = width - plan.sample;
    let icon = plan.items.iter().any(|item| item.icon.is_some());
    if plan.pictured {
        for (i, place) in place::PLACES.iter().enumerate() {
            if i > 0 { lines.push(Line::default()); }
            let chosen = (i == cursor).then(|| (accent.unwrap_or(theme::CYAN), picker.guest.as_str()));
            lines.extend(place::lines(place, chosen, width));
        }
    }
    for &i in shown.iter().filter(|_| !plan.pictured) {
        let item = &plan.items[i];
        let mut row = select::line(item, &plan.columns, (i == cursor).then(|| item.mark(accent)), row_width);
        if picker.choice_command().is_some() {
            if let Some(mark) = row.spans.iter_mut().find(|span| span.content == ACTUAL && span.style.fg == Some(theme::GOLD)) {
                mark.style = mark.style.bg(theme::tint(theme::GOLD));
            }
        }
        lines.push(row);
        if let Some(step) = step.filter(|_| plan.hung == Some(i)) { lines.push(reason_line(step, icon, i == cursor, width)); }
    }
    if let Some(step) = step.filter(|step| visible.is_empty() && !step.rows.is_empty()) {
        let query = step.query.as_deref().unwrap_or_default();
        lines.push(select::indented(Line::styled(select::clip(&format!("Sin coincidencias para «{query}»"), text), quiet.add_modifier(Modifier::ITALIC))));
    }
    // What is said under the rows stays at the bottom while a search narrows them.
    let under = usize::from(plan.inner.height).saturating_sub(plan.foot.len());
    while lines.len() < under { lines.push(Line::default()); }
    let current = step.and_then(ModelStep::current);
    lines.extend(plan.foot.iter().map(|foot| match foot {
        Foot::Gap => Line::default(),
        Foot::Quiet(line) => select::indented(Line::styled(line.clone(), quiet)),
        Foot::Plain(line) => select::indented(Line::styled(line.clone(), Style::new().fg(theme::TEXT))),
        Foot::Loud(line) => select::indented(Line::styled(line.clone(), Style::new().fg(theme::AMBER))),
        Foot::Note => select::indented(Line::styled(select::clip(current.map_or("", |row| row.note.as_str()), text), quiet)),
        Foot::Efforts => {
            let said = step.zip(current).map(|(step, row)| efforts_text(step.engine, row)).unwrap_or_default();
            let efforts = labelled(&select::clip(&said, text), EFFORTS_LABEL, quiet, Style::new().fg(theme::TEXT));
            launch_band(efforts, accent.unwrap_or(theme::LAVENDER), theme::CANVAS)
        }
    }));
    let place = (shown.len() < visible.len()).then(|| (visible.iter().position(|&i| i == cursor).map_or(1, |at| at + 1), visible.len()));
    let block = select::frame(&title(picker), &picker.keys(), place, area.width, accent);
    dim_backdrop(frame.buffer_mut(), body);
    cast_shadow(frame.buffer_mut(), body, area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
    let rows_from = plan.inner.y.saturating_add(u16::try_from(plan.head.len()).unwrap_or(u16::MAX));
    if plan.sample > 0 {
        if let Some(level) = picker.choices.last() {
            for (&i, y) in shown.iter().zip(rows_from..plan.inner.bottom()) {
                let Some(tones) = theme::palette_tones(&level.items[i].label) else { continue };
                let x = plan.inner.x + row_width as u16 + 1;
                draw_palette(frame.buffer_mut(), x, y, plan.sample - 2, tones);
            }
        }
    }
    select::thumb(frame.buffer_mut(), area, rows_from, top, shown.len(), visible.len());
}

/// Paint after the selection bar. Every swatch belongs to its own palette, not the one under the cursor.
fn draw_palette(buf: &mut Buffer, x: u16, y: u16, width: usize, tones: &theme::Tones) {
    let chip = if width == 11 { 2 } else { 1 };
    let sky = width - 2 * chip;
    for i in 0..width {
        let colour = if i < sky {
            super::scene::ramp(&tones.sky, i as f64 / (sky - 1) as f64)
        } else if i < sky + chip {
            tones.accent
        } else {
            tones.accent2
        };
        let at = x + i as u16;
        buf[(at, y)].set_symbol(" ").set_bg(colour);
        theme::keep(at, y, None, Some(colour));
    }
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
            let note = if note.is_empty() { String::new() } else { format!(" · {}", note.trim_end_matches(" · ")) };
            assert_eq!(picker.row_text(i).split_off(if i == 0 { super::super::tree::CURSOR.len() } else { 2 }), format!("{engine} · ● {AVAILABLE}{note}"));
        }
    }
}

/// What the provider picker says of an engine's state (`Disponible`, its reason, «Disponibilidad no comprobada.»): the
/// words the key selector shows beside each engine.
pub(super) fn state_word(c: &EngineCapability) -> String {
    row(c).word
}
