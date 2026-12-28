use super::*;
use crate::aether::compute::evidence::FileEvidence;
use crate::aether::compute::github::tests::{fixture, provider_run, ready, user, repository, Api, Temp};
use serde_json::json;

fn jobs(p: &Record) -> Value {
    let mut rows = vec![];
    for name in ["prepare".to_string(), format!("Validate windows-x64 @ {}",p.plan.run.source_sha),
        format!("Validate linux-x64 @ {}",p.plan.run.source_sha)] {
        rows.push(json!({"run_id":101, "run_attempt":1,"head_sha":"b".repeat(40),"name":name,
            "status":"completed","conclusion":"success"}));
    }
    json!({"total":3, "rows":rows})
}

fn artifacts(p: &Record) -> Value {
    let make = |id, os| json!({"name":format!("compute-{}-1-{os}",p.id()),"id":id,"bytes":20,
        "digest":format!("sha256:{}","a".repeat(64)), "expired":false, "repo":42, "run":101, "head":"b".repeat(40)});
    json!({"total":2,"rows":[make(61,"windows-x64"),make(62,"linux-x64")]})
}

fn response(p: &Record, jobs: Value, files: Value) -> Api {
    let mut run = provider_run(p);
    run["status"] = json!("completed");
    run["conclusion"] = json!("success");
    Api::with(vec![user(),repository(),run.to_string(),jobs.to_string(),files.to_string(),user(),user()])
}

fn receive(_: &Path, slug: &str, id: u64, _: &str, want: &ExpectedIdentity, path: Option<&Path>)
    -> Result<ValidatedEvidence, String>
{
    assert_eq!(slug, "team/project");
    assert_eq!(want.provider_run_id, "101");
    let platform = want.platform;
    assert_eq!(id, if platform == Platform::WindowsX64 {61} else {62});
    let mut result = ValidatedEvidence {
        platform, run: want.run.clone(), attempt: "1".into(), commit: want.commit.clone(),
        suite: CheckStatus::Passed, build: CheckStatus::Passed, dependencies: CheckStatus::Passed,
        outputs: vec![], missing_outputs: vec![], all_outputs_present: true, failed_tests: Some(vec![]),
        failed_tests_complete: true, failures: vec![],
        versions: if platform == Platform::LinuxX64 { json!({"glibc_max":"2.35"}) } else { json!({}) },
        step_times_ms: json!({}),
        resource_samples: Default::default(),
        destination: Some(path.unwrap().display().to_string()),
    };
    for n in 0..5 {
        result.outputs.push(FileEvidence {name: format!("file{n}"),bytes:10,sha256:"c".repeat(64),
            smoke:CheckStatus::Passed,tested_on:Some(platform)});
    }
    Ok(result)
}

#[test]
fn in_progress_steps_and_expiry_survive_restart_without_downloading_or_blaming_a_test() {
    let (temp, mut db, p) = fixture();
    let sent = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)), &mut db, &p,
        p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let mut current = jobs(&p);
    current["rows"][1]["status"] = json!("in_progress");
    current["rows"][1]["conclusion"] = Value::Null;
    current["rows"][1]["steps"] = json!([
        {"name":"untrusted argument","status":"completed","conclusion":"failure"},
        {"name":"Run full test suite","status":"completed","conclusion":"failure"},
        {"name":"Build release executables","status":"in_progress","conclusion":null}
    ]);
    let mut files = artifacts(&p);
    files["rows"][0]["expires_at"] = json!("untrusted argument");
    files["rows"][1]["expires_at"] = json!("2026-11-02T03:16:51.104Z");
    let api = Api::with(vec![user(),repository(),provider_run(&p).to_string(),current.to_string(),files.to_string()]);
    let active = refresh_with(&api, &mut db, &sent, Request::Status, || 300,
        |_,_,_,_,_,_| panic!("status cannot download")).unwrap().0;
    assert!(active.outcome.is_none());
    assert_eq!(api.writes(), 0);
    assert!(!active.receipt.as_ref().unwrap().to_string().contains("untrusted argument"));
    drop(db);
    let mut db = Store::open(&temp.0).unwrap();
    let offline = Api::with(vec![]);
    let repo = crate::aether::compute::source::Checkout::new(&offline, Path::new("."));
    let args = format!("ver {}", p.id());
    let show = |db: &mut Store, now| crate::aether::compute::compile::command(
        db, &repo, &p.plan.run.project, &args, || now,
    ).unwrap();
    let view = show(&mut db, 1_793_589_411_104 - 3_600_000);
    assert!(view.contains("Falló el paso: pruebas") && view.contains("En curso: release"));
    assert!(view.contains("no identifica la prueba") && !view.contains("/compilar avisar"));
    assert!(view.contains("vence en 1 h"));
    assert!(view.contains(&format!("/compilar recoger {} {} linux", p.id(), p.challenge())));
    assert!(!view.contains(&format!("/compilar recoger {} {} windows", p.id(), p.challenge())));
    let stale = show(&mut db, 1_793_589_411_105);
    assert!(stale.contains("pasó la fecha de vencimiento"));
    assert_eq!(db.lookup(&p.plan.run.project, p.id()).unwrap().receipt, active.receipt);
}

