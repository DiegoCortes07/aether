//! Grounding a handoff (handoffs-con-contexto S1, S2): the model only names another agent and says how its work crosses
//! the mission. What the handoff then says of that agent comes from AETHER's own records, and an agent AETHER cannot
//! find is never mentioned. A child of `tools_tests`, for its rig (a fake terminal host and a real repository).
use std::path::Path;

use super::super::tools::{Mission, MissionRequest};
use super::super::worktree::Plan;
use super::*;
use crate::aether::edit::handoff::{HandoffBrief, HandoffStore, ProjectFacts, RelatedAgent, RelatedClaim, RELATED_INTRO};
use crate::persistence::MissionBrief;

/// How the confirmation card labels what it says of the other agents.
const CARD_LABEL: &str = "Otros agentes que mencionará el encargo";
const UNKNOWN: &str = "no lo identifico entre los agentes que conozco";

/// A mission of this run as AETHER records it at its launch: where it works, its agent and what it was asked.
fn mission(r: &Rig, id: &str, slug: &str, asked: &str) -> Mission {
    let plan = Plan { repo: r.t.repo.clone(), path: r.t.root.join("proj-worktrees").join(slug), branch: format!("aether/{slug}-{id}"), slug: slug.into(),
        commit_base: "a".repeat(40), source_branch: Some("main".into()), folder_reason: None };
    let request = MissionRequest { web_policy: crate::aether::mission_web::Policy::No, id: id.into(), plan, program: "claude".into(), label: "Claude Code".into(), reason: "r".into(), task: asked.into(),
        note: None, launch: Default::default(), recommended: None, in_words: true, motive: None, shared_images: Vec::new() };
    Mission { request, hosted: String::new(), started_ms: 1, settled: None, failed: None, merged: None, discarded: false, settled_ms: None, ready: None }
}

fn claim(agent: &str, relation: &str) -> RelatedClaim { RelatedClaim { agent: agent.into(), relation: relation.into() } }

/// What the model claims, grounded for a new mission of the rig's repository.
fn grounded(r: &Rig, claims: Vec<RelatedClaim>) -> HandoffBrief {
    let plan = Plan { repo: r.t.repo.clone(), path: r.t.root.join("proj-worktrees").join("nueva"), branch: "aether/nueva-1a2b3c".into(), slug: "nueva".into(),
        commit_base: "b".repeat(40), source_branch: Some("main".into()), folder_reason: None };
    r.aether.ground_brief(HandoffBrief { objective: "Una misión nueva".into(), related: claims, ..Default::default() }, &plan)
}

/// What the last confirmation card says under `label`.
fn card_part(r: &Rig, label: &str) -> Option<String> {
    r.events.lock().unwrap().iter().rev().find_map(|event| match event {
        AetherEvent::Confirm { parts, .. } => Some(parts.iter().find(|part| part.label == label).map(|part| part.text.clone())),
        _ => None,
    }).flatten()
}

#[test]
fn grounding_says_where_the_mission_works_from_its_own_plan() {
    let r = rig();
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let (repo, tree) = (Path::new("work").join("Aether"), Path::new("work").join("Aether-worktrees").join("arranque-tui"));
    let plan = Plan { repo: repo.clone(), path: tree.clone(), branch: "aether/arranque-tui-1a2b3c".into(), slug: "arranque-tui".into(),
        commit_base: "55f6310a1b2c3d4e5f60718293a4b5c6d7e8f901".into(), source_branch: Some("main".into()), folder_reason: None };
    let brief = r.aether.ground_brief(HandoffBrief { objective: "Mejorar el arranque".into(), ..Default::default() }, &plan);
    assert_eq!(brief.project, Some(ProjectFacts::Worktree { name: "Aether".into(), repo: text(&repo), branch: "aether/arranque-tui-1a2b3c".into(),
        source_branch: Some("main".into()), base: "55f6310".into(), worktree: text(&tree) }));
    assert!(brief.agents.is_empty() && brief.unresolved.is_empty());
    // A folder mission has no repository, branch or base commit: only its folder.
    let folder = Path::new("work").join("notas");
    let brief = r.aether.ground_brief(HandoffBrief::default(), &Plan::folder(folder.clone(), "notas"));
    assert_eq!(brief.project, Some(ProjectFacts::Folder { name: "notas".into(), path: text(&folder) }));
}

