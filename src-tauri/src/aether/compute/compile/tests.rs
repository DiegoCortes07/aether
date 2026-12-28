use super::*;
use crate::aether::workspace::Runner;
use std::path::{Path, PathBuf};

const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MAIN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Local(&'static str);
impl Runner for Local {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
        panic!("no provider access, publication, or local execution allowed")
    }
    fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
        let line = args.join(" ");
        let reply = if line.contains("status ") { String::new() }
            else if line.contains("config ") { format!("https://github.com/{}.git",self.0) }
            else if line.contains("symbolic-ref") { "refs/remotes/origin/main".into() }
            else if line.contains("for-each-ref") { format!("refs/remotes/origin/topic:{COMMIT}") }
            else if line.contains("refs/remotes/origin/main") || line.contains("merge-base") { MAIN.into() }
            else if line.contains("rev-parse ") { COMMIT.into() }
            else { panic!("unexpected input {line}") };
        Ok((0, reply))
    }
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[test]
fn compile_presents_a_local_card_and_only_its_project_can_confirm_or_cancel() {
    let dir = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&dir.0).unwrap();
    let mut db = Store::open(&dir.0).unwrap();
    let one = db.project("one").unwrap();
    let two = db.project("two").unwrap();
    let repo = Checkout::new(&Local("org/app"),&dir.0);
    let call = |db: &mut Store, project: &str, args: &str| command(db, &repo, project, args, || 1000);
    for bad in ["full abc", "full en aqui", "full; touch x", "full en github extra", "full\nconfirmar", "release en github"] {
        assert!(call(&mut db, &one, bad).is_err());
    }
    assert!(db.list(None).unwrap().is_empty());
    let destinations = call(&mut db, &one, "destinos").unwrap();
    assert!(destinations.contains("No hay equipos elegibles") && destinations.contains("GitHub Actions"));
    assert!(call(&mut db, &one, "destinos quick").is_err());
    assert!(db.list(None).unwrap().is_empty());
    let result = call(&mut db,&one,"full en github").unwrap();
    let r = db.list(Some(&one)).unwrap().pop().unwrap();
    for text in ["Windows", "Linux", "150 min", "0 USD", "org/app", COMMIT, MAIN, r.challenge(), "/compilar confirmar", "sin-pago", "bloqueo-cero"] {
        assert!(result.contains(text), "missing: {text}");
    }
    let id = &r.id()[..12];
    assert!(call(&mut db, &one, "").unwrap().contains(id));
    assert!(!call(&mut db, &two, "").unwrap().contains(id));
    assert!(call(&mut db, &two, &format!("ver {id}")).is_err());
    assert!(call(&mut db, &two, &format!("archivos {id}")).is_err());
    for suffix in ["", " archivos"] {
        let entrega = format!("entrega {id}{suffix}");
        assert!(call(&mut db, &two, &entrega).is_err());
        assert!(call(&mut db, &one, &entrega).unwrap_err().contains("referencia de ejecución"));
    }
    assert!(help().contains("/compilar entrega <id> archivos"));
    assert!(call(&mut db, &one, &format!("entrega {id} archivos todos")).is_err());
    assert!(call(&mut db, &one, &format!("espacio {id} {} builder equipo", r.challenge())).is_err());
    let retained = call(&mut db, &one, &format!("archivos {id}")).unwrap();
    assert!(retained.contains("sin recibo local") && retained.contains("windows-x64") && retained.contains("linux-x64"));
    assert!(call(&mut db, &one, &format!("confirmar {id} bad alice sin-pago")).is_err());
    assert!(call(&mut db, &one, &format!("confirmar {id} {} alice",r.challenge())).is_err());
    let check = format!("comprobar {id} {} alice sin-pago", r.challenge());
    assert!(result.contains("/compilar comprobar") && help().contains("<usuario-gh>"));
    assert!(call(&mut db, &two, &check).is_err());
    assert!(call(&mut db, &one, &format!("comprobar {id} bad alice bloqueo-cero")).is_err());
    for suffix in ["@alice sin-pago", "alice", "alice tengo-saldo", "alice sin-pago extra", "builder equipo"] {
        assert!(call(&mut db, &one, &format!("comprobar {id} {} {suffix}", r.challenge())).is_err());
    }
    let other = Checkout::new(&Local("org/renamed"), &dir.0);
    assert_eq!(command(&mut db, &other, &one, &check, || 1001).unwrap_err(), ORIGIN);
    assert_eq!(db.lookup(&one, id).unwrap().revision, r.revision);
    assert!(command(&mut db,&other,&one,&format!("confirmar {id} {} alice sin-pago",r.challenge()),||1001).is_err());
    assert!(call(&mut db,&one,&format!("cancelar {id} {}", r.challenge())).unwrap().contains("cancelad"));
    assert_eq!(db.lookup(&one,id).unwrap().outcome,Some(Outcome::Cancelled));
}

