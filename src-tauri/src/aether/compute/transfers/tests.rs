use super::*;
use crate::aether::compute::{machines::Role, remote::{tests::fixture,Action}, store::Phase};
use std::cell::Cell;

fn padded(bytes:&[u8]) -> String {
    let mut data = machines::b64_encode(bytes);
    while data.len()%4 != 0 { data.push('='); }
    data
}

fn reply(body:&Value, bytes:&[u8]) -> Value {
    let start = body["offset"].as_u64().unwrap() as usize;
    let chunk = &bytes[start..(start + CHUNK).min(bytes.len())];
    json!({"rid":body["rid"],"ok":true,"result":{
        "run":body["run"],"attempt":1,"epoch":body["epoch"],"spec_sha":body["spec_sha"],
        "file":body["file"],"offset":start,"chunk_bytes":chunk.len(),"chunk_sha256":sha256(chunk),
        "total_bytes":bytes.len(),"sha256":sha256(bytes),"data_b64":padded(chunk)
    }})
}

fn release(db:&mut Store, project:&str) -> Record {
    let r = node::propose(db,project,&"a".repeat(40),"release","lab",10).unwrap();
    let end = node::execute(db,&r,Action::Start(r.challenge()),||11,|_,_,body|
        Ok(json!({"rid":body["rid"],"ok":true,"result":{
            "state":"ended","outcome":"ok","exit_code":0,"run":r.id(),"attempt":1,
            "epoch":1,"spec_sha":body["spec_sha"]
        }}))).unwrap();
    assert_eq!(end.phase,Phase::Ended);
    end
}

#[test]
fn interrupted_collection_resumes_without_overwriting_other_finals_or_requiring_another_build() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = vec![42;CHUNK+23];
    let first = Cell::new(true);
    let report = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] && body["offset"] != 0 { return Err("interrupted".into()); }
        Ok(reply(body,&content))
    },|_| Some(4096)).unwrap();
    assert!(report.contains("4/5"),"{report}");
    let again = collect_with(&db,&r,r.challenge(),13,&|_,_,body| {
        if body["file"] == FILES[0] && first.replace(false) { assert_eq!(body["offset"],CHUNK as u64); }
        Ok(reply(body,&content))
    },|_| Some(4096)).unwrap();
    assert!(!first.get());
    assert!(again.contains("5/5") && again.contains(&sha256(&content)),"{again}");
    assert!(saved(&db,&r).unwrap().unwrap().contains("5/5"));
    let local = || super::super::local_files::summary(&db, &project, r.id()).unwrap();
    let report = local();
    assert_eq!(report.matches("SHA-256 coincide").count(), 5, "{report}");
    assert!(!report.contains("extra") && !report.contains("Windows"));
    let path = directory(&db,&r).unwrap().join(FILES[0]);
    assert_eq!(fs::read(&path).unwrap(),content);
    fs::write(&path,b"edited").unwrap();
    assert!(local().contains("aether-tui: modificado"));
    let changed = collect_with(&db,&r,r.challenge(),14,&|_,_,body| Ok(reply(body,&content)),|_|Some(4096)).unwrap();
    assert!(changed.contains("4/5") && changed.contains("sin verificar"),"{changed}");
    assert_eq!(fs::read(path).unwrap(),b"edited");
    assert_eq!(db.lookup(&project,r.id()).unwrap().revision,r.revision);
}

#[test]
fn no_receive_before_proof_or_after_a_grant_revocation_and_no_writes_on_low_disk() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = node::propose(&mut db,&project,&"b".repeat(40),"release","lab",9).unwrap();
    let never = |_:&Path, _:&machines::Machine, _:&Value| panic!("unauthorized SSH");
    assert!(collect_with(&db,&draft,draft.challenge(),10,&never,|_|Some(4096)).is_err());
    let r = release(&mut db,&project);
    assert!(collect_with(&db,&r,"wrong",12,&never,|_|Some(4096)).is_err());
    let low = collect_with(&db,&r,r.challenge(),12,&|_,_,body|Ok(reply(body,b"abc")),|_|Some(1)).unwrap();
    assert!(low.contains("espacio") && low.contains("0/5"));
    for file in FILES { assert!(!directory(&db,&r).unwrap().join(file).exists()); }
    machines::set_grant(&db.conn,"lab",&project,Role::Build,false,1,13).unwrap();
    assert!(collect_with(&db,&r,r.challenge(),14,&never,|_|Some(4096)).is_err());
}

