use super::*;
use super::super::{
    machines::{self, Machine, Role},
    remote::tests::{fixture_for, Temp},
};
use crate::aether::workspace::{pin_git_env, Runner, SystemRunner};
use serde_json::json;
use std::{cell::Cell, fs, process::Command};

fn temp() -> Temp {
    let t = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&t.0).unwrap();
    t
}

fn offer(bytes: &[u8]) -> Bundle {
    Bundle {
        version: 1, run: "1".repeat(32), attempt: 1, epoch: 1, spec_sha: "2".repeat(64),
        project: "3".repeat(64), base: "4".repeat(40), commit: "5".repeat(40),
        files: 2, bytes: bytes.len() as u64, sha256: sha256(bytes),
    }
}

fn block(b: &Bundle, bytes: &[u8], offset: u64) -> Value {
    let start = offset as usize;
    let end = (start + CHUNK_BYTES).min(bytes.len());
    let data = &bytes[start..end];
    let mut encoded = machines::b64_encode(data);
    while encoded.len() % 4 != 0 { encoded.push('='); }
    json!({
        "run":b.run, "attempt":1, "epoch":b.epoch, "spec_sha":b.spec_sha, "sha256":b.sha256,
        "offset":offset, "data":encoded, "chunk_sha256":sha256(data),
        "next_offset":end, "complete":end == bytes.len(),
    })
}

#[test]
fn explicit_retry_revalidates_partial_bytes_and_skips_acknowledged_chunks() {
    let t = temp();
    let bytes = vec![42; CHUNK_BYTES + 4];
    let b = offer(&bytes);
    for free in [None,Some(512)] {
        assert!(receive(&t.0, &b, free, |_| panic!("low or unknown free space")).is_err());
    }
    let calls = Cell::new(0);
    let interrupted = receive(&t.0, &b, Some(2048), |n| {
        calls.set(calls.get() + 1);
        if n == 0 { Ok(block(&b, &bytes, n)) } else { Err("offline".into()) }
    });
    assert!(interrupted.is_err());
    assert_eq!(calls.get(), 2);
    assert!(!t.0.join("result.pack").exists());
    let path = receive(&t.0, &b, Some(2048), |n| {
        assert_eq!(n, CHUNK_BYTES as u64);
        calls.set(calls.get() + 1);
        Ok(block(&b, &bytes, n))
    }).unwrap();
    assert_eq!(calls.get(), 3);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::write(&path, vec![43; bytes.len()]).unwrap();
    assert!(receive(&t.0, &b, Some(2048), |_| panic!("never overwrite")).is_err());
}

#[test]
fn mismatched_identity_seal_progress_or_padding_cannot_publish_a_pack() {
    let bytes = [5u8; 34];
    let b = offer(&bytes);
    for (field, value) in [
        ("run", json!("bad")), ("spec_sha", json!("bad")), ("epoch",json!(2)),
        ("attempt",json!(2)), ("offset",json!(1)), ("next_offset",json!(33)),
        ("complete",json!(false)), ("sha256",json!("bad")), ("chunk_sha256",json!("bad")),
        ("data",json!(machines::b64_encode(&bytes))), ("extra",json!(null)),
    ] {
        let t = temp();
        let mut bad = block(&b, &bytes, 0);
        bad[field] = value;
        assert!(receive(&t.0, &b, Some(2048), |_| Ok(bad.clone())).is_err(), "{field}");
        assert!(!t.0.join("result.pack").exists());
    }
    let t = temp();
    let changed = [6;34];
    assert!(receive(&t.0, &b, Some(2048), |n| Ok(block(&b,&changed,n))).is_err());
    assert!(!t.0.join("result.pack").exists());
}