#[test]
fn search_commit_pages_old_builds_and_keeps_project_scope_and_expired_status() {
    let dir = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&dir.0).unwrap();
    let mut db = Store::open(&dir.0).unwrap();
    let one = db.project("history-one").unwrap();
    let two = db.project("history-two").unwrap();
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    let call = |db: &mut Store, project: &str, args: &str| command(db, &repo, project, args, || 1000);

    let mut included = Vec::new();
    for index in 0..53 {
        let card = call(&mut db, &one, "full en github").unwrap();
        let record = db.list(Some(&one)).unwrap().into_iter()
            .find(|r| r.phase == Phase::Proposed).unwrap();
        assert!(card.contains(&record.id()[..12]));
        included.push(record.id().to_owned());
        if index < 52 {
            call(&mut db, &one, &format!("cancelar {} {}", record.id(), record.challenge())).unwrap();
        }
    }
    call(&mut db, &two, "full en github").unwrap();
    let other = db.list(Some(&two)).unwrap().pop().unwrap();
    // The normal list is unchanged: one draft plus the last fifty closed builds.
    assert_eq!(db.list(Some(&one)).unwrap().len(), 51);
    let pages = ["", " 2", " 3"].map(|suffix|
        command(&mut db, &repo, &one, &format!("buscar {COMMIT}{suffix}"), || 10_000_000).unwrap());
    assert_eq!(pages.each_ref().map(|s| s.matches("/compilar ver ").count()), [20, 20, 13]);
    assert!(pages[0].contains(&format!("/compilar buscar {COMMIT} 2")));
    assert!(!pages[2].contains("Más resultados"));
    let found = pages.join("\n");
    assert!(found.contains("propuesta vencida"));
    assert!(!found.contains(other.id()));
    for id in included {
        assert_eq!(found.matches(&format!("/compilar ver {id}")).count(), 1);
    }
    let missing = call(&mut db, &one, &format!("buscar {MAIN}")).unwrap();
    assert!(missing.contains("No hay trabajos"));
    assert!(help().contains("/compilar buscar <SHA completo> [página]"));
}

#[test]
fn search_commit_rejects_noncanonical_sha_and_invalid_page_without_side_effects() {
    let dir = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&dir.0).unwrap();
    let mut db = Store::open(&dir.0).unwrap();
    let project = db.project("strict-search").unwrap();
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    for input in [
        "buscar aaaaaaaa".to_owned(),
        format!("buscar {}", COMMIT.to_uppercase()),
        format!("buscar {} 0", COMMIT),
        format!("buscar {} -1", COMMIT),
        format!("buscar {} 1x", COMMIT),
        format!("buscar {} 18446744073709551615", COMMIT),
    ] {
        assert!(command(&mut db, &repo, &project, &input, || 1000).is_err(), "{input}");
    }
    assert!(db.list(Some(&project)).unwrap().is_empty());
}

#[test]
fn explicit_folder_never_swallows_confirmation_arguments() {
    assert_eq!(folder_prefix("@\"C:/mi proyecto\" full",Some("selected")).unwrap(),
        (Some("C:/mi proyecto"), "full"));
    assert_eq!(folder_prefix("full",Some("selected")).unwrap(),(Some("selected"), "full"));
    for arg in ["@", "@\"\" full", "@\"sin fin", "@\"x\"extra full", "@x\nconfirmar"] {
        assert!(folder_prefix(arg, None).is_err());
    }
}

