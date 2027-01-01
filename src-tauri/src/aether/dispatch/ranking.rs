//! The best answers to «who should do this?», across every agent at once: each is an agent with a model (or, for Gentle
//! Shell, a profile), and the first three are what is recommended. Pure: what the machine has goes in (`Means`).
//!
//! What decides, in this order of weight (docs/aether-agent-routing-decisions.md, «Qué decide la recomendación»):
//! 1. The public results of the model for that kind of work (`models::weights`), from 0 to 100.
//! 2. The quota its subscription has left: a low one takes `LOW` points away; with none left it goes last.
//! 3. The user's order of agents (`router::order`), worth `PREFERENCE` points at most: it settles what is nearly a tie,
//!    such as which of two agents runs the same model. Within one model line a near tie goes to the newest version.
use super::models::{self, Judged, Role};
use super::router::{self, Kind};
use crate::aether::quota::QuotaRemaining;
use crate::assistant::actions::launch;
use crate::assistant::{benchmarks, model_name, models as catalogue};
use crate::model::Agent;
use crate::terminal::gentle_profiles::{canonical_model, ProfileInfo};
use crate::terminal::protocol::{ProgramInfo, PROGRAM_GENTLE_SHELL};
use std::collections::HashMap;

/// How many answers are recommended.
pub const TOP: usize = 3;
/// Of them, how many may be of the same maker while another one has something to offer.
const PER_MAKER: usize = 2;
/// The points of the first, second… agent of the user's order for the kind of work.
const PREFERENCE: [f64; 4] = [3.0, 2.0, 1.0, 0.5];
const NEAR_TIE: f64 = PREFERENCE[0];
const LOW: f64 = 35.0;
const SPENT: f64 = 200.0;

/// Rank by score, then let the newest version within the tie-break margin of its line's leader represent that line.
/// Delay the older offers rather than promoting the new one past unrelated, better models. Comparing versions inside
/// the score comparator would not give a transitive order across different lines.
pub(super) fn best_first<T>(mut offers: Vec<T>, value: impl Fn(&T) -> f64, model: impl Fn(&T) -> Option<model_name::Name>) -> Vec<T> {
    offers.sort_by(|a, b| value(b).total_cmp(&value(a)));
    let mut lines = HashMap::new();
    for (i, offer) in offers.iter().enumerate() {
        let Some(name) = model(offer) else { continue };
        lines.entry(name.line).or_insert_with(Vec::new).push((i, name.version));
    }

    let mut order: Vec<_> = (0..offers.len()).map(|i| (i, false)).collect();
    for line in lines.values() {
        let (mut winner, mut newest) = line[0];
        let best = value(&offers[winner]);
        for &(i, version) in &line[1..] {
            if best - value(&offers[i]) > NEAR_TIE { break; }
            if version > newest { (winner, newest) = (i, version); }
        }
        // Keep all agents selectable. Older offers follow the winner, in their original order.
        for &(i, _) in line {
            if i == winner { break; }
            order[i] = (winner, true);
        }
    }
    if order.iter().all(|(_, delayed)| !delayed) { return offers; }
    let mut ranked: Vec<_> = order.into_iter().zip(offers).collect();
    ranked.sort_by_key(|(key, _)| *key);
    ranked.into_iter().map(|(_, offer)| offer).collect()
}

/// What there is to do a task with.
#[derive(Debug, Clone, Default)]
pub struct Means {
    /// Every program the host reports, startable or not.
    pub programs: Vec<ProgramInfo>,
    /// The saved Gentle Shell profiles.
    pub profiles: Vec<ProfileInfo>,
    pub quota: QuotaRemaining,
}

/// An agent with the model it would use.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub program: String,
    pub label: String,
    /// The model the launch takes; for Gentle Shell, its profile's orchestrator. `None` when the agent uses its own.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub profile: Option<String>,
    /// What it is called: «GPT-6.3 Astra», «perfil opus-sonnet-deepseek (Claude Opus 5.5)». Empty when the agent uses its own.
    pub name: String,
    /// Its public results for the task and, when it is short, its quota.
    pub why: String,
    /// The results are those of the version before it: no board has this one yet.
    pub estimated: bool,
    value: f64,
}

/// The provider whose quota a program spends; Gentle Shell's are those of its profile, OpenCode reports none.
fn pays(program: &str) -> Option<Agent> {
    match program {
        "claude" => Some(Agent::Claude),
        "codex" => Some(Agent::Codex),
        "agy" => Some(Agent::Agy),
        _ => None,
    }
}

/// The points a short quota takes away, and what is said of it.
fn shortage(left: Option<f64>) -> (f64, Option<String>) {
    match left {
        Some(left) if left <= 0.0 => (SPENT, Some("sin cuota ahora".to_owned())),
        Some(left) => (LOW, Some(format!("poca cuota: queda {left:.0} %"))),
        None => (0.0, None),
    }
}

impl Pick {
    fn new(program: &ProgramInfo, role: Role, preference: f64, judged: Option<(&str, &benchmarks::Score)>, left: Option<f64>) -> Self {
        let (short, quota) = shortage(left);
        let (points, why) = match judged {
            Some((_, score)) => (score.points, models::evidence(role, score)),
            None => (0.0, "usa el modelo que tenga configurado; no hay resultados públicos con los que compararlo".to_owned()),
        };
        Pick {
            program: program.id.clone(), label: program.label.clone(), model: judged.map(|(model, _)| model.to_owned()), effort: None, profile: None,
            name: judged.map(|(model, _)| shown(&program.id, model)).unwrap_or_default(),
            why: [Some(why), quota].into_iter().flatten().collect::<Vec<_>>().join("; "),
            estimated: judged.is_some_and(|(_, score)| score.estimated_from.is_some()),
            value: points + preference - short,
        }
    }