// Only isolated fixture repositories: no ambient hooks, network, signing or credentials.
fn git(root: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    pin_git_env(&mut cmd);
    let output = cmd.current_dir(root)
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_DATE", "2025-06-12T12:00:00Z").env("GIT_COMMITTER_DATE", "2025-06-12T12:00:00Z")
        .args(["-c","user.name=Fixture","-c","user.email=test@invalid","-c","core.autocrlf=false"])
        .args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn base_repo(root: &Path) -> String {
    git(root, &["init","--quiet","--template=","--object-format=sha1"]);
    fs::write(root.join("README.md"), "base\n").unwrap();
    git(root, &["add","README.md"]);
    git(root, &["commit","-qm","base"]);
    git(root, &["rev-parse","HEAD"])
}

fn never(_: &Path, _: &Machine, _: &Value) -> Result<Value,String> {
    panic!("no SSH without a specific authorized operation")
}

fn completed(repo: &Checkout<'_>, base: &str) -> (Temp, Store, String, Record) {
    let (state, mut db, p) = fixture_for(Role::Agent, &repo.project_key().unwrap());
    let propose = format!("lab codex {base} -- Fix the parser");
    continuity::command(&mut db, repo, &p, &propose, ||10, &never, ||Ok(())).unwrap();
    let r = db.list(Some(&p)).unwrap().remove(0);
    let preview = format!("resultado {}", r.id());
    assert!(continuity::command(&mut db, repo, &p, &preview, ||11, &never, ||Ok(())).is_err());
    let start = format!("confirmar {} {} builder work sin-pago", r.id(), r.challenge());
    let view = continuity::command(&mut db, repo, &p, &start, ||12, &|_,_,q| {
        assert_eq!(q["op"],"agent_start");
        Ok(json!({"ok":true,"rid":q["rid"],"result":{
            "run":q["run"],"attempt":1,"epoch":1,"spec_sha":q["spec_sha"],
            "state":"ended","reason":"completed","exit_code":0,"quota_until_ms":null
        }}))
    }, ||Ok(())).unwrap();
    assert!(view.contains(&format!("/llevar {preview}")));
    let partial = format!("parcial {}", r.id());
    assert!(continuity::command(&mut db,repo,&p,&partial,||13,&never,||Ok(())).is_err());
    let ended = db.lookup(&p,r.id()).unwrap();
    (state, db, p, ended)
}

fn manifest(r: &Record, bytes: &[u8], commit: &str) -> Bundle {
    let t = continuity::result_target(r).unwrap();
    Bundle {
        run: r.id().into(), epoch:r.plan.run.epoch, spec_sha:t.wire_sha,
        base:r.plan.run.source_sha.clone(), project:r.plan.run.project.clone(),
        commit:commit.into(), files:if bytes.is_empty() { 0 } else { 2 }, ..offer(bytes)
    }
}

#[test]
fn separate_manifest_and_collection_leave_local_changes_index_and_refs_untouched() {
    let pc = temp();
    let worker = temp();
    let base = base_repo(&pc.0);
    assert_eq!(base_repo(&worker.0), base);
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let (_state, mut db, p, r) = completed(&repo,&base);

    for (root,text) in [(&pc.0,"unpublished"),(&worker.0,"from agent")] {
        fs::create_dir(root.join("notes")).unwrap();
        fs::write(root.join("notes/log.txt"), text).unwrap();
        fs::write(root.join("README.md"), text).unwrap();
    }
    fs::create_dir_all(pc.0.join(".git/info")).unwrap();
    fs::write(pc.0.join(".git/info/exclude"), "notes/\n").unwrap();
    git(&worker.0, &["add","."]);
    git(&worker.0, &["commit","-qm","result"]);
    let commit = git(&worker.0, &["rev-parse","HEAD"]);
    let pack = SystemRunner.local_compute_pack(&worker.0,&commit,Some(&base)).unwrap();
    let b = manifest(&r,&pack,&commit);
    let refs = git(&pc.0,&["show-ref"]);
    let index = fs::read(pc.0.join(".git/index")).unwrap();
    let preview = format!("resultado {}",r.id());
    let collect = format!("recoger {} {}",r.id(),challenge(&b).unwrap());
    assert!(continuity::command(&mut db,&repo,&p,&collect,||19,&never,||Ok(())).is_err());
    let proposal = continuity::command(&mut db,&repo,&p,&preview,||20,&|_,m,q| {
        assert_eq!(m.id,"lab");
        assert_eq!(q["op"],"agent_result");
        assert_eq!(q["spec_sha"],b.spec_sha);
        assert_eq!(q.as_object().unwrap().len(),7);
        Ok(json!({"rid":q["rid"],"ok":true,"result":b}))
    },||Ok(())).unwrap();
    assert!(proposal.contains(&collect) && proposal.contains(&b.sha256));
    let patch = format!("parche {} {}", r.id(), challenge(&b).unwrap());
    assert!(continuity::command(&mut db,&repo,&p,&patch,||20,&never,||Ok(())).is_err());
    assert!(!db.dir.join("exports").exists());
    assert_eq!(continuity::command(&mut db,&repo,&p,&preview,||21,&never,||Ok(())).unwrap(),proposal);
    let wrong = format!("recoger {} {}", r.id(), r.challenge());
    assert!(continuity::command(&mut db,&repo,&p,&wrong,||22,&never,||Ok(())).is_err());
    let report = continuity::command(&mut db,&repo,&p,&collect,||23,&|_,_,q| {
        assert_eq!(q["op"],"agent_recv");
        assert_eq!(q["sha256"], b.sha256);
        assert_eq!(q["spec_sha"],b.spec_sha);
        Ok(json!({"rid":q["rid"],"ok":true,"result":block(&b,&pack,q["offset"].as_u64().unwrap())}))
    },||Ok(())).unwrap();
    for word in ["cuarentena","Riesgos de colisión (2)","README.md","notes/log.txt","ignorado"] {
        assert!(report.contains(word),"{word}: {report}");
    }
    assert!(!report.contains("from agent"));
    machines::set_grant(&db.conn,"lab",&p,Role::Agent,false,1,24).unwrap();
    assert_eq!(continuity::command(&mut db,&repo,&p,&collect,||25,&never,||Ok(())).unwrap(),report);
    assert!(report.contains(&patch));
    let export = continuity::command(&mut db,&repo,&p,&patch,||26,&never,||Ok(())).unwrap();
    let path = db.dir.join("exports").join(r.id()).join("changes.patch");
    let bytes = fs::read(&path).unwrap();
    assert!(export.contains(&sha256(&bytes)) && !export.contains("from agent"));
    let contents = String::from_utf8(bytes).unwrap();
    assert!(contents.contains("+from agent") && !contents.contains("unpublished"));
    assert_eq!(continuity::command(&mut db,&repo,&p,&patch,||27,&never,||Ok(())).unwrap(),export);
    fs::write(&path,"preserve").unwrap();
    assert!(continuity::command(&mut db,&repo,&p,&patch,||28,&never,||Ok(())).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(),"preserve");
    assert_eq!(git(&pc.0,&["show-ref"]),refs);
    assert_eq!(fs::read(pc.0.join(".git/index")).unwrap(),index);
    assert_eq!(fs::read_to_string(pc.0.join("README.md")).unwrap(),"unpublished");
    assert_eq!(fs::read_to_string(pc.0.join("notes/log.txt")).unwrap(),"unpublished");
}

#[test]
fn bad_envelope_or_wrong_digest_cannot_cache_an_offer_and_revocation_blocks_contact() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner,&pc.0);
    let (_state, mut db, p, r) = completed(&repo,&base);
    let cmd = format!("resultado {}", r.id());
    let b = manifest(&r,&[44;32],&"f".repeat(40));
    for n in 0..3 {
        let error = continuity::command(&mut db,&repo,&p,&cmd,||20,&|_,_,q| {
            let mut reply = json!({"rid":q["rid"],"ok":true,"result":b});
            match n {
                0 => reply["rid"] = json!(0),
                1 => reply["result"]["spec_sha"] = json!(r.digest),
                _ => reply["extra"] = json!(true),
            }
            Ok(reply)
        },||Ok(())).unwrap_err();
        assert!(!error.contains(&r.digest));
    }
    continuity::command(&mut db,&repo,&p,&cmd,||21,&|_,_,q|
        Ok(json!({"rid":q["rid"],"ok":true,"result":b})),||Ok(())).unwrap();
    machines::set_grant(&db.conn,"lab",&p,Role::Agent,false,1,22).unwrap();
    let collect = format!("recoger {} {}",r.id(),challenge(&b).unwrap());
    assert!(continuity::command(&mut db,&repo,&p,&collect,||23,&never,||Ok(())).is_err());
}