// The two candidates of a comparison receive the same assignment: what is said of the project is what they share,
// never the branch or the folder of one of them.
#[test]
fn the_candidates_of_a_comparison_are_grounded_in_what_they_share() {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let repo = Path::new("work").join("Aether");
    let shared = |slug: &str| {
        let plan = Plan { repo: repo.clone(), path: Path::new("work").join("Aether-worktrees").join(slug), branch: format!("aether/{slug}-1a2b3c"), slug: slug.into(),
            commit_base: "55f6310a1b2c3d4e5f60718293a4b5c6d7e8f901".into(), source_branch: Some("main".into()), folder_reason: None };
        Aether::ground_shared_brief(HandoffBrief { objective: "Corrige el menú".into(), ..Default::default() }, &plan)
    };
    let (a, b) = (shared("menu-a"), shared("menu-b"));
    assert_eq!(a.project, Some(ProjectFacts::Shared { name: "Aether".into(), repo: text(&repo), source_branch: Some("main".into()), base: "55f6310".into() }));
    assert_eq!(a.project, b.project);
    assert!(a.agents.is_empty() && a.unresolved.is_empty());
}

#[test]
fn a_claim_about_a_mission_of_this_run_is_grounded_in_what_aether_recorded_of_it() {
    let r = rig();
    let running = mission(&r, "0a1b2c", "cache-de-sesion", "Ordenar la caché de sesión");
    let mut settled = mission(&r, "1b2c3d", "indice", &"Reconstruir el índice de búsqueda ".repeat(20));
    settled.settled = Some("terminó".into());
    let mut merged = mission(&r, "2c3d4e", "menu", "Aclarar el menú");
    (merged.settled, merged.merged) = (Some("terminó".into()), Some("c".repeat(40)));
    let mut discarded = mission(&r, "3d4e5f", "prueba", "Probar otra idea");
    discarded.discarded = true;
    r.aether.missions.lock().unwrap().extend([running.clone(), settled.clone(), merged.clone(), discarded]);
    // Named by slug or by id. Its program, branch, folder, state and what it was asked are AETHER's, never the model's.
    let brief = grounded(&r, vec![claim("cache-de-sesion", "Ambos tocan src/session.rs"), claim("1b2c3d", "Usa su índice"),
        claim("menu", "Mismo módulo"), claim("prueba", "La misma idea")]);
    let record = |m: &Mission, state: &str| vec!["Claude Code".to_owned(), format!("rama `{}`", m.request.plan.branch),
        format!("carpeta `{}`", m.request.plan.path.to_string_lossy()), state.to_owned()];
    assert_eq!(brief.agents, [
        RelatedAgent { said: "cache-de-sesion".into(), name: "cache-de-sesion".into(), record: record(&running, "en curso"),
            objective: Some("Ordenar la caché de sesión".into()), relation: "Ambos tocan src/session.rs".into() },
        RelatedAgent { said: "1b2c3d".into(), name: "indice".into(),
            record: record(&settled, "según el registro de AETHER: terminó; su rama no consta integrada"),
            objective: Some(crate::assistant::clean(&settled.request.task, 300)), relation: "Usa su índice".into() },
        RelatedAgent { said: "menu".into(), name: "menu".into(), record: record(&merged, "ya integrada"),
            objective: Some("Aclarar el menú".into()), relation: "Mismo módulo".into() },
    ]);
    assert_eq!(brief.agents[1].objective.as_ref().unwrap().chars().count(), 300, "what it was asked is cut at 300 characters");
    // A mission the user discarded has no branch or folder left to coordinate with.
    assert_eq!(brief.unresolved, [("prueba".to_owned(), "descartada".to_owned())]);
}

#[test]
fn a_claim_about_a_saved_mission_counts_only_while_its_folder_still_exists() {
    let r = rig();
    let save = |id: &str, slug: &str, folder: &Path| r.memory.mission_brief_save(&MissionBrief { id: id.into(), created_ms: 1, slug: slug.into(),
        branch: format!("aether/{slug}-{id}"), worktree: folder.to_string_lossy().into_owned(), objective: "Reconstruir el índice".into(), why: None }).unwrap();
    save("4e5f6a", "indice-viejo", &r.t.repo);
    save("5f6a7b", "borrada", &r.t.root.join("ya-no-existe"));
    let brief = grounded(&r, vec![claim("indice-viejo", "Parte de su índice"), claim("5f6a7b", "Mismo módulo")]);
    // AETHER does not know how far a mission of an earlier run got, and says only that.
    assert_eq!(brief.agents, [RelatedAgent { said: "indice-viejo".into(), name: "indice-viejo".into(),
        record: vec!["rama `aether/indice-viejo-4e5f6a`".to_owned(), format!("carpeta `{}`", r.t.repo.to_string_lossy()), "de una ejecución anterior de AETHER".to_owned()],
        objective: Some("Reconstruir el índice".into()), relation: "Parte de su índice".into() }]);
    assert_eq!(brief.unresolved, [("5f6a7b".to_owned(), UNKNOWN.to_owned())]);
}