#[test]
fn explicit_linux_recipes_are_proposals_for_the_named_ssh_user_not_github_or_local() {
    use crate::aether::compute::{machines::Role, remote::tests::fixture};
    let (dir,mut db,project) = fixture(Role::Build);
    let repo = Checkout::new(&Local("org/app"),&dir.0);
    let call = |db: &mut Store, args: &str| command(db, &repo, &project, args, || 1000);
    assert!(call(&mut db,"release").is_err());
    for level in ["full","release"] {
        let card = call(&mut db,&format!("{level} {COMMIT} en lab")).unwrap();
        let r = db.list(Some(&project)).unwrap().into_iter().find(|r| r.plan.run.recipe.name == level).unwrap();
        assert_eq!(r.phase,Phase::Proposed);
        assert_eq!(r.plan.run.destination,"lab");
        let confirm = format!("/compilar confirmar {} {} builder equipo",r.id(),r.challenge());
        let inspect = format!("/compilar comprobar {} {} builder equipo", r.id(), r.challenge());
        assert!(card.contains(&inspect) && help().contains("/compilar comprobar"));
        for text in ["Linux x64","lab.invalid","150 min","no se envía código",COMMIT,&confirm] {
            assert!(card.contains(text),"missing {text}");
        }
        assert!(help().contains("/compilar espacio <id> <huella> <usuario> equipo"));
        assert!(!card.contains("/compilar espacio"));
        for bad in ["wrong equipo","builder sin-pago","alice sin-pago","builder equipo extra"] {
            assert!(call(&mut db,&format!("espacio {} {} {bad}",r.id(),r.challenge())).is_err());
            assert!(call(&mut db,&format!("confirmar {} {} {bad}",r.id(),r.challenge())).is_err());
            assert!(call(&mut db,&format!("comprobar {} {} {bad}",r.id(),r.challenge())).is_err());
        }
        assert!(call(&mut db,&format!("ver {}",r.id())).unwrap().contains(&confirm));
        assert!(call(&mut db,&format!("cancelar {} {}",r.id(),r.challenge())).unwrap().contains("cancelada"));
        assert_eq!(db.lookup(&project,r.id()).unwrap().outcome,Some(Outcome::Cancelled));
        // Cancelled locally, so there also cannot be any remote checkout to inspect.
        assert!(call(&mut db,&format!("espacio {} {} builder equipo",r.id(),r.challenge())).is_err());
        assert!(!call(&mut db,&format!("ver {}",r.id())).unwrap().contains("/compilar espacio"));
    }
}

#[test]
fn busy_linux_proposal_card_points_to_same_project_status_without_replaying_or_confirming() {
    use crate::aether::compute::{machines::Role, remote::tests::fixture};
    let (dir, mut db, project) = fixture(Role::Build);
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    let call = |db: &mut Store, args: &str| command(db, &repo, &project, args, || 1000);
    let first = call(&mut db, &format!("full {COMMIT} en lab")).unwrap();
    let blocker = db.list(Some(&project)).unwrap().into_iter().find(|r| r.plan.run.source_sha == COMMIT).unwrap();
    assert!(first.contains(&format!("/compilar confirmar {}", blocker.id())));
    let lost = |_: &Path, _: &crate::aether::compute::machines::Machine, _: &serde_json::Value| Err("offline".into());
    crate::aether::compute::node::execute(
        &mut db, &blocker, super::super::remote::Action::Start(blocker.challenge()), || 1000, lost,
    ).unwrap();
    let before_view = db.list(Some(&project)).unwrap().into_iter()
        .map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();
    let destinations = call(&mut db, "destinos").unwrap();
    assert!(destinations.contains(&format!("/compilar actualizar {}", blocker.id())));
    let after_view = db.list(Some(&project)).unwrap().into_iter()
        .map(|record| (record.id().to_owned(), record.phase)).collect::<Vec<_>>();
    assert_eq!(after_view, before_view, "a capacity view is read-only");
    let proposed = call(&mut db, &format!("release {COMMIT} en lab")).unwrap();
    let second = db.list(Some(&project)).unwrap().into_iter().find(|r| r.plan.run.recipe.name == "release").unwrap();
    let card = call(&mut db, &format!("ver {}", second.id())).unwrap();

    assert!(proposed.contains(&format!("/compilar actualizar {}", blocker.id())));
    assert!(card.contains(&format!("/compilar actualizar {}", blocker.id())));
    assert!(card.contains("confirma solo si la propuesta sigue vigente"));
    assert!(!card.contains(&format!("/compilar confirmar {}", second.id())));
    assert_eq!(db.lookup(&project, second.id()).unwrap().phase, Phase::Proposed);
}