#[test]
fn provider_green_is_not_a_receipt_and_one_verified_platform_survives_restart() {
    let (temp, mut store, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":101}"#));
    let offer = launch(&api,&mut store,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let api = || response(&p,jobs(&p),artifacts(&p));
    let waiting = refresh_with(&api(),&mut store,&offer,Request::Status,||300,
        |_,_,_,_,_,_| panic!("status cannot download")).unwrap().0;
    assert_eq!(waiting.phase, Phase::Active);
    assert!(waiting.outcome.is_none());
    let get = |os| Request::Collect(p.challenge(), Some(os));
    let windows = refresh_with(&api(),&mut store,&waiting,get(Platform::WindowsX64),||301,receive).unwrap().0;
    assert_eq!(windows.phase, Phase::Active);
    drop(store);
    let mut store = Store::open(&temp.0).unwrap();
    let done = refresh_with(&api(),&mut store,&windows,get(Platform::LinuxX64),||302,receive).unwrap().0;
    assert_eq!(done.outcome, Some(Outcome::Passed));
    let mut report = Report::read(&done).unwrap().unwrap();
    assert!(report.parts.iter().all(|part| part.evidence.is_some()));
    report.parts[1].evidence.as_mut().unwrap().versions = json!({});
    assert_eq!(report.conclusion(), Some(Outcome::Incomplete));
    report.parts[1].evidence.as_mut().unwrap().versions = json!({"glibc_max":"2.35"});
    assert_eq!(report.conclusion(), Some(Outcome::Passed));
    report.parts[0].evidence.as_mut().unwrap().outputs[0].tested_on = None;
    assert_ne!(report.conclusion(), Some(Outcome::Passed));
    report.parts[1].job = Some(Remote::Failure);
    assert_eq!(report.conclusion(), Some(Outcome::Failed));
}

#[test]
fn invalid_confirmation_foreign_and_ambiguous_artifacts_never_download() {
    let (_tmp, mut store, p) = fixture();
    let offer = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)),&mut store,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let stop = |_: &Path, _: &str, _: u64, _: &str, _: &ExpectedIdentity, _: Option<&Path>| panic!("unexpected download");
    let no_io = Api::with(vec![]);
    assert!(refresh_with(&no_io,&mut store,&offer,Request::Collect("wrong",None),||300,stop).is_err());
    let mut also = artifacts(&p);
    also["rows"][1] = also["rows"][0].clone();
    for invalid in [also, {let mut v = artifacts(&p); v["rows"][0]["run"] = json!(2); v},
        {let mut v = artifacts(&p); v["total"] = json!(3); v}] {
        let api = response(&p,jobs(&p),invalid);
        assert!(refresh_with(&api,&mut store,&offer,Request::Collect(p.challenge(),None),||301,stop).is_err());
        assert_eq!(api.writes(),0);
    }
}