#[test]
fn wrong_epoch_or_digest_or_zero_progress_does_not_publish_or_spin() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    for (field,value) in [("epoch",json!(3)),("sha256",json!("a".repeat(64))),
        ("chunk_sha256",json!("b".repeat(64))),("total_bytes",json!(9))] {
        let calls = Cell::new(0);
        let report = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
            calls.set(calls.get()+1);
            let mut answer = reply(body,b"abc");
            answer["result"][field] = value.clone();
            Ok(answer)
        },|_|Some(4096)).unwrap();
        assert_eq!(calls.get(),5);
        assert!(report.contains("0/5"),"{report}");
        for file in FILES { assert!(!directory(&db,&r).unwrap().join(file).exists()); }
    }
}

#[test]
fn canonical_chunk_shapes_only() {
    for v in [b"".as_slice(),b"x",b"xy",b"xyz",b"longer bytes"] {
        assert_eq!(decode64(&padded(v)).as_deref(),Some(v));
    }
    for text in ["A===","AA=A","AB==","AAB="] { assert!(decode64(text).is_none(),"{text}"); }
    assert!(!FILES.contains(&"aether-tui.exe"));
}

#[test]
fn a_recollection_reuses_only_saved_complete_copies_after_local_rehash() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = b"verified linux binary";
    let first = collect_with(&db,&r,r.challenge(),12,&|_,_,body| Ok(reply(body,content)),|_|Some(4096)).unwrap();
    assert!(first.contains("5/5"),"{first}");

    let reused = collect_with(&db,&r,r.challenge(),13,&|_,_,_| panic!("all recorded copies are reusable"),|_|Some(4096)).unwrap();
    assert!(reused.contains("5/5") && reused.contains("reutilizada"),"{reused}");

    let path = directory(&db,&r).unwrap().join(FILES[0]);
    fs::write(&path,b"corrupt! linux binary").unwrap();
    let calls = Cell::new(0);
    let report = collect_with(&db,&r,r.challenge(),14,&|_,_,body| {
        calls.set(calls.get()+1);
        assert_eq!(body["file"],FILES[0]);
        Ok(reply(body,content))
    },|_|Some(4096)).unwrap();
    assert_eq!(calls.get(),0,"a changed final cannot be re-certified against a different remote copy");
    assert!(report.contains("4/5") && report.contains("sin verificar"),"{report}");
    assert_eq!(fs::read(&path).unwrap(),b"corrupt! linux binary");
    assert!(super::super::local_files::summary(&db,&project,r.id()).unwrap().contains("aether-tui: modificado"));

    fs::remove_file(&path).unwrap();
    let mismatch = collect_with(&db,&r,r.challenge(),15,&|_,_,body| {
        assert_eq!(body["file"],FILES[0]);
        Ok(reply(body,b"the output changed after collection"))
    },|_|Some(4096)).unwrap();
    assert!(mismatch.contains("4/5") && !path.exists(),"{mismatch}");
    let retry = collect_with(&db,&r,r.challenge(),16,&|_,_,body| {
        assert_eq!(body["file"],FILES[0]);
        Ok(reply(body,content))
    },|_|Some(4096)).unwrap();
    assert!(retry.contains("5/5"));
    assert_eq!(fs::read(path).unwrap(),content);
}

#[test]
fn completed_file_progress_is_saved_before_a_later_transport_refusal() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = b"first binary is durable";
    let error = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] { return Ok(reply(body,content)); }
        Err("host_key_rejected: test refusal".into())
    },|_|Some(4096)).unwrap_err();
    assert!(error.contains("clave del servidor"));

    let summary: String = db.conn.query_row("SELECT summary FROM compute_linux_copies WHERE run_id=?1",[r.id()],|row| row.get(0)).unwrap();
    let copies: [Copy;5] = serde_json::from_str(&summary).unwrap();
    let digest = sha256(content);
    assert!(matches!(&copies[0],Copy::Complete { bytes,sha256 } if *bytes == content.len() as u64 && sha256 == &digest));
    for copy in &copies[1..] { assert!(!matches!(copy,Copy::Complete { .. })); }
    assert_eq!(fs::read(directory(&db,&r).unwrap().join(FILES[0])).unwrap(),content);
}
