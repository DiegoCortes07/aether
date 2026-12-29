use super::*;
use super::super::{tests::{git, lab, Cloud}, Work};
use crate::aether::{compute::machines::Role, workspace::SystemRunner};
use std::fs;

const AGENT: &[(&str, &str, Role, &[(&str, &str)])] = &[("nube", "nube.invalid", Role::Agent, &[("claude", "opus")])];
const BUILD: &[(&str, &str, Role, &[(&str, &str)])] = &[("nube-compila", "nube.invalid", Role::Build, &[])];

fn finish(cloud: &Cloud, db: &mut Store, work: &Work, state: &'static str) -> Record {
    cloud.then(5, state);
    cloud.run(db, work)
}

fn tell(cloud: &Cloud, db: &Store, r: &Record, lost: bool) -> Report {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| report(db, &repo, r, Some("main"), lost, io)).unwrap()
}

#[test]
fn the_work_of_an_agent_arrives_in_a_branch_and_the_folder_of_the_person_stays_as_it_was() {
    let (cloud, mut db) = lab(AGENT);
    let base = cloud.commit("src/parser.rs", "fn parse() {}\n", "Parser");
    fs::write(cloud.pc.join("README.md"), "sin guardar\n").unwrap();
    cloud.leaves(&[("src/parser.rs", "fn parse() { fixed() }\n"), ("notes/plan.md", "hecho\n")]);
    *cloud.answer.borrow_mut() = "Arreglé el \"parser\".\nFalta probarlo.";
    // Somebody already used the name that this branch would take.
    fs::create_dir_all(cloud.pc.with_file_name("app-worktrees").join("nube-arregla-el-parser")).unwrap();
    let r = finish(&cloud, &mut db, &Work::agent(None, "Arregla el parser").unwrap(), "completed");
    assert!(!settled(&db, &r));

    let report = tell(&cloud, &db, &r, false);
    let landed = report.landed.unwrap();
    assert!(report.ok);
    for text in ["Claude", "Cambió 2 archivos", &landed.plan.branch, "Dice, sin comprobar: «Arreglé el 'parser'. Falta probarlo.»",
        &format!("/merge {}", landed.plan.slug)] {
        assert!(report.text.contains(text), "{text}: {}", report.text);
    }
    assert_eq!((landed.plan.slug.as_str(), landed.profile), (format!("nube-{}-arregla-el-parser", &r.id()[..6]).as_str(), "claude"));
    assert_eq!((landed.plan.source_branch.as_deref(), landed.plan.commit_base.as_str()), (Some("main"), base.as_str()));
    // One commit over the approved one, with the exact bytes even if the folder writes other line endings.
    let show = |file: &str| git(&cloud.pc, &["show", &format!("{}:{file}", landed.plan.branch)]);
    assert_eq!((show("src/parser.rs").as_str(), show("notes/plan.md").as_str()), ("fn parse() { fixed() }", "hecho"));
    assert_eq!(git(&cloud.pc, &["rev-parse", &format!("{}^", landed.plan.branch)]), base);
    let log = git(&cloud.pc, &["log", "-1", "--format=%an%n%B", &landed.plan.branch]);
    assert!(log.starts_with("AETHER\nArregla el parser\n") && log.contains(&format!("Aether-Run: {}", r.id())), "{log}");
    assert!(landed.plan.path.join("notes/plan.md").is_file());
    assert_eq!(git(&landed.plan.path, &["-c", "core.autocrlf=true", "status", "--porcelain"]), "");
    // Nothing of this touched where the person works.
    assert_eq!(git(&cloud.pc, &["rev-parse", "HEAD"]), base);
    assert_eq!(fs::read_to_string(cloud.pc.join("README.md")).unwrap(), "sin guardar\n");
    assert!(!cloud.pc.join("notes").exists());

    // Asking again only reminds of it.
    assert!(settled(&db, &r));
    let branches = git(&cloud.pc, &["branch", "--list"]);
    let again = tell(&cloud, &db, &r, false);
    assert!(again.ok && again.text.contains(&format!("ya estaba en la rama {}", landed.plan.branch)), "{}", again.text);
    assert_eq!(git(&cloud.pc, &["branch", "--list"]), branches);
    // Aether may have been closed since, and /merge needs to know it again.
    let known = again.landed.unwrap();
    assert_eq!((known.plan, known.task), (landed.plan.clone(), landed.task));
    git(&cloud.pc, &["worktree", "remove", landed.plan.path.to_str().unwrap()]);
    assert!(tell(&cloud, &db, &r, false).landed.is_none());
    git(&cloud.pc, &["branch", "-D", &landed.plan.branch]);
    let gone = tell(&cloud, &db, &r, false).text;
    assert!(gone.contains("ya no existe") && gone.contains("changes.patch"), "{gone}");
}