#[test]
fn a_linux_transport_error_keeps_verified_windows_and_cannot_turn_into_success() {
    let (_tmp, mut store, p) = fixture();
    let offer = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)),&mut store,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let api = response(&p,jobs(&p),artifacts(&p));
    let (out, notes) = refresh_with(&api,&mut store,&offer,Request::Collect(p.challenge(),None),||300,
        |root,slug,id,digest,want,path| if id==62 { Err("private".into()) } else {receive(root,slug,id,digest,want,path)}).unwrap();
    assert!(out.outcome.is_none());
    assert!(notes.contains("linux-x64") && !notes.contains("private"));
    let saved = Report::read(&out).unwrap().unwrap();
    assert!(saved.parts[0].evidence.is_some());
    assert!(saved.parts[1].evidence.is_none());
}

fn retained(root: &Path, slug: &str, id: u64, digest: &str, want: &ExpectedIdentity, destination: Option<&Path>)
    -> Result<ValidatedEvidence,String>
{
    let mut e = receive(root,slug,id,digest,want,destination)?;
    let dir = destination.unwrap();
    std::fs::create_dir(dir).unwrap();
    e.outputs.clear();
    for name in want.platform.output_names() {
        let content = name.as_bytes();
        std::fs::write(dir.join(&name),content).unwrap();
        e.outputs.push(FileEvidence {name:name.clone(),bytes:content.len() as u64,
            sha256:aether_run::sha256(content),smoke:CheckStatus::Passed,tested_on:Some(want.platform)});
    }
    Ok(e)
}

fn finished_with_retained_copy() -> (Temp, Store, Record, Report) {
    let (temp, mut db, p) = fixture();
    let started = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)), &mut db, &p,
        p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let api = response(&p, jobs(&p), artifacts(&p));
    let ended = refresh_with(&api, &mut db, &started, Request::Collect(p.challenge(), None), || 301, retained).unwrap().0;
    for platform in [Platform::WindowsX64, Platform::LinuxX64] {
        let api = response(&ended, jobs(&ended), artifacts(&ended));
        refresh_with(&api, &mut db, &ended, Request::Collect(p.challenge(), Some(platform)), || 302, retained).unwrap();
    }
    let report = Report::read(&ended).unwrap().unwrap();
    (temp, db, ended, report)
}

