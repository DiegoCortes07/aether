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
fn comparison_natural_visual_completion_prompts_only_the_selected_merge() {
    let is_verdict = |text: &str| text.contains("Veredicto:") && text.contains("Elegir B");
    let (reported, verdict) = std::sync::mpsc::channel();
    let r = rig_with_sink(true, move |event| {
        if let AetherEvent::Say { text, .. } = event {
            if is_verdict(text) { let _ = reported.send(()); }
        }
    });
    let store = HandoffStore::new(r.t.root.join("runtime"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    // Production calls attach in observer::backend so the terminal watches can report back.
    r.aether.attach();
    // Delivery waits for a quiet input, not an actively printing startup.
    r.host.idle.store(5_000, Ordering::SeqCst);
    let base = git(&r.t.repo, &["rev-parse", "HEAD"]);
    r.aether.say(REQUEST).unwrap();
    r.aether.say("dale").unwrap();
    let pair = r.memory.mission_comparisons().remove(0);
    let briefs = r.memory.mission_briefs();
    for id in &pair.ids {
        let brief = briefs.iter().find(|b| &b.id == id).unwrap();
        let tree = std::path::Path::new(&brief.worktree);
        let handoff = std::fs::read_to_string(store.path_for(id).unwrap()).unwrap();
        assert!(handoff.contains(".preview.png"), "{handoff}");
        std::fs::write(tree.join("README.md"), id).unwrap();
        git(tree, &["commit", "-qam", id]);
    }
    // Do not end an agent before its task was actually submitted.
    assert!(wait_for(|| r.says().iter().filter(|s| s.contains("Ya le pasé la tarea")).count() >= 2), "{:?}", r.says());
    r.host.alive.store(false, Ordering::SeqCst);
    // Both watches read Git before the verdict. Use the fixture's watch budget for
    // that work, then check the recorded events (the observer runs before insertion).
    let budget = Duration::from_millis(r.aether.settle.lock().unwrap().max_ms);
    assert!(verdict.recv_timeout(budget).is_ok(), "{:?}", r.says());
    let reports = || r.says().into_iter().filter(|s| is_verdict(s)).count();
    assert!(wait_for(|| reports() > 0), "{:?}", r.says());
    assert_eq!(reports(), 1);
    let read = r.aether.say("Muéstrame la comparación").unwrap().reply;
    assert!(read.contains("sin captura"), "{read}");
    let improve = r.aether.say("Pedir mejoras").unwrap().reply;
    assert!(improve.contains("Pide mejoras a B:"), "{improve}");
    assert!(read.contains("Veredicto:") && read.contains("Pedir mejoras"), "{read}");
    let proposal = r.aether.say("Me gusta más el segundo, quédate con ese.").unwrap().reply;
    let b = briefs.iter().find(|b| b.id == pair.ids[1]).unwrap();
    assert!(proposal.contains(&b.slug) && proposal.contains("integrar"), "{proposal}");
    assert_eq!(git(&r.t.repo, &["rev-parse", "HEAD"]), base);
    r.aether.say("no").unwrap();
    assert_eq!(git(&r.t.repo, &["rev-parse", "HEAD"]), base);
    for brief in &briefs { assert!(std::path::Path::new(&brief.worktree).exists()); }
    // Only this synthetic Git repository is touched. Choosing B cannot remove A.
    r.aether.say("Elegir B").unwrap();
    let merged = r.aether.say("sí").unwrap().reply;
    assert_eq!(std::fs::read_to_string(r.t.repo.join("README.md")).unwrap(), b.id, "{merged}");
    let discard = r.aether.say("Descarta la otra").unwrap().reply;
    let a = briefs.iter().find(|a| a.id == pair.ids[0]).unwrap();
    assert!(discard.contains(&a.slug), "{discard}");
    r.aether.say("no").unwrap();
    assert!(std::path::Path::new(&a.worktree).exists());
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

// handoffs-con-contexto D10: the screenshot AETHER needs from a visual comparison is a condition of the mission, so it
// sits with the constraints, where the handoff's frame says the conditions are. The brief has no format of its own.
#[test]
fn comparison_visual_handoff_asks_for_the_capture_as_a_constraint() {
    let r = rig_with_project_root(true);
    let store = HandoffStore::new(r.t.root.join("runtime"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    r.aether.say(REQUEST).unwrap();
    r.aether.say("dale").unwrap();
    let pair = r.memory.mission_comparisons().remove(0);
    for id in &pair.ids {
        let handoff = std::fs::read_to_string(store.path_for(id).unwrap()).unwrap();
        let constraints = handoff.split_once("## constraints\n\n").expect("the constraints section").1.split_once("\n\n## ").unwrap().0;
        assert!(constraints.contains("<mission-id>.preview.png"), "{handoff}");
        assert!(!handoff.contains("## format\n"), "{handoff}");
    }
}