#[test]
fn a_claim_about_a_terminal_of_the_host_is_named_as_aether_lists_it() {
    let r = rig();
    let terminal = |alive: bool| Some(vec![SessionInfo { id: "n7".into(), program: "codex".into(), title: "t".into(), cwd: "otro-proyecto".into(),
        linked_session_id: None, started_ms: 2, alive, exit_code: None, idle_ms: Some(0), agents: vec![] }]);
    *r.host.sessions.lock().unwrap() = terminal(true);
    let brief = grounded(&r, vec![claim("t-n7", "Espera este cambio")]);
    assert_eq!(brief.agents, [RelatedAgent { said: "t-n7".into(), name: "«terminal t-n7 · codex · otro-proyecto»".into(), record: vec!["en curso".to_owned()],
        objective: None, relation: "Espera este cambio".into() }]);
    assert!(brief.unresolved.is_empty());
    // A terminal that already closed is not an agent at work: named by its ref or by its bare id, the handoff says so.
    *r.host.sessions.lock().unwrap() = terminal(false);
    for said in ["t-n7", "n7"] {
        let brief = grounded(&r, vec![claim(said, "Espera este cambio")]);
        assert_eq!(brief.agents.iter().map(|agent| agent.record.clone()).collect::<Vec<_>>(), [vec!["su terminal ya cerró".to_owned()]], "{said}: {:?}", brief.unresolved);
    }
}

// At most five agents are mentioned. A claim AETHER cannot ground does not use up one of the five, and one past them is
// said on the card with its reason, never dropped in silence.
#[test]
fn only_mentioned_agents_count_towards_the_five_and_the_rest_are_said_on_the_card() {
    let r = rig();
    let slugs = ["cache", "indice", "menu", "avisos", "pagos", "informes"];
    r.aether.missions.lock().unwrap().extend(slugs.iter().enumerate().map(|(at, slug)| mission(&r, &format!("0a1b2{at}"), slug, "Otra misión")));
    let mut claims: Vec<RelatedClaim> = (0..5).map(|i| claim(&format!("fantasma-{i}"), "Dice que existe")).collect();
    claims.extend(slugs.iter().map(|slug| claim(slug, "Mismo módulo")));
    let brief = grounded(&r, claims);
    assert_eq!(brief.agents.iter().map(|agent| agent.name.as_str()).collect::<Vec<_>>(), &slugs[..5], "the five AETHER knows, after five it does not");
    assert_eq!(brief.unresolved.len(), 6, "{:?}", brief.unresolved);
    assert_eq!(brief.unresolved.last(), Some(&("informes".to_owned(), "el encargo menciona hasta cinco agentes".to_owned())));
}

// A mission's agent is also listed as a terminal of the host (`t-…`): named that way it is still the mission, with what
// AETHER recorded of it, and the same agent named again by its slug is not said twice.
#[test]
fn a_mission_named_by_its_terminal_is_grounded_in_the_missions_own_record() {
    let r = rig();
    let mut hosted = mission(&r, "0a1b2c", "cache-de-sesion", "Ordenar la caché de sesión");
    hosted.hosted = "n7".into();
    *r.host.sessions.lock().unwrap() = Some(vec![SessionInfo { id: "n7".into(), program: "claude".into(), title: "t".into(),
        cwd: hosted.request.plan.path.to_string_lossy().into_owned(), linked_session_id: None, started_ms: 2, alive: true,
        exit_code: None, idle_ms: Some(0), agents: vec![] }]);
    r.aether.missions.lock().unwrap().push(hosted.clone());
    let brief = grounded(&r, vec![claim("t-n7", "Ambos tocan src/session.rs"), claim("cache-de-sesion", "La misma, por su nombre")]);
    assert_eq!(brief.agents, [RelatedAgent { said: "t-n7".into(), name: "cache-de-sesion".into(),
        record: vec!["Claude Code".to_owned(), format!("rama `{}`", hosted.request.plan.branch),
            format!("carpeta `{}`", hosted.request.plan.path.to_string_lossy()), "en curso".to_owned()],
        objective: Some("Ordenar la caché de sesión".into()), relation: "Ambos tocan src/session.rs".into() }]);
    assert!(brief.unresolved.is_empty());
}

