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

fn release_with(db:&mut Store, project:&str, recipe:&str) -> Record {
    let r = node::propose(db,project,&"a".repeat(40),recipe,"lab",10).unwrap();
    let end = node::execute(db,&r,Action::Start(r.challenge()),||11,|_,_,body|
        Ok(json!({"rid":body["rid"],"ok":true,"result":{
            "state":"ended","outcome":"ok","exit_code":0,"run":r.id(),"attempt":1,
            "epoch":1,"spec_sha":body["spec_sha"]
        }}))).unwrap();
    assert_eq!(end.phase,Phase::Ended);
    end
}

fn release(db:&mut Store, project:&str) -> Record { release_with(db,project,"release") }

fn windows_exe() -> Vec<u8> {
    let mut exe = vec![0u8;1024];
    exe[..2].copy_from_slice(b"MZ");
    exe[60] = 64;
    exe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    exe[70] = 1;
    exe[84] = 240;
    exe[86] = 2;
    exe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    exe[104..108].copy_from_slice(&4096u32.to_le_bytes());
    let section = 88 + 240;
    exe[section + 12..section + 16].copy_from_slice(&4096u32.to_le_bytes());
    exe[section + 16..section + 20].copy_from_slice(&512u32.to_le_bytes());
    exe[section + 20..section + 24].copy_from_slice(&512u32.to_le_bytes());
    exe[section + 39] = 0x20;
    exe
}

#[test]
fn windows_collection_keeps_only_valid_pe_files_in_its_separate_directory() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release_with(&mut db,&project,aether_run::windows_release::RECIPE);
    let exe = windows_exe();
    let report = collect_with(&db,&r,r.challenge(),12,&|_,_,body| Ok(reply(body,&exe)),|_|Some(4096)).unwrap();
    assert!(report.contains("Windows: 5/5"),"{report}");
    assert_eq!(verified_windows_count(&db,&r).unwrap(),5);
    let dir = directory(&db,&r).unwrap();
    assert!(dir.components().any(|part| part.as_os_str() == std::ffi::OsStr::new("windows")));
    assert!(WINDOWS_FILES.into_iter().all(|name| dir.join(name).is_file()));
    let local = super::super::local_files::summary(&db,&project,r.id()).unwrap();
    assert!(local.contains("Copia Windows") && local.contains("Copias que coinciden con la descarga: 5/5"),"{local}");

    let bad = release_with(&mut db,&project,aether_run::windows_release::RECIPE);
    let rejected = collect_with(&db,&bad,bad.challenge(),12,&|_,_,body| Ok(reply(body,b"not a PE executable")),|_|Some(4096)).unwrap();
    assert!(rejected.contains("sin verificar") && !rejected.contains("5/5"),"{rejected}");
    let bad_dir = directory(&db,&bad).unwrap();
    assert!(WINDOWS_FILES.into_iter().all(|name| !bad_dir.join(name).exists()));
    assert_eq!(verified_windows_count(&db,&bad).unwrap(),0);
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
    let partial = super::super::local_files::summary(&db, &project, r.id()).unwrap();
    assert!(partial.contains(&format!("{} de {} bytes parciales comprobados", CHUNK, content.len())), "{partial}");
    assert!(!partial.contains("archivo adicional"));
    assert!(partial.contains("4/5") && !partial.contains("carpeta de copias:"), "{partial}");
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
    assert!(report.contains(&format!("carpeta de copias: {}", path.parent().unwrap().display())), "{report}");
    let extra = path.with_file_name("not-a-product");
    fs::write(&extra, b"extra").unwrap();
    let unexpected = local();
    assert!(!unexpected.contains("carpeta de copias:") && !unexpected.contains("not-a-product"), "{unexpected}");
    fs::remove_file(extra).unwrap();
    assert_eq!(fs::read(&path).unwrap(),content);
    fs::write(&path,b"edited").unwrap();
    assert!(local().contains("aether-tui: modificado"));
    let changed = collect_with(&db,&r,r.challenge(),14,&|_,_,body| Ok(reply(body,&content)),|_|Some(4096)).unwrap();
    assert!(changed.contains("4/5") && changed.contains("sin verificar"),"{changed}");
    assert_eq!(fs::read(path).unwrap(),b"edited");
    assert_eq!(db.lookup(&project,r.id()).unwrap().revision,r.revision);
}

#[test]
fn a_changed_remote_manifest_cannot_rebind_an_interrupted_partial() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let original = vec![42;CHUNK+23];
    let changed = vec![43;CHUNK+23];
    let first = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] && body["offset"] != 0 { return Err("interrupted".into()); }
        Ok(reply(body,&original))
    },|_|Some(4096)).unwrap();
    assert!(first.contains("4/5"),"{first}");

    let calls = Cell::new(0);
    let second = collect_with(&db,&r,r.challenge(),13,&|_,_,body| {
        calls.set(calls.get()+1);
        Ok(reply(body,&changed))
    },|_|Some(4096)).unwrap();
    assert!(second.contains("4/5") && second.contains("incompleta"),"{second}");
    assert_eq!(calls.get(),1, "four already-complete files must not be fetched");
    let dir = directory(&db,&r).unwrap();
    assert!(!dir.join(FILES[0]).exists());
    assert_eq!(fs::read(dir.join(format!(".{}.0.part",FILES[0]))).unwrap(),original[..CHUNK]);
}

