use super::super::router::recommend;
use super::*;
use crate::assistant::benchmarks::{inject, Board};

const WEB: &str = "arregla el CSS de la pantalla";
const DOCS: &str = "documenta el README";

fn program(id: &str, label: &str) -> ProgramInfo {
    ProgramInfo { id: id.into(), label: label.into(), available: true, can_resume: false }
}

fn profile(name: &str, orchestrator: &str) -> ProfileInfo {
    ProfileInfo { name: name.into(), orchestrator_model: Some(orchestrator.into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: false }
}

fn means(programs: &[&str]) -> Means {
    let label = |id: &str| match id { "claude" => "Claude Code", "codex" => "Codex", "agy" => "Antigravity CLI", "gentle-shell" => "Gentle Shell", _ => "OpenCode" }.to_owned();
    Means { programs: programs.iter().map(|id| program(id, &label(id))).collect(), ..Means::default() }
}

fn every() -> Means { means(&["claude", "codex", "agy", "gentle-shell", "opencode"]) }

/// The program and the model of each of the best answers to `task`.
fn best(task: &str, means: &Means) -> Vec<(String, String)> {
    recommend(task, means).unwrap().top.into_iter().map(|p| (p.program, p.model.unwrap_or_default())).collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

#[test]
fn the_three_best_answers_come_from_every_agent_and_change_with_the_work() {
    let web = ["GPT-6.2 Astra", "Claude Opus 5.5", "Gemini 4 Neon"];
    // Gemini is clearly ahead in writing: by only a place or two it would be a near tie, which the user's order settles.
    let writing = ["Gemini 4 Neon", "Other One 1", "Other Two 1", "Other Three 1", "GPT-6.1 Terra", "Claude Opus 5.5"];
    let _boards = inject(&[(Board::Web, &web), (Board::Agent, &web), (Board::Writing, &writing)]);
    assert_eq!(best(WEB, &every()), pairs(&[("claude", "claude-opus-5-6"), ("codex", "gpt-6.2-astra"), ("agy", "gemini-4-neon-high")]),
        "a near tie goes to the agent the user puts first");
    assert_eq!(best(DOCS, &every()), pairs(&[("agy", "gemini-4-neon-medium"), ("claude", "claude-opus-5-6"), ("codex", "gpt-6.1-terra")]));
}

#[test]
fn clearly_better_results_win_over_the_order_of_the_agents() {
    let web = ["GPT-6.2 Astra", "Other One 1", "Other Two 1", "Other Three 1", "Other Four 1", "Claude Opus 5.5"];
    let _boards = inject(&[(Board::Web, &web), (Board::Agent, &web)]);
    let r = recommend(WEB, &every()).unwrap();
    assert_eq!((r.program.as_str(), r.top[0].why.as_str()), ("codex", "1.º en Arena WebDev y 1.º en Arena Agent"));
    assert!(r.reason.starts_with("Codex: el encargo es de interfaz (UI, TUI o frontend); GPT-6.2-Astra, 1.º en"), "{}", r.reason);
}

#[test]
fn a_short_quota_moves_an_agent_down_and_an_empty_one_takes_it_out() {
    let with = |claude: Option<f64>| Means { quota: QuotaRemaining { claude, ..QuotaRemaining::default() }, ..every() };
    assert_eq!(best(WEB, &with(None))[0].0, "claude", "no reading is not an empty quota");
    assert_eq!(best(WEB, &with(Some(80.0)))[0].0, "claude");
    assert_eq!(best(WEB, &with(Some(12.0)))[0].0, "codex");
    let low = recommend(WEB, &Means { programs: means(&["claude", "codex"]).programs, ..with(Some(12.0)) }).unwrap();
    assert_eq!(low.program, "codex");
    let claude = low.top.iter().find(|p| p.program == "claude").expect("still one of the three");
    assert!(claude.why.ends_with("; poca cuota: queda 12 %"), "{}", claude.why);
    assert!(best(WEB, &with(Some(0.0))).iter().all(|(program, _)| program != "claude"));
    // With nothing else to start it is still what there is.
    let only = Means { programs: means(&["claude"]).programs, ..with(Some(0.0)) };
    let r = recommend(WEB, &only).unwrap();
    assert!(r.program == "claude" && r.top.len() == 1 && r.top[0].why.ends_with("; sin cuota ahora"), "{:?}", r.top);
}

#[test]
fn a_preferred_agent_cannot_hide_a_newer_opus_behind_its_saved_profile() {
    let mut all = every();
    all.profiles = vec![profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-5")];
    let task = "implementa el parser en Rust con TDD";
    let r = recommend(task, &all).unwrap();
    assert_eq!(r.program, "claude");
    assert_eq!(r.top.iter().map(|p| p.program.as_str()).collect::<Vec<_>>(), ["claude", "codex", "agy"]);
    assert_eq!(r.top[0].model.as_deref(), Some("claude-opus-5-6"));
    assert!(r.top[0].estimated && r.top[0].why.contains("se estima por Claude Opus 5.5"));

    // The picker still offers the older profile, and naming its agent respects the saved model.
    let agents = router::ranked(task, &all);
    assert_eq!((agents[0].program.as_str(), agents[1].program.as_str()), ("claude", "gentle-shell"));
    let named = router::choose("gentle-shell", task, &all).unwrap();
    assert_eq!(named.top[0].model.as_deref(), Some("claude-bridge/claude-opus-5-5"));
}

#[test]
fn one_model_is_one_answer_whoever_runs_it() {
    let mut all = every();
    all.profiles = vec![profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-6")];
    let top = recommend("implementa el parser en Rust con TDD", &all).unwrap().top;
    assert_eq!(top.iter().map(|p| p.program.as_str()).collect::<Vec<_>>(), ["gentle-shell", "codex", "agy"], "Opus through Gentle Shell, the first agent for backend work");
    assert_eq!((top[0].name.as_str(), top[0].profile.as_deref(), top[0].effort.as_deref()),
        ("perfil opus-sonnet-deepseek (Claude Opus 5.6)", Some("opus-sonnet-deepseek"), Some("medium")));
}

#[test]
fn a_maker_takes_two_of_the_three_places_at_most_unless_it_is_alone() {
    let order = ["Claude Opus 5.5", "Claude Fable 5.2", "Claude Sonnet 5.5", "Claude Haiku 5.5", "GPT-6.2 Astra"];
    let _boards = inject(&[(Board::Web, &order), (Board::Agent, &order)]);
    let names = |means: &Means| best(WEB, means).into_iter().map(|(_, model)| model).collect::<Vec<_>>();
    assert_eq!(names(&every()), ["claude-opus-5-6", "claude-fable-5-2", "gpt-6.2-astra"]);
    assert_eq!(names(&means(&["claude"])), ["claude-opus-5-6", "claude-fable-5-2", "claude-sonnet-5-5"]);
}

#[test]
fn an_older_version_never_takes_the_place_of_another_line() {
    let order = ["Claude Opus 5.5", "Claude Opus 5", "Claude Opus 4.8", "Claude Haiku 5.5"];
    let _boards = inject(&[(Board::Web, &order), (Board::Agent, &order)]);
    assert_eq!(best(WEB, &means(&["claude"])), pairs(&[("claude", "claude-opus-5-6"), ("claude", "claude-haiku-5-5")]));
}

#[test]
fn an_agent_without_results_fills_a_free_place_and_says_so() {
    let top = recommend(WEB, &means(&["opencode", "codex"])).unwrap().top;
    assert_eq!(top.iter().map(|p| p.program.as_str()).collect::<Vec<_>>(), ["codex", "codex", "codex"]);
    let top = recommend(WEB, &means(&["opencode"])).unwrap().top;
    assert_eq!((top.len(), top[0].model.as_deref(), top[0].name.as_str()), (1, None, ""));
    assert!(top[0].why.contains("no hay resultados públicos"), "{}", top[0].why);
}

#[test]
fn an_estimated_result_is_marked() {
    use crate::assistant::discovery::{inject, Found, Source};
    let _codex = inject(Source::Codex, vec![Found { id: "gpt-6.3-astra".into(), display: None, efforts: None, default_effort: None }]);
    let top = recommend(WEB, &means(&["codex"])).unwrap().top;
    assert!(top[0].estimated && top[0].why.contains("se estima por GPT-6.2 Astra"), "{:?}", top[0]);
}

#[test]
fn a_named_gentle_shell_offers_its_profiles_in_the_order_of_the_document() {
    let mut all = means(&["gentle-shell"]);
    all.profiles = vec![profile("deepseek-only", "deepseek/deepseek-v4-pro"), profile("astra-deepseek-hybrid", "openai-codex/gpt-6.2-astra"),
        profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-5"), profile("mine", "openai-codex/gpt-6.2-astra")];
    let names = |means: &Means| super::super::router::choose("gentle-shell", "implementa el parser en Rust con TDD", means).unwrap().top
        .into_iter().map(|p| p.profile.unwrap()).collect::<Vec<_>>();
    assert_eq!(names(&all), ["opus-sonnet-deepseek", "astra-deepseek-hybrid", "deepseek-only"]);
    all.quota.claude = Some(5.0);
    assert_eq!(names(&all), ["astra-deepseek-hybrid", "deepseek-only"], "a profile whose provider is low is not offered");
}