#[test]
fn the_name_of_the_person_signs_the_commit_when_git_knows_it() {
    let (cloud, mut db) = lab(AGENT);
    for (key, value) in [("user.name", "Ana"), ("user.email", "ana@invalid")] { git(&cloud.pc, &["config", key, value]); }
    cloud.leaves(&[("README.md", "dos\n")]);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Cambia el texto").unwrap(), "completed");
    let landed = tell(&cloud, &db, &r, false).landed.unwrap();
    assert_eq!(landed.plan.slug, "nube-cambia-el-texto");
    assert_eq!(git(&cloud.pc, &["log", "-1", "--format=%an", &landed.plan.branch]), "Ana");
}

#[test]
fn an_agent_that_ran_out_of_quota_brings_what_it_had() {
    let (cloud, mut db) = lab(AGENT);
    cloud.leaves(&[("README.md", "a medias\n")]);
    *cloud.answer.borrow_mut() = "";
    let r = finish(&cloud, &mut db, &Work::agent(None, "Escribe la guía").unwrap(), "quota");
    assert_eq!(r.outcome, Some(Outcome::Incomplete));
    assert!(!settled(&db, &r));
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("agotó su cuota") && report.text.contains("a medias"), "{}", report.text);
    assert!(!report.text.contains("Dice"));
    assert_eq!(git(&cloud.pc, &["show", &format!("{}:README.md", report.landed.unwrap().plan.branch)]), "a medias");
    assert!(settled(&db, &r));
}

#[test]
fn an_agent_without_changes_or_without_success_leaves_no_branch() {
    let (cloud, mut db) = lab(AGENT);
    let branches = git(&cloud.pc, &["branch", "--list"]);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "completed");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.landed.is_none() && report.text.contains("no cambió ningún archivo"), "{}", report.text);
    assert!(settled(&db, &r));

    *cloud.states.borrow_mut() = vec![(0, "running")];
    *cloud.answer.borrow_mut() = "API Error: 401 · clave sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira otra vez").unwrap(), "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok && report.text.contains("falló tras") && report.text.contains("Error que dio: «API Error: 401"), "{}", report.text);
    assert!(!report.text.contains("sk-proj-abc"), "{}", report.text);
    assert_eq!(git(&cloud.pc, &["branch", "--list"]), branches);
}

#[test]
fn a_release_brings_its_five_programs_and_continues_the_ones_that_were_missing() {
    let (cloud, mut db) = lab(BUILD);
    cloud.commit("scripts/verify.mjs", "// verify\n", "Verificación");
    let r = finish(&cloud, &mut db, &Work::Build { level: "release" }, "completed");
    cloud.silent.borrow_mut().push("recv");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok && report.text.contains("traje 0 de 5 programas"), "{}", report.text);
    assert!(!settled(&db, &r));
    cloud.silent.take();
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("Los 5 programas están en") && report.text.contains("para Linux"), "{}", report.text);
    assert!(settled(&db, &r));
    let folder = transfers::directory(&db, &r).unwrap();
    for file in transfers::FILES { assert_eq!(fs::read(folder.join(file)).unwrap(), format!("bytes of {file}").into_bytes()); }
}

#[test]
fn a_failed_check_says_which_step_failed_and_why() {
    let (cloud, mut db) = lab(BUILD);
    cloud.commit("scripts/verify.mjs", "// verify\n", "Verificación");
    *cloud.log.borrow_mut() = "== pruebas\ntest a::b ... ok\ntest a::c ... FAILED\nthread 'a::c' panicked at src/a.rs:3:5:\n\
        error: test failed, to rerun pass `--lib`\nVerificación full:\nok        formato\nFALLÓ     pruebas\nno ejecutado  paquetes\nTests fallidos: a::c\n".into();
    let r = finish(&cloud, &mut db, &Work::Build { level: "full" }, "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok);
    for text in ["falló tras", "test a::c ... FAILED", "panicked at src/a.rs:3:5", "FALLÓ pruebas", "Tests fallidos: a::c"] {
        assert!(report.text.contains(text), "{text}: {}", report.text);
    }
    assert!(!report.text.contains("ok formato") && settled(&db, &r));

    *cloud.states.borrow_mut() = vec![(0, "running")];
    let r = finish(&cloud, &mut db, &Work::Build { level: "full" }, "completed");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("con pruebas") && settled(&db, &r), "{}", report.text);
}

#[test]
fn a_log_without_known_errors_is_told_by_its_end() {
    assert_eq!(wrong(""), "");
    let text = wrong(&(1..=20).map(|n| format!("línea {n}\n")).collect::<String>());
    assert!(text.contains("línea 13") && text.contains("línea 20") && !text.contains("línea 12"), "{text}");
}

#[test]
fn a_job_the_machine_lost_is_told_apart_from_a_cancelled_one() {
    let (cloud, mut db) = lab(AGENT);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "lost");
    assert_eq!(r.outcome, Some(Outcome::Cancelled));
    let text = |lost| tell(&cloud, &db, &r, lost).text;
    assert!(text(true).contains("la máquina se reinició o lo perdió") && text(false).contains("se canceló"));
    assert!(settled(&db, &r));
}