#[test]
fn empty_offer_never_requests_bytes_or_claims_success() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner,&pc.0);
    let (_state, mut db, p, r) = completed(&repo,&base);
    let b = manifest(&r,&[],&base);
    let cmd = format!("resultado {}",r.id());
    let response = continuity::command(&mut db,&repo,&p,&cmd,||20,&|_,_,q|
        Ok(json!({"rid":q["rid"],"ok":true,"result":b})),||Ok(())).unwrap();
    assert!(response.contains("sin cambios") && !response.contains("recoger"));
    let local = inventory(&db, &r).unwrap();
    assert!(local.contains("sin cambios") && !local.contains("/llevar recoger"));
    let collect = format!("recoger {} {}",r.id(),challenge(&b).unwrap());
    assert!(continuity::command(&mut db,&repo,&p,&collect,||21,&never,||Ok(())).is_err());
}

#[test]
fn pin_failure_stops_follow_up_requests_and_does_not_expose_transport_errors() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner,&pc.0);
    let (_state, mut db, p, r) = completed(&repo,&base);
    let cmd = format!("resultado {}",r.id());
    let error = continuity::command(&mut db,&repo,&p,&cmd,||20,&|_,_,_|
        Err("host_key_rejected: private details".into()),||Ok(())).unwrap_err();
    assert!(error.contains("bloqueado") && !error.contains("private details"));
    assert!(continuity::command(&mut db,&repo,&p,&cmd,||21,&never,||Ok(())).is_err());
}

