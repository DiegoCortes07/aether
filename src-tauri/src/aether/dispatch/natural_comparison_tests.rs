use super::*;
use crate::aether::edit::handoff::HandoffStore;

const REQUEST: &str = "quiero hacer un diseno visual de x. manda 2 agentes para ver quien lo hace mejor";

#[test]
fn comparison_natural_suggest_edit_and_confirm_once() {
    let r = rig_with_project_root(true);
    let store = HandoffStore::new(r.t.root.join("runtime"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    let ask = r.aether.say(REQUEST).unwrap().reply;
    assert!(ask.contains("opus") && ask.contains("gpt-6.2-astra") && ask.contains("diseno visual de x"), "{ask}");
    let menu = r.aether.say("Ver modelos").unwrap().reply;
    assert!(menu.contains("Modelos disponibles") && menu.contains("opus"), "{menu}");
    let changed = r.aether.say("Cambia el primero por sonnet").unwrap().reply;
    assert!(changed.contains("sonnet") && changed.contains("gpt-6.2-astra"), "{changed}");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    let answer = r.aether.say("Dale.").unwrap().reply;
    let briefs = r.memory.mission_briefs();
    assert_eq!(briefs.len(), 2, "{answer}");
    assert_eq!(briefs[0].objective, briefs[1].objective);
    assert!(briefs[0].objective.contains("diseno visual de x"));
    assert!(!briefs[0].objective.contains("manda 2 agentes"));
    assert_ne!(briefs[0].worktree, briefs[1].worktree);
    let launches = r.host.launches.lock().unwrap().clone();
    assert_eq!(launches.len(), 2);
    assert!(launches[0].contains("sonnet") && launches[1].contains("gpt-6.2-astra"), "{launches:?}");
    assert!(r.script.prompts.lock().unwrap().is_empty());
}

#[test]
fn comparison_natural_asks_for_repo_and_preserves_brief_without_launch() {
    let r = rig();
    let prompt = r.aether.say("Rediseña el menú. Envía dos agentes para comparar sus propuestas.").unwrap().reply;
    assert!(prompt.contains("repositorio"), "{prompt}");
    let ask = r.aether.say(&format!("en \"{}\"", r.repo())).unwrap().reply;
    assert!(ask.contains("Rediseña el menú") && ask.contains("opus"), "{ask}");
    let edited = r.aether.say("Usa sonnet y gpt-6.2-astra").unwrap().reply;
    assert!(edited.contains("sonnet") && edited.contains("gpt-6.2-astra"), "{edited}");
    r.aether.say("no").unwrap();
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.memory.mission_comparisons().is_empty());
    assert!(!r.t.root.join("proj-worktrees").exists());
}

#[test]
fn comparison_natural_invalid_revision_revokes_old_approval() {
    let r = rig_with_project_root(true);
    let ask = r.aether.say(REQUEST).unwrap().reply;
    assert!(ask.contains("opus"), "{ask}");
    let response = r.aether.say("Usa opus y opus").unwrap().reply;
    assert!(response.contains("distintos"), "{response}");
    r.aether.say("Dale.").unwrap();
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.memory.mission_comparisons().is_empty());
}