fn persisted_copy_row(db: &Store, record: &Record, platform: Platform) -> (String, String, String, String, String, i64, String, String) {
    db.conn.query_row("SELECT run_id,platform,spec,archive_id,archive_sha,archive_size,body,seal
        FROM compute_actions_copies WHERE run_id=?1 AND platform=?2", rusqlite::params![record.id(), platform.id()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?))).unwrap()
}

#[test]
fn late_copy_columns_must_match_the_validated_sealed_body_and_refusal_never_repairs_it() {
    for column in ["spec", "archive_id", "archive_sha", "archive_size"] {
        let (_temp, mut db, ended, report) = finished_with_retained_copy();
        let part = &report.parts[0];
        let before = persisted_copy_row(&db, &ended, part.platform);
        match column {
            "spec" => { db.conn.execute("UPDATE compute_actions_copies SET spec='different' WHERE run_id=?1 AND platform=?2", rusqlite::params![ended.id(), part.platform.id()]).unwrap(); }
            "archive_id" => { db.conn.execute("UPDATE compute_actions_copies SET archive_id='999' WHERE run_id=?1 AND platform=?2", rusqlite::params![ended.id(), part.platform.id()]).unwrap(); }
            "archive_sha" => { db.conn.execute("UPDATE compute_actions_copies SET archive_sha='sha256:wrong' WHERE run_id=?1 AND platform=?2", rusqlite::params![ended.id(), part.platform.id()]).unwrap(); }
            _ => { db.conn.execute("UPDATE compute_actions_copies SET archive_size=999 WHERE run_id=?1 AND platform=?2", rusqlite::params![ended.id(), part.platform.id()]).unwrap(); }
        }
        let corrupt = persisted_copy_row(&db, &ended, part.platform);
        assert!(super::super::copies::latest(&db, &ended, part).is_err(), "{column}");
        assert!(super::super::copies::remember(&db, &ended, part, part.evidence.as_ref().unwrap()).is_err(), "{column}");
        assert_eq!(persisted_copy_row(&db, &ended, part.platform), corrupt, "refusal must not repair the row");
        assert_ne!(before, corrupt);
        let api = response(&ended, jobs(&ended), artifacts(&ended));
        assert!(refresh_with(&api, &mut db, &ended, Request::Collect(ended.challenge(), None), || 400,
            |_, _, _, _, _, _| panic!("corrupt saved evidence must refuse before downloading")).is_err(), "{column}");
        assert_eq!(persisted_copy_row(&db, &ended, part.platform), corrupt, "normal re-fetch cannot repair the row");
    }
}

#[test]
fn sealed_late_body_disagreement_is_rejected_even_when_its_sha_is_recomputed() {
    let (_temp, db, ended, report) = finished_with_retained_copy();
    let part = &report.parts[0];
    let before = persisted_copy_row(&db, &ended, part.platform);
    let mut body: Value = serde_json::from_str(&before.6).unwrap();
    body["archive"]["id"] = json!(999);
    let body = serde_json::to_string(&body).unwrap();
    let seal = aether_run::sha256(body.as_bytes());
    db.conn.execute("UPDATE compute_actions_copies SET body=?1,seal=?2 WHERE run_id=?3 AND platform=?4",
        rusqlite::params![body, seal, ended.id(), part.platform.id()]).unwrap();
    assert!(super::super::copies::latest(&db, &ended, part).is_err());
}

#[test]
fn oversized_saved_body_is_rejected_without_being_replaced() {
    let (_temp, db, ended, report) = finished_with_retained_copy();
    let part = &report.parts[0];
    let oversized = "x".repeat(512 * 1024 + 1);
    let seal = aether_run::sha256(oversized.as_bytes());
    db.conn.execute_batch("PRAGMA ignore_check_constraints=ON;").unwrap();
    db.conn.execute("UPDATE compute_actions_copies SET body=?1,seal=?2 WHERE run_id=?3 AND platform=?4",
        rusqlite::params![oversized, seal, ended.id(), part.platform.id()]).unwrap();
    let row = persisted_copy_row(&db, &ended, part.platform);
    assert!(super::super::copies::latest(&db, &ended, part).is_err());
    assert!(super::super::copies::remember(&db, &ended, part, part.evidence.as_ref().unwrap()).is_err());
    assert_eq!(persisted_copy_row(&db, &ended, part.platform), row);
}

#[test]
fn late_copy_columns_remain_bound_when_the_closed_original_had_no_archive_id() {
    let (_temp, mut db, p) = fixture();
    let started = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)), &mut db, &p,
        p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let no_artifacts = response(&p, jobs(&p), json!({"total":0,"rows":[]}));
    let running = refresh_with(&no_artifacts, &mut db, &started, Request::Status, || 301, retained).unwrap().0;
    let closed = close_incomplete(&mut db, &running, p.challenge(), 302).unwrap();
    let report = Report::read(&closed).unwrap().unwrap();
    let part = &report.parts[1];
    assert!(part.artifact.is_none());

    let files = response(&closed, jobs(&closed), artifacts(&closed));
    refresh_with(&files, &mut db, &closed, Request::Collect(p.challenge(), Some(Platform::LinuxX64)), || 303, retained).unwrap();
    let latest_row = persisted_copy_row(&db, &closed, Platform::LinuxX64);
    assert!(super::super::copies::latest(&db, &closed, part).unwrap().is_some());
    db.conn.execute("UPDATE compute_actions_copies SET archive_size=archive_size+1 WHERE run_id=?1 AND platform=?2",
        rusqlite::params![closed.id(), Platform::LinuxX64.id()]).unwrap();
    let corrupt = persisted_copy_row(&db, &closed, Platform::LinuxX64);
    assert_ne!(latest_row, corrupt);
    assert!(super::super::copies::latest(&db, &closed, part).is_err());
}