#[test]
fn inventory_without_offer_is_read_only_and_points_to_remote_preview() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let (_state, db, _, r) = completed(&repo, &base);
    let dir = db.dir.join("results").join(r.id());
    assert!(!dir.exists());
    let text = inventory(&db, &r).unwrap();
    let mut db = db;
    let route = format!("archivos {}", &r.id()[..12]);
    let local = continuity::command(&mut db, &repo, &r.plan.run.project, &route, || 50, &never,
        || panic!("a passive inventory never needs a fresh terminal listing")).unwrap();
    assert_eq!(text, local);
    assert!(continuity::command(&mut db, &repo, &r.plan.run.project, &format!("{route} extra"), || 51,
        &never, || panic!("unexpected idle probe")).is_err());
    assert!(!dir.exists(), "inventory does not create the results directory");
    assert!(text.contains(r.id()));
    assert!(text.contains("remoto: /llevar resultado"));
    assert!(!text.contains("sin cambios"));
}

#[test]
fn inventory_rehashes_complete_pack_and_only_offers_local_patch_export() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let (_state, db, _, r) = completed(&repo, &base);
    let payload = b"frozen pack bytes with sufficient length";
    let b = manifest(&r, payload, &"c".repeat(40));
    let dir = db.dir.join("results").join(r.id());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("offer.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    fs::write(dir.join("result.pack"), payload).unwrap();

    let text = inventory(&db, &r).unwrap();
    let key = challenge(&b).unwrap();
    assert!(text.contains("paquete local completo"));
    assert!(text.contains(&b.sha256));
    assert!(text.contains(&format!("local: /llevar parche {} {key}", r.id())));
    assert!(!text.contains("integrado"));
    assert!(!text.contains("aprobado para"));
}

