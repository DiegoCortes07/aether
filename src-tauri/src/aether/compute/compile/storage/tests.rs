use super::*;

#[test]
fn unknown_inventory_is_explicit_and_never_claims_verification_or_deletion_safety() {
    let result = json!({
        "machine":"lab", "disk_floor":"not_confirmed", "checkout":"unknown",
        "log_bytes":null, "release_files":{"state":"unknown"}
    });
    let text = render(&result).unwrap();
    assert!(text.contains("no confirmado"));
    assert!(text.contains("desconocido"));
    assert!(text.contains("no disponible") && text.contains("no verifica"));
    assert!(!text.contains("seguro borrar") && !text.contains("verificado"));
}

#[test]
fn fixed_release_inventory_renders_recorded_sizes_as_unverified() {
    let mut files = serde_json::Map::new();
    for name in transfers::FILES {
        files.insert(name.to_owned(), json!({
            "bytes":123,"digest_recorded":true,"copy":"retained_unverified"
        }));
    }
    let result = json!({
        "machine":"lab", "disk_floor":"met", "checkout":"present", "log_bytes":9,
        "release_files":{"state":"observed","files":files}
    });
    let text = render(&result).unwrap();
    assert!(text.contains("123 bytes; copia privada presente, no revalidada"));
    assert!(text.contains("aether-tui"));
    assert!(text.contains("40 GiB") && text.contains("lab"));
    assert!(!text.contains("sha256") && !text.contains("/"));
}

#[test]
fn only_sealed_attempts_authorize_metadata_and_a_matching_reply_is_required() {
    use crate::aether::compute::remote::{tests::fixture, Action};
    let (_temp, mut db, project) = fixture(machines::Role::Build);
    let proposal = node::propose(&mut db, &project, &"a".repeat(40), "release", "lab", 10).unwrap();
    let no_io = |_: &std::path::Path, _: &machines::Machine, _: &Value| -> Result<Value, String> { panic!("not authorized") };
    assert!(inspect(&db, &proposal, proposal.challenge(), 11, &no_io).is_err());
    let r = node::execute(&mut db, &proposal, Action::Start(proposal.challenge()), || 12,
        |_,_,body| Ok(json!({"rid":body["rid"], "ok":true, "result":{
            "state":"ended", "outcome":"ok", "exit_code":0, "run":proposal.id(),
            "attempt":1, "epoch":1, "spec_sha":body["spec_sha"]
        }}))).unwrap();
    assert!(inspect(&db, &r, "wrong", 13, &no_io).is_err());
    let card = super::super::cards::show(&db, &r, 13).unwrap();
    assert!(card.contains(&format!("/compilar espacio {} {} builder equipo", r.id(), r.challenge())));
    let mut files = serde_json::Map::new();
    for name in transfers::FILES {
        files.insert(name.to_owned(), json!({
            "bytes":transfers::MAX_FILE + 1,"digest_recorded":false,"copy":"not_retained"
        }));
    }
    let mut reply = json!({"rid":r.revision, "ok":true, "result":{
        "run":r.id(), "attempt":1, "epoch":1, "spec_sha":node::target(&r).unwrap().wire_sha,
        "machine":"lab", "recipe":"release", "disk_floor":"met", "checkout":"present",
        "log_bytes":0, "release_files":{"state":"observed", "files":files}
    }});
    let text = inspect(&db, &r, r.challenge(), 13, &|_,machine,body| {
        assert_eq!(machine.id, "lab");
        assert_eq!(body["op"], "storage");
        assert_eq!(body.as_object().unwrap().len(), 7);
        assert_eq!(body["spec_sha"], reply["result"]["spec_sha"]);
        Ok(reply.clone())
    }).unwrap();
    assert!(text.contains("128 MiB") && text.contains("solo en la copia de trabajo"));
    let original = reply.clone();
    reply["result"]["release_files"]["files"]["aether-tui"]["path"] = json!("/unexpected");
    assert!(inspect(&db, &r, r.challenge(), 13, &|_,_,_| Ok(reply.clone())).is_err());
    let mut malformed = original;
    let object = malformed["result"].as_object_mut().unwrap();
    object.remove("log_bytes");
    object.insert("extra".into(), Value::Null);
    assert!(inspect(&db, &r, r.challenge(), 13, &|_,_,_| Ok(malformed.clone())).is_err());
    assert_eq!(db.lookup(&project,r.id()).unwrap().revision, r.revision);
}