#[test]
fn default_collection_reuses_only_rehashed_complete_copies_and_explicit_os_redownloads() {
    let (_temp, mut store, p) = fixture();
    let api = || response(&p, jobs(&p), artifacts(&p));
    let started = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)), &mut store, &p,
        p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let first = refresh_with(&api(), &mut store, &started, Request::Collect(p.challenge(), None), || 301, retained).unwrap().0;
    assert_eq!(first.outcome, Some(Outcome::Passed));
    let report = Report::read(&first).unwrap().unwrap();
    let windows = Path::new(report.parts[0].evidence.as_ref().unwrap().destination.as_deref().unwrap());
    std::fs::write(windows.join("aether-tui.exe"), b"changed").unwrap();

    let mut fetched = Vec::new();
    let (checked, notes) = refresh_with(&api(), &mut store, &first, Request::Collect(p.challenge(), None), || 302,
        |root, slug, id, digest, want, destination| {
            fetched.push(want.platform);
            retained(root, slug, id, digest, want, destination)
        }).unwrap();
    assert_eq!(fetched, vec![Platform::WindowsX64]);
    assert!(notes.contains("windows-x64: 5 archivos comprobados"));
    assert!(notes.contains("linux-x64: copia local completa revalidada"));
    assert_eq!(checked.outcome, Some(Outcome::Passed));

    let mut explicit = Vec::new();
    let (explicit_record, notes) = refresh_with(&api(), &mut store, &checked,
        Request::Collect(p.challenge(), Some(Platform::WindowsX64)), || 303,
        |root, slug, id, digest, want, destination| {
            explicit.push(want.platform);
            retained(root, slug, id, digest, want, destination)
        }).unwrap();
    assert_eq!(explicit, vec![Platform::WindowsX64]);
    assert!(!notes.contains("windows-x64: copia local completa revalidada"));

    let mut latest = Vec::new();
    let (_, notes) = refresh_with(&api(), &mut store, &explicit_record,
        Request::Collect(p.challenge(), None), || 304,
        |root, slug, id, digest, want, destination| {
            latest.push(want.platform);
            retained(root, slug, id, digest, want, destination)
        }).unwrap();
    assert!(latest.is_empty());
    assert_eq!(notes.matches("copia local completa revalidada").count(), 2);
}

