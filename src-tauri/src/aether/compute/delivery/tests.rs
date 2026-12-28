use super::*;
use super::super::{evidence::Platform, store::Record};
use crate::aether::workspace::Runner;
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, sync::Mutex};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROTECTED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

struct Local { dirty: bool, control: String, calls: Mutex<Vec<Vec<String>>> }
impl Runner for Local {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
        panic!("delivery summary must not run general commands")
    }
    fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
        self.calls.lock().unwrap().push(args.to_vec());
        let command = args.join(" ");
        let value = if command.contains("status ") {
            if self.dirty { " M local" } else { "" }
        } else if command.contains("config ") { "git@github.com:team/project.git" }
        else if command.contains("symbolic-ref ") { "refs/remotes/origin/main" }
        else if command.contains("for-each-ref ") { "refs/remotes/origin/topic:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
        else if command.contains("merge-base ") || command.contains("refs/remotes/origin/main") { &self.control }
        else if command.contains("rev-parse ") { HEAD }
        else { panic!("unexpected read-only Git command: {command}") };
        Ok((0, value.into()))
    }
}

fn fixture(dirty: bool) -> (Temp, Store, Local, String, Record) {
    let temp = Temp(std::env::temp_dir().join(format!("compute-delivery-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&temp.0).unwrap();
    let mut db = Store::open(&temp.0).unwrap();
    let project = db.project("delivery-test-project").unwrap();
    let control = PROTECTED.to_owned();
    let source = super::super::source::GithubSource {
        slug: "team/project".into(), default: "main".into(), control: control.clone(),
        branch: "topic".into(), tip: HEAD.into(), base: Some(control.clone()),
    };
    let draft = github::propose(&mut db, &project, HEAD, &source, 100).unwrap();
    let offer = db.claim(&draft, draft.challenge(), "alice:31:42:99:sin-pago", 101).unwrap();
    let active = db.observe(&offer, super::super::store::Observation::Active("56789123456"), 102).unwrap();
    (temp, db, Local { dirty, control, calls: Mutex::default() }, project, active)
}

fn passing_receipt(record: &Record) -> Value {
    let digest = aether_run::sha256(b"ten bytes!");
    let part = |platform: Platform, id: u64| json!({
        "platform": platform, "job": "success",
        "artifact": {"id":id,"digest":format!("sha256:{}", "c".repeat(64)),"bytes":1024,"expired":false},
        "evidence": {
            "platform":platform,"run":record.id(),"attempt":"1","commit":HEAD,
            "suite":"passed","build":"passed","dependencies":"passed",
            "outputs":platform.output_names().map(|name| json!({"name":name,"bytes":10,
                "sha256":digest,"smoke":"passed","tested_on":platform})).collect::<Vec<_>>(),
            "missing_outputs":[],"all_outputs_present":true,"failed_tests":[],"failed_tests_complete":true,
            "failures":[],"versions":(if platform == Platform::LinuxX64 { json!({"glibc_max":"2.34"}) } else { json!({}) }),"step_times_ms":{"dependencies":1000,"full_suite":2020,"release_build":100},"destination":null
        }
    });
    json!({"state":"success","prepare":"success",
        "parts":[part(Platform::WindowsX64,101),part(Platform::LinuxX64,202)]})
}

fn ended_with_private_pair() -> (Temp, Store, Local, String, Record, [PathBuf; 2]) {
    let (temp, mut db, runner, project, active) = fixture(false);
    let mut receipt = passing_receipt(&active);
    let mut folders = Vec::new();
    for (index, platform) in [Platform::WindowsX64, Platform::LinuxX64].into_iter().enumerate() {
        let folder = db.dir.join(format!("{}-{}-{}", &active.id()[..12], platform.id(), "a".repeat(32)));
        fs::create_dir(&folder).unwrap();
        for name in platform.output_names() { fs::write(folder.join(name), b"ten bytes!").unwrap(); }
        receipt["parts"][index]["evidence"]["destination"] = json!(folder.to_string_lossy());
        folders.push(folder);
    }
    let ended = db.observe(&active, super::super::store::Observation::Finished(Outcome::Passed, &receipt), 103).unwrap();
    (temp, db, runner, project, ended, folders.try_into().unwrap())
}

#[test]
fn missing_receipt_is_not_exported_as_delivery_evidence() {
    let (_temp, db, runner, project, record) = fixture(false);
    let repo = Checkout::new(&runner, Path::new("."));
    assert!(summary(&db, &repo, &project, record.id()).unwrap_err().contains("falta el recibo local"));
    assert!(runner.calls.lock().unwrap().iter().all(|args| !args.iter().any(|a| a == "push" || a == "fetch")));
}

#[test]
fn dirty_or_rebound_local_candidate_fails_closed_before_receipt_rendering() {
    let (_temp, db, runner, project, record) = fixture(true);
    let repo = Checkout::new(&runner, Path::new("."));
    assert!(summary(&db, &repo, &project, record.id()).unwrap_err().contains("copia esté limpia"));
    assert_eq!(db.lookup(&project, record.id()).unwrap().handle.as_deref(), Some("56789123456"));
}

#[test]
fn a_foreign_project_is_rejected_before_any_receipt_is_read() {
    let (_temp, db, runner, project, record) = fixture(false);
    let repo = Checkout::new(&runner, Path::new("."));
    assert!(summary(&db, &repo, "foreign-project", record.id()).is_err());
}

#[test]
fn complete_saved_pair_exports_both_receipts_and_all_smoke_facts() {
    let (_temp, mut db, runner, project, active) = fixture(false);
    let receipt = passing_receipt(&active);
    let ended = db.observe(&active, super::super::store::Observation::Finished(Outcome::Passed, &receipt), 103).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    let handoff = super::super::compile::command(&mut db, &repo, &project,
        &format!("entrega {}", ended.id()), || 104).unwrap();
    assert!(handoff.contains("windows-x64 · trabajo aprobado"));
    assert!(handoff.contains("linux-x64 · trabajo aprobado"));
    assert!(handoff.contains("glibc máxima observada: 2.34"));
    assert!(handoff.contains("smoke ejecutado y aprobado"));
    assert!(handoff.contains("no autoriza integrar"));
    assert_eq!(handoff.matches("Duración observada: 4 s").count(), 2);
}

#[test]
fn optional_file_handoff_rehashes_both_private_copies_without_mutating_the_verdict() {
    let (_temp, mut db, runner, project, ended, folders) = ended_with_private_pair();
    let before = db.lookup(&project, ended.id()).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    let args = format!("entrega {} archivos", ended.id());
    let card = super::super::compile::command(&mut db, &repo, &project,
        &format!("ver {}", ended.id()), || 104).unwrap();
    assert!(card.contains(&format!("/compilar {args}")));
    let report = super::super::compile::command(&mut db, &repo, &project, &args, || panic!()).unwrap();
    assert!(report.contains("windows-x64 · copia privada local íntegra"));
    assert!(report.contains("linux-x64 · copia privada local íntegra"));
    assert!(report.contains(&folders[0].display().to_string()));
    assert!(report.contains("no garantiza vigencia actual"));
    let after = db.lookup(&project, ended.id()).unwrap();
    assert_eq!(before.receipt, after.receipt);
    assert_eq!(before.outcome, after.outcome);
    assert!(runner.calls.lock().unwrap().iter().all(|args| !args.iter().any(|a| a == "push" || a == "fetch")));
}

#[test]
fn optional_file_handoff_fails_closed_for_a_missing_changed_or_extra_copy_file() {
    for mutation in ["missing", "changed", "extra"] {
        let (_temp, db, runner, project, ended, folders) = ended_with_private_pair();
        let victim = folders[0].join(Platform::WindowsX64.output_names().next().unwrap());
        match mutation {
            "missing" => fs::remove_file(victim).unwrap(),
            "changed" => fs::write(victim, b"ten bytes?").unwrap(),
            _ => fs::write(folders[0].join("unexpected.bin"), b"ignored content").unwrap(),
        }
        let repo = Checkout::new(&runner, Path::new("."));
        assert!(with_files(&db, &repo, &project, ended.id()).is_err(), "{mutation}");
    }
}

#[test]
fn corrupt_late_copy_never_falls_back_to_the_original_receipt() {
    let (_temp, db, runner, project, ended, _folders) = ended_with_private_pair();
    db.conn.execute_batch("CREATE TABLE compute_actions_copies(
        run_id TEXT NOT NULL, platform TEXT NOT NULL, spec TEXT NOT NULL, archive_id TEXT NOT NULL,
        archive_sha TEXT NOT NULL, archive_size INTEGER NOT NULL, body TEXT NOT NULL, seal TEXT NOT NULL,
        PRIMARY KEY(run_id,platform));").unwrap();
    db.conn.execute("INSERT INTO compute_actions_copies VALUES(?1,'windows-x64','bad','1','bad',1,'{}','bad')",
        [ended.id()]).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    assert!(with_files(&db, &repo, &project, ended.id()).is_err());
}

#[test]
fn validated_late_copy_is_rehashed_after_closure_instead_of_the_original_folder() {
    let (_temp, db, runner, project, ended, _folders) = ended_with_private_pair();
    let platform = Platform::WindowsX64;
    let later = db.dir.join(format!("{}-{}-{}", &ended.id()[..12], platform.id(), "b".repeat(32)));
    fs::create_dir(&later).unwrap();
    for name in platform.output_names() { fs::write(later.join(name), b"ten bytes!").unwrap(); }
    let mut evidence = ended.receipt.as_ref().unwrap()["parts"][0]["evidence"].clone();
    evidence["destination"] = json!(later.to_string_lossy());
    let account = ended.account.as_deref().unwrap();
    let copy = json!({
        "spec":ended.digest,"provider_run":ended.handle,
        "actor_sha256":aether_run::sha256(account.as_bytes()),
        "archive":ended.receipt.as_ref().unwrap()["parts"][0]["artifact"],
        "evidence":evidence
    }).to_string();
    let seal = aether_run::sha256(copy.as_bytes());
    db.conn.execute_batch("CREATE TABLE compute_actions_copies(
        run_id TEXT NOT NULL, platform TEXT NOT NULL, spec TEXT NOT NULL, archive_id TEXT NOT NULL,
        archive_sha TEXT NOT NULL, archive_size INTEGER NOT NULL, body TEXT NOT NULL, seal TEXT NOT NULL,
        PRIMARY KEY(run_id,platform));").unwrap();
    db.conn.execute("INSERT INTO compute_actions_copies VALUES(?1,'windows-x64',?2,'101',?3,1024,?4,?5)",
        rusqlite::params![ended.id(), ended.digest, ended.receipt.as_ref().unwrap()["parts"][0]["artifact"]["digest"].as_str().unwrap(), copy, seal]).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    let report = with_files(&db, &repo, &project, ended.id()).unwrap();
    assert!(report.contains(&later.display().to_string()));
    assert!(report.contains("windows-x64 · copia privada local íntegra"));
    fs::write(later.join(platform.output_names().next().unwrap()), b"ten bytes?").unwrap();
    assert!(with_files(&db, &repo, &project, ended.id()).is_err());
    assert!(summary(&db, &repo, &project, ended.id()).is_ok());
}

#[test]
fn incomplete_delivery_points_to_the_saved_run_without_upgrading_late_copies() {
    let (_temp, mut db, runner, project, active) = fixture(false);
    let receipt = passing_receipt(&active);
    let repo = Checkout::new(&runner, Path::new("."));
    let partial = db.observe(&active, super::super::store::Observation::Progress(
        active.handle.as_deref().unwrap(), &receipt,
    ), 103).unwrap();
    let hint = summary(&db, &repo, &project, partial.id()).unwrap_err();
    assert!(hint.contains("antes de cerrar") && hint.contains(&format!("/compilar ver {}", active.id())));
    let closed = db.observe(&partial, super::super::store::Observation::Finished(
        Outcome::Incomplete, &receipt,
    ), 104).unwrap();
    let hint = summary(&db, &repo, &project, closed.id()).unwrap_err();
    assert!(hint.contains("copia posterior no cambia el veredicto"));
}

#[test]
fn duplicate_binary_is_not_proof_of_a_complete_distribution() {
    let (_temp, mut db, runner, project, active) = fixture(false);
    let mut receipt = passing_receipt(&active);
    let first = receipt["parts"][0]["evidence"]["outputs"][0].clone();
    receipt["parts"][0]["evidence"]["outputs"][1] = first;
    let ended = db.observe(&active, super::super::store::Observation::Finished(Outcome::Passed, &receipt), 103).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    assert!(summary(&db, &repo, &project, ended.id()).is_err());
}

#[test]
fn a_linux_receipt_without_compatible_abi_cannot_be_handed_off_as_validated() {
    for maximum in [Value::Null, json!("2.35.1"), json!("2.40"), json!("2.35\n")] {
        let (_temp, mut db, runner, project, active) = fixture(false);
        let mut receipt = passing_receipt(&active);
        receipt["parts"][1]["evidence"]["versions"]["glibc_max"] = maximum;
        let ended = db.observe(&active, super::super::store::Observation::Finished(Outcome::Passed, &receipt), 103).unwrap();
        let repo = Checkout::new(&runner, Path::new("."));
        assert!(summary(&db, &repo, &project, ended.id()).is_err());
    }
}

#[test]
fn runner_resources_are_an_offline_project_scoped_read_not_a_new_verdict() {
    let (_temp, mut db, runner, project, active) = fixture(false);
    let mut receipt = passing_receipt(&active);
    receipt["parts"][0]["evidence"]["resource_samples"] = json!({
        "full_suite":{"scope":"runner-v1","period_ms":2000,"count":3,
            "memory":{"total_mib":8000,"start_free_mib":5100,"low_free_mib":1300},
            "volume":null}
    });
    let ended = db.observe(&active, super::super::store::Observation::Finished(Outcome::Passed, &receipt), 103).unwrap();
    let repo = Checkout::new(&runner, Path::new("."));
    let args = format!("recursos {}", ended.id());
    let view = super::super::compile::command(&mut db, &repo, &project, &args, || panic!()).unwrap();
    assert!(view.contains("windows-x64"));
    assert!(view.contains("linux-x64"));
    assert!(view.contains("Pruebas · 2020 ms · 3 muestras"));
    assert!(view.contains("RAM: 6700/8000 MiB ocupados"));
    assert!(view.contains("Disco: sin muestra"));
    assert!(view.contains("sin muestreo"));
    assert!(super::super::compile::command(&mut db, &repo, "another-project", &args, || panic!()).is_err());
    assert!(runner.calls.lock().unwrap().is_empty());
    assert_eq!(db.lookup(&project, ended.id()).unwrap().receipt, ended.receipt);
}