    fn line(&self) -> Option<model_name::Name> {
        model_name::parse(self.model.as_deref()?).map(|(name, _)| name)
    }
}

/// The name of `model` as the catalogue of its program, or of the one that serves it, shows it.
pub(crate) fn shown(program: &str, model: &str) -> String {
    let id = model.rsplit('/').next().unwrap_or(model);
    launch::engine_for(program).into_iter().chain(["claude", "openai", "agy", "deepseek"])
        .find_map(|engine| catalogue::display_name(engine, id)).unwrap_or(id).to_owned()
}

/// What `program` offers for the work, its best first. Gentle Shell offers the saved profiles that suit it, in the order of
/// the document, judged by the model of their orchestrator; a program without a catalogue offers itself.
fn offers(program: &ProgramInfo, role: Role, preference: f64, means: &Means) -> Vec<Pick> {
    if program.id == PROGRAM_GENTLE_SHELL {
        let boards = benchmarks::current();
        let picks: Vec<Pick> = models::suitable_profiles(role, &means.profiles, &means.quota).0.into_iter().map(|profile| {
            let model = profile.orchestrator_model.as_deref().map(canonical_model);
            let score = model.as_deref().and_then(|model| Some((model, boards.score(model, models::weights(role))?)));
            let left = models::profile_providers(profile).into_iter().filter(|a| models::blocks(profile, *a, &means.quota)).filter_map(|a| means.quota.remaining(a)).min_by(f64::total_cmp);
            let pick = Pick::new(program, role, preference, score.as_ref().map(|(model, score)| (*model, score)), left);
            let name = match pick.name.as_str() { "" => format!("perfil {}", profile.name), model => format!("perfil {} ({model})", profile.name) };
            Pick { name, model: model.clone(), effort: profile.orchestrator_thinking.clone(), profile: Some(profile.name.clone()), ..pick }
        }).collect();
        if !picks.is_empty() { return picks; }
    }
    let left = pays(&program.id).filter(|agent| means.quota.is_exhausted(*agent)).and_then(|agent| means.quota.remaining(agent));
    let judged = models::judged(&program.id, role);
    if judged.is_empty() { return vec![Pick::new(program, role, preference, None, left)]; }
    judged.into_iter().map(|Judged { model, score }| {
        let effort = launch::engine_for(&program.id).filter(|engine| !catalogue::effort_is_in_model(engine))
            .and_then(|engine| catalogue::default_effort(engine, model)).map(str::to_owned);
        Pick { effort, ..Pick::new(program, role, preference, Some((model, &score)), left) }
    }).collect()
}

/// Every answer `programs` can give to the work, best first. Equal ones follow the user's order of agents.
pub(super) fn rank<'a>(kind: Kind, role: Role, programs: impl Iterator<Item = &'a ProgramInfo>, means: &Means) -> Vec<Pick> {
    let order = router::order(kind);
    let place = |program: &ProgramInfo| order.iter().position(|id| *id == program.id).unwrap_or(order.len());
    let mut programs: Vec<&ProgramInfo> = programs.collect();
    programs.sort_by_key(|program| place(program));
    let out: Vec<Pick> = programs.into_iter().flat_map(|program| {
        let offers = offers(program, role, PREFERENCE.get(place(program)).copied().unwrap_or_default(), means);
        // Among agents Gentle Shell stands for the profile it would start with; the others are its own alternatives.
        let kept = if program.id == PROGRAM_GENTLE_SHELL { 1 } else { offers.len() };
        offers.into_iter().take(kept)
    }).collect();
    best_first(out, |pick| pick.value, Pick::line)
}

/// The answers to recommend, out of `ranked` (best first): no two of the same line of models (nor an older version of one
/// already there), at most `PER_MAKER` of a maker and none of an unknown model while there are others, and none without quota
/// while there is one with it.
pub(super) fn top(ranked: &[Pick]) -> Vec<Pick> {
    let mut out: Vec<Pick> = Vec::new();
    for spread in [true, false] {
        for pick in ranked {
            if out.len() == TOP { return out; }
            let line = pick.line();
            let twin = out.iter().any(|o| match (&line, o.line()) {
                (Some(a), Some(b)) => a.line == b.line,
                (None, None) => o.program == pick.program && o.profile == pick.profile,
                _ => false,
            });
            let crowded = line.as_ref().is_some_and(|l| out.iter().filter(|o| o.line().is_some_and(|b| b.maker() == l.maker())).count() >= PER_MAKER);
            if twin || (spread && (crowded || line.is_none())) || (pick.value < 0.0 && !out.is_empty()) { continue; }
            out.push(pick.clone());
        }
    }
    // The second round fills what the first left out: what is said to be first must still be the best.
    out.sort_by(|a, b| b.value.total_cmp(&a.value));
    out
}

/// The answers to recommend of a program the user named: its own alternatives.
pub(super) fn top_of(program: &ProgramInfo, role: Role, means: &Means) -> Vec<Pick> {
    let offers = offers(program, role, 0.0, means);
    // The profiles come in the order of the document, which the quota has already been applied to.
    if program.id == PROGRAM_GENTLE_SHELL { return offers.into_iter().take(TOP).collect(); }
    top(&offers)
}

#[cfg(test)]
#[path = "ranking_tests.rs"]
mod tests;
