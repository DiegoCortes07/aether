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
    let retained = call(&mut db, &one, &format!("archivos {id}")).unwrap();
    assert!(retained.contains("sin recibo local") && retained.contains("windows-x64") && retained.contains("linux-x64"));
    assert!(call(&mut db, &one, &format!("confirmar {id} bad alice sin-pago")).is_err());
    assert!(call(&mut db, &one, &format!("confirmar {id} {} alice",r.challenge())).is_err());
    let other = Checkout::new(&Local("org/renamed"), &dir.0);
    assert!(command(&mut db,&other,&one,&format!("confirmar {id} {} alice sin-pago",r.challenge()),||1001).is_err());
    assert!(call(&mut db,&one,&format!("cancelar {id} {}", r.challenge())).unwrap().contains("cancelad"));
    assert_eq!(db.lookup(&one,id).unwrap().outcome,Some(Outcome::Cancelled));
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
        for bad in ["wrong equipo","builder sin-pago","builder equipo extra"] {
            assert!(call(&mut db,&format!("confirmar {} {} {bad}",r.id(),r.challenge())).is_err());
            assert!(call(&mut db,&format!("comprobar {} {} {bad}",r.id(),r.challenge())).is_err());
        }
        assert!(call(&mut db,&format!("ver {}",r.id())).unwrap().contains(&confirm));
        assert!(call(&mut db,&format!("cancelar {} {}",r.id(),r.challenge())).unwrap().contains("cancelada"));
        assert_eq!(db.lookup(&project,r.id()).unwrap().outcome,Some(Outcome::Cancelled));
    }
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
