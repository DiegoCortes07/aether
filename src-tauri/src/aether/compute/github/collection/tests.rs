use super::*;
use crate::aether::compute::evidence::FileEvidence;
use crate::aether::compute::github::tests::{fixture, provider_run, ready, user, repository, Api};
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
        failed_tests_complete: true, failures: vec![], versions: json!({}), step_times_ms: json!({}),
        destination: Some(path.unwrap().display().to_string()),
    };
    for n in 0..5 {
        result.outputs.push(FileEvidence {name: format!("file{n}"),bytes:10,sha256:"c".repeat(64),
            smoke:CheckStatus::Passed,tested_on:Some(platform)});
    }
    Ok(result)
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

#[test]
fn retained_checks_read_only_the_receipt_bound_copy_and_do_not_contact_github() {
    let (temp, mut db, p) = fixture();
    let api = Api::with(ready(r#"{"workflow_run_id":101}"#));
    let started = launch(&api,&mut db,&p,p.challenge(),"alice","sin-pago",||200).unwrap();
    let files = response(&p, jobs(&p), artifacts(&p));
    let result = refresh_with(&files,&mut db,&started,Request::Collect(p.challenge(),None),||301,
        |root, slug, id, digest, want, destination| {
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
        }).unwrap().0;
    drop(db);
    let db = Store::open(&temp.0).unwrap();
    let summary = || crate::aether::compute::local_files::summary(&db,&p.plan.run.project,p.id()).unwrap();
    let text = summary();
    assert_eq!(text.matches("5/5").count(),2,"{text}");
    assert_eq!(text.matches("SHA-256 coincide").count(),10,"{text}");
    let report = Report::read(&result).unwrap().unwrap();
    let folder = |part:usize| Path::new(report.parts[part].evidence.as_ref().unwrap().destination.as_deref().unwrap()).to_owned();
    std::fs::write(folder(0).join("aether-tui.exe"),"modified").unwrap();
    std::fs::remove_file(folder(1).join("aether-observer")).unwrap();
    let text = summary();
    assert!(text.contains("aether-tui.exe: modificado") && text.contains("aether-observer: faltante"),"{text}");
    assert_eq!(text.matches("4/5").count(),2);
    assert_eq!(db.lookup(&p.plan.run.project,p.id()).unwrap().revision,result.revision);
}
