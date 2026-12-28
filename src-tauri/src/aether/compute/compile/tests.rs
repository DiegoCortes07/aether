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
    let result = call(&mut db,&one,"full en github").unwrap();
    let r = db.list(Some(&one)).unwrap().pop().unwrap();
    for text in ["Windows", "Linux", "150 min", "0 USD", "org/app", COMMIT, MAIN, r.challenge(), "/compilar confirmar", "sin-pago", "bloqueo-cero"] {
        assert!(result.contains(text), "missing: {text}");
    }
    let id = &r.id()[..12];
    assert!(call(&mut db, &one, "").unwrap().contains(id));
    assert!(!call(&mut db, &two, "").unwrap().contains(id));
    assert!(call(&mut db, &two, &format!("ver {id}")).is_err());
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