#[test]
fn a_mission_restarted_or_taken_over_reports_the_live_terminal_instead_of_the_stale_record() {
    let r = rig();
    let mut restarted = mission(&r, "0a1b2c", "cache-de-sesion", "Ordenar la caché de sesión");
    restarted.hosted = "n7".into();
    let mut stale = mission(&r, "1b2c3d", "indice", "Reconstruir el índice de búsqueda");
    stale.request.program = "agy".into();
    stale.request.label = "Antigravity CLI".into();
    stale.hosted = "n1".into();
    stale.settled = Some("el agente terminó (código 0)".into());
    let other = mission(&r, "2c3d4e", "menu", "Aclarar el menú");
    r.aether.missions.lock().unwrap().extend([restarted.clone(), stale.clone(), other]);
    // n7 was restarted and now runs Codex; in the settled mission's folder a different live terminal works now.
    *r.host.sessions.lock().unwrap() = Some(vec![
        SessionInfo { id: "n7".into(), program: "codex".into(), title: "t".into(),
            cwd: restarted.request.plan.path.to_string_lossy().into_owned(), linked_session_id: None, started_ms: 2, alive: true,
            exit_code: None, idle_ms: Some(0), agents: vec![] },
        SessionInfo { id: "n2".into(), program: "codex".into(), title: "t".into(),
            cwd: stale.request.plan.path.to_string_lossy().into_owned(), linked_session_id: None, started_ms: 3, alive: true,
            exit_code: None, idle_ms: Some(0), agents: vec![] },
    ]);
    let brief = grounded(&r, vec![claim("cache-de-sesion", "Ambos tocan src/session.rs"), claim("indice", "Usa su índice")]);
    let record = |m: &Mission, program: &str, state: &str| vec![program.to_owned(), format!("rama `{}`", m.request.plan.branch),
        format!("carpeta `{}`", m.request.plan.path.to_string_lossy()), state.to_owned()];
    assert_eq!(brief.agents, [
        RelatedAgent { said: "cache-de-sesion".into(), name: "cache-de-sesion".into(),
            record: record(&restarted, "Claude Code (su terminal actual usa codex)", "en curso"),
            objective: Some("Ordenar la caché de sesión".into()), relation: "Ambos tocan src/session.rs".into() },
        RelatedAgent { said: "indice".into(), name: "indice".into(),
            record: record(&stale, "Antigravity CLI", "otra terminal (codex) trabaja ahora en esa carpeta; el registro de esta misión puede estar desactualizado"),
            objective: Some("Reconstruir el índice de búsqueda".into()), relation: "Usa su índice".into() },
    ]);
    assert!(!brief.agents[1].record.iter().any(|part| part.contains("terminó")), "a live takeover is not hidden behind a stale finished state");
}

#[test]
fn a_repeated_agent_a_claim_with_no_relation_and_an_unknown_name_are_not_mentioned() {
    let r = rig();
    r.aether.missions.lock().unwrap().push(mission(&r, "0a1b2c", "cache-de-sesion", "Ordenar la caché de sesión"));
    let brief = grounded(&r, vec![claim("cache-de-sesion", "Ambos tocan src/session.rs"), claim("0a1b2c", "La misma, por su id"),
        claim("t-9", "  "), claim("fantasma", "Dice que existe")]);
    let mentioned: Vec<(&str, &str)> = brief.agents.iter().map(|agent| (agent.said.as_str(), agent.relation.as_str())).collect();
    assert_eq!(mentioned, [("cache-de-sesion", "Ambos tocan src/session.rs")], "the first claim that names an agent wins");
    assert_eq!(brief.unresolved, [("t-9".to_owned(), "sin relación declarada".to_owned()), ("fantasma".to_owned(), UNKNOWN.to_owned())]);
}