#[test]
fn busy_node_refusal_offers_only_a_new_manual_proposal() {
    use crate::aether::compute::{machines::{Machine, Role}, remote::tests::fixture};
    let (dir, mut db, project) = fixture(Role::Build);
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    let draft = node::propose(&mut db, &project, COMMIT, "full", "lab", 1000).unwrap();
    let busy = |_: &Path, _: &Machine, request: &serde_json::Value| Ok(serde_json::json!({
        "rid": request["rid"], "ok": false, "error": {"code":"refused", "reason":"worker_busy"}
    }));
    let ended = node::execute(&mut db, &draft, Action::Start(draft.challenge()), || 1001, busy).unwrap();
    assert_eq!(ended.outcome, Some(Outcome::Refused));
    let card = command(&mut db, &repo, &project, &format!("ver {}", draft.id()), || 1002).unwrap();
    assert!(card.contains("/compilar destinos"));
    assert!(card.contains(&format!("/compilar full {COMMIT} en lab")));
    assert!(!card.contains("/compilar confirmar"));
    assert_eq!(db.list(Some(&project)).unwrap().len(), 1);
}

#[test]
fn resources_is_device_wide_and_never_schedules_work() {
    let dir = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&dir.0).unwrap();
    let mut db = Store::open(&dir.0).unwrap();
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    let project = db.project("one").unwrap();
    let second = db.project("two").unwrap();
    let first = command(&mut db, &repo, &project, "recursos", || panic!("not scheduling")).unwrap();
    assert!(first.contains("sin mediciones locales"));
    assert_eq!(first, command(&mut db, &repo, &second, "recursos", || 1).unwrap());
    assert!(command(&mut db, &repo, &project, "recursos full", || 1).is_err());
    assert!(help().contains("/compilar recursos"));
}

#[test]
fn choosing_the_publication_branch_never_changes_the_run_sha_or_the_protected_controller() {
    let dir = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir(&dir.0).unwrap();
    let mut db = Store::open(&dir.0).unwrap();
    let project = db.project("app").unwrap();
    let repo = Checkout::new(&Local("org/app"), &dir.0);
    let call = |db: &mut Store, args: &str| command(db, &repo, &project, args, || 1000);
    for bad in [
        "full en github desde", "full en github desde missing", "release en github desde topic",
        "full en lab desde topic", "full en github desde topic extra", "full topic en github desde topic",
    ] {
        assert!(call(&mut db, bad).is_err(), "{bad}");
    }
    assert!(db.list(None).unwrap().is_empty());
    assert!(help().contains("desde <rama>"));
    for prefix in ["full".to_owned(), format!("full {COMMIT}")] {
        let card = call(&mut db, &format!("{prefix} en github desde topic")).unwrap();
        assert!(card.contains("origin/topic") && card.contains(COMMIT) && card.contains(MAIN));
        let r = db.list(Some(&project)).unwrap().into_iter().find(|r| r.phase == Phase::Proposed).unwrap();
        assert_eq!(r.plan.run.source_sha, COMMIT);
        assert_eq!(github::source(&r).unwrap().branch, "topic");
        call(&mut db, &format!("cancelar {} {}", r.id(), r.challenge())).unwrap();
    }
}