#[test]
fn inventory_counts_only_verified_retained_parts_and_never_trusts_a_prefix_as_complete() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let (_state, db, _, r) = completed(&repo, &base);
    let payload = vec![42; CHUNK_BYTES + 3];
    let b = manifest(&r, &payload, &"d".repeat(40));
    let dir = db.dir.join("results").join(r.id());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("offer.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    let mut first = sha256(&payload[..CHUNK_BYTES]).into_bytes();
    first.extend_from_slice(&payload[..CHUNK_BYTES]);
    fs::write(dir.join("0.part"), first).unwrap();

    let text = inventory(&db, &r).unwrap();
    assert!(text.contains("1/2 bloques locales con huella coincidente"));
    assert!(text.contains("524288"));
    assert!(text.contains(&format!("remoto: /llevar recoger {} {}", r.id(), challenge(&b).unwrap())));
    assert!(!text.contains("paquete local completo"));
}

#[test]
fn inventory_rejects_wrong_identity_and_reports_corrupt_local_bytes_without_export_command() {
    let pc = temp();
    let base = base_repo(&pc.0);
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let (_state, db, _, r) = completed(&repo, &base);
    let payload = b"frozen pack bytes with sufficient length";
    let mut b = manifest(&r, payload, &"e".repeat(40));
    b.run = "f".repeat(32);
    let dir = db.dir.join("results").join(r.id());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("offer.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    assert!(inventory(&db, &r).is_err());

    let b = manifest(&r, payload, &"e".repeat(40));
    fs::write(dir.join("offer.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    fs::write(dir.join("0.part"), b"untrusted chunk prefix").unwrap();
    let text = inventory(&db, &r).unwrap();
    assert!(text.contains("fragmento local no verificado"));
    assert!(!text.contains("local: /llevar parche"));

    fs::write(dir.join("result.pack"), b"wrong local pack").unwrap();
    let text = inventory(&db, &r).unwrap();
    assert!(text.contains("hay un paquete local"));
    assert!(!text.contains("SHA-256 verificado"));
    assert!(!text.contains("local: /llevar parche"));
}

#[test]
fn suspended_work_has_a_distinct_offer_key_and_quarantine_path_and_never_passes() {
    let _ = collected_suspension();
}

fn collected_suspension() -> (Temp, Temp, Store, String, Record, Bundle) {
    use super::super::store::Outcome;
    let pc = temp();
    let worker = temp();
    let base = base_repo(&pc.0);
    assert_eq!(base_repo(&worker.0),base);
    let repo = Checkout::new(&SystemRunner,&pc.0);
    let (_state,mut db,p) = fixture_for(Role::Agent, &repo.project_key().unwrap());
    let proposal = format!("lab codex {base} -- Document this change");
    continuity::command(&mut db,&repo,&p,&proposal,||1,&never,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let id = draft.id();
    let start = format!("confirmar {id} {} builder work sin-pago",draft.challenge());
    let reply = |q:&Value,state:&str,reason:&str| Ok(json!({"rid":q["rid"],"ok":true,"result":{
        "run":q["run"],"attempt":1,"epoch":1,"spec_sha":q["spec_sha"],
        "state":state,"reason":reason,"exit_code":2,"quota_until_ms":null
    }}));
    let wait = continuity::command(&mut db,&repo,&p,&start,||2,&|_,_,q|
        reply(q,"waiting","quota"),||Ok(())).unwrap();
    let invoke = |db:&mut Store,args:&str,request:&Transport<'_>| {
        continuity::command(db,&repo,&p,args,||3,request,||panic!("no agent is launched"))
    };
    let partial = format!("parcial {id}");
    assert!(invoke(&mut db,&partial,&never).is_err());
    let suspend = wait.lines().find(|line| line.starts_with("/llevar suspender ")).unwrap();
    let saved = invoke(&mut db,suspend.strip_prefix("/llevar ").unwrap(),&|_,_,q| {
        assert_eq!(q["op"],"agent_suspend");
        reply(q,"suspended","quota_checkpoint")
    }).unwrap();
    assert!(saved.contains(&partial));
    assert!(invoke(&mut db,&format!("resultado {id}"),&never).is_err());
    let local = format!("archivos {id}");
    assert!(invoke(&mut db,&local,&never).unwrap().contains(&partial));
    let r = db.lookup(&p,id).unwrap();
    let target = continuity::suspension::target(&db,&r).unwrap();
    fs::write(worker.0.join("README.md"),"unfinished").unwrap();
    git(&worker.0,&["commit","-qam","checkpoint"]);
    let commit = git(&worker.0,&["rev-parse","HEAD"]);
    let pack = SystemRunner.local_compute_pack(&worker.0,&commit,Some(&base)).unwrap();
    let b = Bundle {
        run:id.into(), project:p.clone(), base:base.clone(), spec_sha:target.wire_sha, commit, files:1,
        ..offer(&pack)
    };
    let preview = invoke(&mut db,&partial,&|_,_,q| {
        assert_eq!(q["op"],"agent_checkpoint");
        Ok(json!({"rid":q["rid"],"ok":true,"result":b}))
    }).unwrap();
    let collect = preview.lines().find_map(|line| line.strip_prefix("/llevar ").filter(|line|
        line.starts_with("recoger "))).unwrap();
    assert!(collect.contains("parcial-") && preview.contains("trabajo parcial"));
    let wrong = format!("recoger {id} {}",challenge(&b).unwrap());
    assert!(invoke(&mut db,&wrong,&never).is_err());
    let report = invoke(&mut db,collect,&|_,_,q| {
        assert_eq!(q["op"],"agent_checkpoint_recv");
        assert_eq!(q["sha256"],b.sha256);
        Ok(json!({"rid":q["rid"],"ok":true,"result":block(&b,&pack,0)}))
    }).unwrap();
    assert!(report.contains("trabajo parcial") && report.contains("cuarentena"));
    assert!(db.dir.join("checkpoints").join(id).join("result.pack").is_file());
    let completed_dir = db.dir.join("results").join(id);
    assert!(!completed_dir.exists());
    // Even identical bytes cannot be substituted from the completed namespace.
    fs::create_dir_all(&completed_dir).unwrap();
    let substituted = completed_dir.join("result.pack");
    fs::write(&substituted, &pack).unwrap();
    assert!(quarantine::inspect(&db, &repo, &b, &substituted).is_err());
    assert!(continuity::result_target(&r).is_err());
    let patch = collect.replacen("recoger ","parche ",1);
    let inventory = invoke(&mut db,&local,&never).unwrap();
    assert!(inventory.contains(&patch) && inventory.contains("trabajo parcial"));
    assert!(invoke(&mut db,&patch,&never).unwrap().contains("trabajo parcial"));
    assert_eq!(git(&pc.0,&["rev-parse","HEAD"]),base);
    assert_eq!(fs::read_to_string(pc.0.join("README.md")).unwrap(),"base\n");
    let closed = db.lookup(&p,id).unwrap();
    assert_eq!(closed.outcome,Some(Outcome::Incomplete));
    assert_eq!(closed.revision,r.revision);
    assert!(super::super::briefing::overview(&db,Some(&p),4,true,"").contains("trabajo parcial"));
    (pc, _state, db, p, r, b)
}

#[test]
fn fresh_continuation_rechecks_reviewed_tree_and_consumes_one_predecessor_even_after_lost_reply() {
    let (pc, state, mut db, project, prior, bundle) = collected_suspension();
    let repo = Checkout::new(&SystemRunner, &pc.0);
    let before = git(&pc.0, &["rev-parse", "HEAD"]);
    assert_eq!(before, bundle.base);
    // This is an operator action in the fixture, not part of Compute: adopt
    // the reviewed bytes under a different commit id, with the exact parent.
    fs::write(pc.0.join("README.md"), "unfinished").unwrap();
    git(&pc.0, &["commit", "-qam", "reviewed locally"]);
    let local = git(&pc.0, &["rev-parse", "HEAD"]);
    assert_ne!(local, bundle.commit);
    let propose = |db: &mut Store, commit: &str| {
        let text = format!("continuar {} {commit} -- Complete the reviewed documentation", prior.id());
        continuity::command(db, &repo, &project, &text, ||10, &never, ||Ok(()))
    };
    assert!(propose(&mut db, &before).is_err());
    let preview = propose(&mut db, &local).unwrap();
    assert!(preview.contains(prior.id()) && preview.contains(&local));
    assert!(preview.contains("Complete the reviewed documentation"));
    assert!(!preview.contains("Document this change"));
    let confirmation = |view: &str| view.lines().find_map(|line|
        line.split_once("/llevar confirmar ").map(|(_, rest)| format!("confirmar {rest}"))).unwrap();
    let first = confirmation(&preview);
    // The duplicate-offer guard prevents drafts for the same destination and
    // commit. A second operator-reviewed commit of the identical tree is
    // still a distinct proposal, so the predecessor reservation must arbitrate.
    assert!(propose(&mut db, &local).is_err());
    let tree = git(&pc.0, &["rev-parse", "HEAD^{tree}"]);
    let alternative = git(&pc.0, &["commit-tree", &tree, "-p", &before, "-m", "independent reviewed commit"]);
    assert_ne!(alternative, local);
    let second = confirmation(&propose(&mut db, &alternative).unwrap());
    assert_ne!(first, second);
    let id = first.split_whitespace().nth(1).unwrap();
    let pack = db.dir.join("checkpoints").join(prior.id()).join("result.pack");
    let approved = fs::read(&pack).unwrap();
    fs::write(&pack, b"changed").unwrap();
    assert!(continuity::command(&mut db, &repo, &project, &first, ||11, &never, ||Ok(())).is_err());
    assert_eq!(db.lookup(&project, id).unwrap().phase, super::super::store::Phase::Proposed);
    fs::write(&pack, approved).unwrap();

    // Window B checks the immutable files, then A sends and reconciles its
    // request before B claims. Only the transactional reservation can stop B.
    let mut other = Store::open(&state.0).unwrap();
    let blocked = continuity::command(&mut other, &repo, &project, &second, ||15, &never, || {
        let calls = Cell::new(0);
        continuity::command(&mut db, &repo, &project, &first, ||12, &|_, _, q| {
            assert_eq!(q["op"], "agent_start");
            assert_eq!(q["run"], id);
            let wire = q["spec"].as_str().unwrap();
            assert!(wire.contains(&local) && wire.contains("Complete the reviewed documentation"));
            assert!(!wire.contains("Document this change"));
            calls.set(calls.get() + 1);
            Err("lost".into())
        }, ||Ok(())).unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(db.lookup(&project, id).unwrap().phase, super::super::store::Phase::Uncertain);
        assert!(continuity::command(&mut db, &repo, &project, &second, ||13, &never, ||Ok(())).is_err());
        continuity::command(&mut db, &repo, &project, &format!("actualizar {id}"), ||14, &|_, _, q| {
            assert_eq!(q["op"], "agent_status");
            Ok(json!({"rid":q["rid"],"ok":true,"result":{
                "run":q["run"],"attempt":1,"epoch":1,"spec_sha":q["spec_sha"],"state":"ended",
                "reason":"completed","exit_code":0,"quota_until_ms":null
            }}))
        }, ||Ok(())).unwrap();
        assert_eq!(db.lookup(&project, id).unwrap().phase, super::super::store::Phase::Ended);
        Ok(())
    }).unwrap_err();
    assert!(blocked.contains("ya tiene una continuación"), "{blocked}");
    assert!(propose(&mut db, &local).is_err());
    let original = db.lookup(&project, prior.id()).unwrap();
    assert_eq!(original.outcome, Some(Outcome::Incomplete));
    assert_eq!(original.revision, prior.revision);
    assert_eq!(git(&pc.0, &["rev-parse", "HEAD"]), local);
    let prior_view = continuity::command(&mut db, &repo, &project, &format!("ver {}",prior.id()), ||16,
        &never, ||panic!("read-only")).unwrap();
    assert!(prior_view.contains(&format!("/llevar ver {id}")));
}