#[test]
fn an_unbound_or_changed_partial_is_not_adopted_or_silently_replaced() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = vec![42;CHUNK+23];
    let first = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] && body["offset"] != 0 { return Err("interrupted".into()); }
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(first.contains("4/5"),"{first}");

    let dir = directory(&db,&r).unwrap();
    let part = dir.join(format!(".{}.0.part",FILES[0]));
    fs::write(&part,b"tampered").unwrap();
    let local = super::super::local_files::summary(&db, &project, r.id()).unwrap();
    assert!(local.contains("fragmentos no verificables") && !local.contains("bytes parciales comprobados"), "{local}");
    let calls = Cell::new(0);
    let report = collect_with(&db,&r,r.challenge(),13,&|_,_,body| {
        calls.set(calls.get()+1);
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(report.contains("4/5") && report.contains("incompleta"),"{report}");
    assert_eq!(calls.get(),0, "do not fetch over a damaged partial or refetch completed files");
    assert_eq!(fs::read(part).unwrap(),b"tampered");
    assert!(!dir.join(FILES[0]).exists());
}

#[test]
fn losing_resume_metadata_does_not_adopt_or_delete_legacy_part_files() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = vec![42;CHUNK+23];
    let first = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] && body["offset"] != 0 { return Err("interrupted".into()); }
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(first.contains("4/5"),"{first}");

    let dir = directory(&db,&r).unwrap();
    let part = dir.join(format!(".{}.0.part",FILES[0]));
    fs::remove_file(dir.join(".resume-0.json")).unwrap();
    fs::remove_file(dir.join(".resume-0-0.json")).unwrap();
    let calls = Cell::new(0);
    let report = collect_with(&db,&r,r.challenge(),13,&|_,_,body| {
        calls.set(calls.get()+1);
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(report.contains("4/5") && report.contains("incompleta"),"{report}");
    assert_eq!(calls.get(),0, "do not fetch over a damaged partial or refetch completed files");
    assert_eq!(fs::read(part).unwrap(),content[..CHUNK]);
}

#[test]
fn a_durable_block_stamp_can_reconcile_a_cut_before_part_publication() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db,&project);
    let content = vec![42;CHUNK+23];
    let first = collect_with(&db,&r,r.challenge(),12,&|_,_,body| {
        if body["file"] == FILES[0] && body["offset"] != 0 { return Err("interrupted".into()); }
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(first.contains("4/5"),"{first}");

    let dir = directory(&db,&r).unwrap();
    fs::remove_file(dir.join(format!(".{}.0.part",FILES[0]))).unwrap();
    let offset = Cell::new(false);
    let resumed = collect_with(&db,&r,r.challenge(),13,&|_,_,body| {
        if body["file"] == FILES[0] && !offset.replace(true) { assert_eq!(body["offset"],0); }
        Ok(reply(body,&content))
    },|_|Some(4096)).unwrap();
    assert!(resumed.contains("5/5"),"{resumed}");
    assert!(offset.get());
    assert_eq!(fs::read(dir.join(FILES[0])).unwrap(),content);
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

#[test]
fn malformed_part_names_never_shift_offsets_or_become_cleanup_candidates() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db, &project);
    let dir = directory(&db,&r).unwrap();
    let mut current = db.dir.clone();
    for part in dir.strip_prefix(&db.dir).unwrap().components() {
        current.push(part.as_os_str());
        super::super::store::private_dir(&current).unwrap();
    }
    for suffix in ["part", "00.part", "+0.part", "1.part", "18446744073709551615.part"] {
        let path = dir.join(format!(".{}.{suffix}", FILES[0]));
        fs::write(&path, b"untrusted").unwrap();
        let report = collect_with(&db, &r, r.challenge(), 12, &|_, _, msg| {
            assert_ne!(msg["file"], FILES[0], "unknown partial must not be adopted");
            Ok(reply(msg,b"abc"))
        }, |_| Some(4096)).unwrap();
        assert!(report.contains("4/5"), "{report}");
        assert_eq!(fs::read(&path).unwrap(), b"untrusted");
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_complete_unrecorded_file_cannot_supersede_an_earlier_binding() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let r = release(&mut db, &project);
    let original = vec![9; CHUNK + 1];
    let changed = vec![8; CHUNK + 1];
    collect_with(&db,&r,r.challenge(),12,&|_,_,msg| {
        if msg["file"] == FILES[0] && msg["offset"] != 0 { return Err("cut".into()); }
        Ok(reply(msg,&original))
    }, |_| Some(4096)).unwrap();
    let dir = directory(&db, &r).unwrap();
    let path = dir.join(FILES[0]);
    fs::write(&path, &changed).unwrap();
    let report = collect_with(&db, &r, r.challenge(), 13,
        &|_,_,msg| Ok(reply(msg, &changed)), |_| Some(4096)).unwrap();
    assert!(report.contains("4/5") && report.contains("sin verificar"), "{report}");
    assert_eq!(fs::read(path).unwrap(), changed);
    assert!(dir.join(".resume-0.json").is_file());
}