#[test]
fn a_chat_mission_mentions_the_related_agent_aether_knows_and_the_card_says_who() {
    use serde_json::json;
    let r = rig();
    let store = HandoffStore::new(r.t.root.join(".handoffs"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    let other = mission(&r, "0a1b2c", "cache-de-sesion", "Ordenar la caché de sesión");
    r.aether.missions.lock().unwrap().push(other.clone());
    r.model(&[call("dispatch_mission", json!({"repo": r.repo(), "program": "claude", "task": "arregla el login", "slug": "login", "handoff": {
        "objective": "Arreglar el login", "related_agents": [
            {"agent": "cache-de-sesion", "relation": "Ambos tocan src/session.rs"},
            {"agent": "fantasma", "relation": "Dice que existe"}]}}))]);
    let proposal = r.aether.say("Encarga a un agente arreglar el login").unwrap().reply;
    assert!(proposal.starts_with("Para esto necesito tu OK"), "{proposal}");
    // Before the yes: who the handoff will mention and how, and who it will not and why.
    assert_eq!(card_part(&r, CARD_LABEL), Some(format!("cache-de-sesion: Ambos tocan src/session.rs\nNo mencionaré a «fantasma»: {UNKNOWN}")));
    let console = r.aether.console_events();
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho. Creé el worktree"), "{approved}");
    // The card of the mission already says an ordinary launch, with a handoff or without one: the chat is told which reply repeats it.
    assert!(console.try_iter().any(|message| matches!(message, crate::aether::ConsoleMessage::LaunchEcho { text, .. } if text == approved)), "{approved}");
    let launched = r.memory.mission_briefs().into_iter().find(|brief| brief.slug == "login").expect("the mission was recorded");
    let md = std::fs::read_to_string(store.path_for(&launched.id).unwrap()).unwrap();
    let base = git(&r.t.repo, &["rev-parse", "HEAD"]);
    assert!(md.contains(&format!("## project\n\n- Repositorio: proj (`{}`).\n- Tu rama `{}` parte de `main` en el commit `{}`; trabajas en `{}`.\n\n## related_agents\n\n{RELATED_INTRO}\n\n",
        r.repo(), launched.branch, &base[..7], launched.worktree)), "{md}");
    assert!(md.contains(&format!("\n\n- cache-de-sesion (Claude Code; rama `{}`; carpeta `{}`; en curso)\n  Su encargo: Ordenar la caché de sesión\n  Cruce con este encargo: Ambos tocan src/session.rs\n\n## constraints\n",
        other.request.plan.branch, other.request.plan.path.to_string_lossy())), "{md}");
    assert!(!md.contains("fantasma"), "an agent AETHER does not know is never mentioned: {md}");
}

#[test]
fn related_agents_written_next_to_a_bare_task_reach_the_card_too() {
    use serde_json::json;
    let r = rig();
    *r.aether.handoff_store.lock().unwrap() = Some(HandoffStore::new(r.t.root.join(".handoffs")));
    r.model(&[call("dispatch_mission", json!({"repo": r.repo(), "program": "claude", "task": "arregla el login", "slug": "login",
        "related_agents": [{"agent": "fantasma", "relation": "Dice que existe"}]}))]);
    let proposal = r.aether.say("Encarga a un agente arreglar el login").unwrap().reply;
    assert!(proposal.starts_with("Para esto necesito tu OK"), "{proposal}");
    assert_eq!(card_part(&r, CARD_LABEL), Some(format!("No mencionaré a «fantasma»: {UNKNOWN}")));
}

// The same call with the task in the user's own words: nothing else would send it through the handoff, and the claim
// would be dropped with nothing said.
#[test]
fn related_agents_next_to_a_task_that_repeats_the_request_still_reach_the_card() {
    use serde_json::json;
    let r = rig();
    *r.aether.handoff_store.lock().unwrap() = Some(HandoffStore::new(r.t.root.join(".handoffs")));
    r.model(&[call("dispatch_mission", json!({"repo": r.repo(), "program": "claude", "task": "arreglar el login", "slug": "login",
        "related_agents": [{"agent": "fantasma", "relation": "Dice que existe"}]}))]);
    r.aether.say("Encarga a un agente arreglar el login").unwrap();
    assert_eq!(card_part(&r, CARD_LABEL), Some(format!("No mencionaré a «fantasma»: {UNKNOWN}")), "the claim was dropped with nothing said");
}