#[test]
fn retained_checks_read_only_the_receipt_bound_copy_and_do_not_contact_github() {
    let (temp, mut db, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":101}"#));
    let started = launch(&api,&mut db,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let files = response(&p, jobs(&p), artifacts(&p));
    let result = refresh_with(&files,&mut db,&started,Request::Collect(p.challenge(),None),||301,retained).unwrap().0;
    drop(db);
    let db = Store::open(&temp.0).unwrap();
    let summary = || crate::aether::compute::local_files::summary(&db,&p.plan.run.project,p.id()).unwrap();
    let text = summary();
    assert_eq!(text.matches("5/5").count(),2,"{text}");
    assert_eq!(text.matches("SHA-256 coincide").count(),10,"{text}");
    let report = Report::read(&result).unwrap().unwrap();
    let windows_path = report.parts[0].evidence.as_ref().unwrap().destination.as_deref().unwrap();
    assert!(text.contains("Retención solicitada por Actions: 14 días, no garantizada"), "{text}");
    assert!(text.contains("archivo Actions: id 61 · 20 bytes · SHA-256 aaaaaaaaaaaa"), "{text}");
    assert!(text.contains("tamaño local coincidente:"), "{text}");
    assert!(text.contains(&format!("carpeta de copias: {windows_path}")), "{text}");
    assert!(text.contains("Si necesitas liberar espacio, revisa manualmente la retención"), "{text}");
    let folder = |part:usize| Path::new(report.parts[part].evidence.as_ref().unwrap().destination.as_deref().unwrap()).to_owned();
    std::fs::write(folder(0).join("aether-tui.exe"),"modified").unwrap();
    std::fs::remove_file(folder(1).join("aether-observer")).unwrap();
    let text = summary();
    assert!(text.contains("aether-tui.exe: modificado") && text.contains("aether-observer: faltante"),"{text}");
    assert_eq!(text.matches("4/5").count(),2);
    assert!(!text.contains("Si necesitas liberar espacio"), "{text}");
    assert_eq!(db.lookup(&p.plan.run.project,p.id()).unwrap().revision,result.revision);
}

#[test]
fn a_replacement_download_after_closure_survives_restart_without_rewriting_the_receipt() {
    let (temp, mut db, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":101}"#));
    let started = launch(&api,&mut db,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let files = || response(&p,jobs(&p),artifacts(&p));
    let closed = refresh_with(&files(),&mut db,&started,
        Request::Collect(p.challenge(),None),||301,retained).unwrap().0;
    let report = Report::read(&closed).unwrap().unwrap();
    let first = report.parts[0].evidence.as_ref().unwrap().destination.as_deref().unwrap();
    let original = Path::new(first).join("aether-tui.exe");
    std::fs::write(&original,b"do not replace").unwrap();
    let request = Request::Collect(p.challenge(),Some(Platform::WindowsX64));
    let (_, notes) = refresh_with(&files(),&mut db,&closed,request,||302,retained).unwrap();
    assert!(notes.contains("windows-x64") && !notes.contains(first));
    drop(db);
    let db = Store::open(&temp.0).unwrap();
    let updated = db.lookup(&p.plan.run.project,p.id()).unwrap();
    assert_eq!(updated.receipt,closed.receipt);
    assert_eq!(updated.revision,closed.revision);
    assert_eq!(updated.outcome,Some(Outcome::Passed));
    let latest = super::super::copies::latest(&db,&updated,&report.parts[0]).unwrap().unwrap();
    let path = latest.destination.as_deref().unwrap();
    assert_ne!(path,first);
    assert!(notes.contains(path));
    assert!(super::super::copies::latest(&db,&updated,&report.parts[1]).unwrap().is_none());
    let summary = crate::aether::compute::local_files::summary(&db,&p.plan.run.project,p.id()).unwrap();
    assert_eq!(summary.matches("5/5").count(),2,"{summary}");
    assert!(summary.contains("última copia posterior al cierre"), "{summary}");
    assert!(summary.contains("archivo Actions: id 61 · 20 bytes"), "{summary}");
    assert!(!summary.contains("Si necesitas liberar espacio"), "{summary}");
    assert_eq!(std::fs::read(&original).unwrap(),b"do not replace");
}

#[test]
fn late_evidence_stays_separate_from_an_incomplete_verdict_and_locks_the_artifact_identity() {
    let (temp, mut db, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":101}"#));
    let started = launch(&api,&mut db,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let no_files = response(&p,jobs(&p),json!({"total":0,"rows":[]}));
    let running = refresh_with(&no_files,&mut db,&started,Request::Status,||301,retained).unwrap().0;
    let offline = Api::with(vec![]);
    let repo = crate::aether::compute::source::Checkout::new(&offline, Path::new("."));
    let card = crate::aether::compute::compile::command(&mut db, &repo, &p.plan.run.project,
        &format!("ver {}", p.id()), || 301).unwrap();
    assert!(card.contains("los archivos pueden tardar") && card.contains("no cambia el veredicto"));
    let closed = close_incomplete(&mut db,&running,p.challenge(),302).unwrap();
    let request = Request::Collect(p.challenge(),Some(Platform::LinuxX64));
    refresh_with(&response(&p,jobs(&p),artifacts(&p)),&mut db,&closed,request,||303,retained).unwrap();
    drop(db);
    let mut db = Store::open(&temp.0).unwrap();
    let r = db.lookup(&p.plan.run.project,p.id()).unwrap();
    assert_eq!(r.outcome,Some(Outcome::Incomplete));
    assert_eq!(r.receipt,closed.receipt);
    let summary = crate::aether::compute::local_files::summary(&db,&p.plan.run.project,p.id()).unwrap();
    assert!(summary.contains("linux-x64: 5/5") && summary.contains("posterior al cierre"),"{summary}");
    assert!(summary.contains("archivo Actions: estado desconocido"), "{summary}");
    let mut changed = artifacts(&p);
    changed["rows"][1]["id"] = json!(63);
    let replacement = response(&p,jobs(&p),changed);
    assert!(refresh_with(&replacement,&mut db,&r,request,||304,|_,_,_,_,_,_| panic!("artifact changed")).is_err());
    assert_eq!(db.lookup(&p.plan.run.project,p.id()).unwrap().revision,closed.revision);
}

#[test]
fn low_space_names_the_affected_platform_and_preserves_the_other_receipt_for_resume() {
    let (_tmp, mut store, p) = fixture();
    let offered = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)),
        &mut store, &p, p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let api = || response(&p, jobs(&p), artifacts(&p));
    let (paused, notes) = refresh_with(&api(), &mut store, &offered, Request::Collect(p.challenge(), None), || 300,
        |dir, slug, id, digest, expected, path| {
            if id == 62 { return Err(crate::aether::compute::download::SPACE.into()); }
            retained(dir, slug, id, digest, expected, path)
        }).unwrap();
    assert!(notes.contains("712 MiB") && notes.contains("linux-x64"));
    assert!(notes.contains(&format!("/compilar recoger {} {} linux", p.id(), p.challenge())));
    assert_eq!(paused.phase, Phase::Active);
    let saved = Report::read(&paused).unwrap().unwrap();
    assert!(saved.parts[0].evidence.is_some() && saved.parts[1].evidence.is_none());
    let (completed, notes) = refresh_with(&api(), &mut store, &paused, Request::Collect(p.challenge(), None),
        || 301, |dir, slug, id, digest, expected, path| {
            assert_eq!(id, 62, "the saved Windows copy is intact");
            retained(dir, slug, id, digest, expected, path)
        }).unwrap();
    assert!(notes.contains("windows-x64: copia local completa revalidada"));
    assert_eq!(completed.outcome, Some(Outcome::Passed));
}

#[test]
fn simultaneous_refresh_collection_and_incomplete_closure_cannot_overtake_a_download() {
    let (temp, mut first, p) = fixture();
    let mut second = Store::open(&temp.0).unwrap();
    let offer = launch(&Api::with(ready(r#"{"workflow_run_id":101}"#)),
        &mut first, &p, p.challenge(), "alice", "sin-pago", || 200).unwrap();
    let api = || response(&p, jobs(&p), artifacts(&p));
    let waiting = refresh_with(&api(), &mut first, &offer, Request::Status, || 201, receive).unwrap().0;
    let windows = Request::Collect(p.challenge(), Some(Platform::WindowsX64));
    let linux = Request::Collect(p.challenge(), Some(Platform::LinuxX64));
    let (partial, _) = refresh_with(&api(), &mut first, &waiting, windows, || 202,
        |root, slug, id, digest, want, path| {
            let offline = Api::with(vec![]); // No provider reads, let alone downloads.
            for request in [Request::Status, windows, linux, Request::Collect(p.challenge(), None)] {
                let error = refresh_with(&offline, &mut second, &waiting, request, || 203,
                    |_,_,_,_,_,_| panic!("duplicate fetch")).err().unwrap();
                assert!(error.contains("otra ventana"), "{error}");
            }
            assert!(close_incomplete(&mut second, &waiting, p.challenge(), 203).is_err());
            assert_eq!(second.lookup(&p.plan.run.project, p.id()).unwrap().revision, waiting.revision);
            receive(root, slug, id, digest, want, path)
        }).unwrap();
    assert!(Report::read(&partial).unwrap().unwrap().parts[0].evidence.is_some());
    // The file remains a rendezvous point, not a persisted busy state.
    let done = refresh_with(&api(), &mut second, &partial, linux, || 204, receive).unwrap().0;
    assert_eq!(done.outcome, Some(Outcome::Passed));
}
