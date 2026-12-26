use super::*;
use serde_json::json;

fn build(kind: &str, mode: &str, n: u32) -> Result<Night, String> {
    let args = json!({"kind":kind, "mode":mode, "objective":"literal\ncon segunda línea",
        "plan":["mapa", "gráfica"],"count":n,
        "executors":[{"program":"codex"},{"program":"gentle-shell","profile":"revisor"}],
        "checks":[["cargo","test"]]});
    Night::new(
        &args,
        &"a".repeat(40),
        &super::super::Limits::default(),
        1000,
        false,
    )
}

#[test]
fn grant_refuses_direct_publication_integration_and_inline_shells() {
    for cmd in [
        json!(["git", "push", "origin", "main"]),
        json!(["git", "merge", "other"]),
        json!(["git", "-c", "alias.foo=push", "foo"]),
        json!(["cmd", "/c", "echo"]),
        json!(["node", "-e", "process.exit()"]),
        json!(["cargo", "publish"]),
    ] {
        for field in ["checks", "benchmark", "visual"] {
            let mut args = json!({"kind":"objetivo","objective":"mejorar notas","executors":[{"program":"codex"}],"checks":[["cargo","test"]]});
            args[field] = if field == "checks" {
                json!([cmd])
            } else {
                cmd.clone()
            };
            assert!(
                Night::new(&args, &"a".repeat(40), &Default::default(), 1000, false).is_err(),
                "{args}"
            );
        }
    }
}

#[test]
fn older_workbenches_roundtrip_without_an_implicit_grant() {
    use super::super::{Kind, Limits, Workbench};
    let w = Workbench::new(
        "w1",
        None,
        "C:/repo",
        "main",
        "texto",
        Kind::Goal,
        Limits::default(),
        &[],
        10,
    )
    .unwrap();
    let json = serde_json::to_value(&w).unwrap();
    assert!(json.get("night").is_none());
    assert_eq!(serde_json::from_value::<Workbench>(json).unwrap(), w);
}

#[test]
fn four_contracts_pin_prompt_and_topology() {
    let goal = build("objetivo", "encadenado", 1).unwrap();
    assert_eq!(goal.tracks.len(), 1);
    assert_eq!(goal.tracks[0].criteria, ["mapa", "gráfica"]);
    assert_eq!(goal.grant.original, "literal\ncon segunda línea");
    assert_eq!(goal.grant.deadline, 1000 + 36_000_000);
    let chain = build("mejora", "encadenado", 3).unwrap();
    assert_eq!(chain.tracks[0].budget, 3);
    let variants = build("mejora", "variantes", 3).unwrap();
    assert_eq!(variants.tracks.len(), 3);
    assert!(variants
        .tracks
        .iter()
        .all(|t| t.budget == 1 && t.last.is_none()));
    assert_eq!(
        build("pistas", "independiente", 2).unwrap().tracks[1].id,
        "F2"
    );
    assert!(build("descubrimiento", "independiente", 2)
        .unwrap()
        .tracks
        .is_empty());
    assert!(build("objetivo", "variantes", 3).is_err());
    assert!(build("mejora", "variantes", 6).is_err());
}

#[test]
fn morning_report_never_promotes_a_failed_candidate() {
    use super::super::{Kind, Limits, Workbench};
    let mut w = Workbench::new(
        "w1",
        None,
        "C:/repo",
        "main",
        "texto",
        Kind::Goal,
        Limits::default(),
        &[],
        10,
    )
    .unwrap();
    let mut n = build("pistas", "independiente", 2).unwrap();
    n.tracks[0].status = "no_gain".into();
    n.tracks[1].status = "blocked".into();
    n.base_moved = true;
    n.candidates.push(Candidate {
        id: "bad".into(),
        track: "F1".into(),
        sha: "c".repeat(40),
        stage: "no_gain".into(),
        before: json!(20),
        after: json!(22),
        ..Default::default()
    });
    w.night = Some(n);
    let report = super::super::render_report(&w, &[]);
    for text in [
        "F1",
        "F2",
        "Experimento sin mejora",
        "Bloqueado",
        "base_moved",
        "20",
        "22",
    ] {
        assert!(report.contains(text), "{text}: {report}");
    }
    assert!(!report.contains("/merge w1:F1"));
}

#[test]
fn grant_is_explicit_bounded_and_not_a_shell_escape() {
    let mut args = json!({"kind":"objetivo","objective":"hola","checks":[["cargo","test"]],"executors":[{"program":"claude"}]});
    let make = |v: &serde_json::Value, local_only| {
        Night::new(
            v,
            &"b".repeat(40),
            &super::super::Limits::default(),
            1000,
            local_only,
        )
    };
    assert!(make(&args, true).is_err());
    let night = make(&args, false).unwrap();
    let card = night.card();
    for key in [
        "cargo",
        "test",
        "claude",
        "hola",
        "bbbbbbbb",
        "UTC",
        "sin promoción",
    ] {
        assert!(card.contains(key), "{key}: {card}");
    }
    for (k, v) in [
        ("executors", json!([{"program":"bash"}])),
        ("checks", json!([])),
        ("attempt_timeout", json!(0)),
        ("max_fixes", json!(3)),
        ("cloud", json!("yes")),
    ] {
        let mut bad = args.clone();
        bad[k] = v;
        assert!(make(&bad, false).is_err(), "{k}");
    }
    let mut cloud = args.clone();
    cloud["cloud"] = json!(true);
    let grant = make(&cloud, false).unwrap().card();
    assert!(grant.contains("aether/night-") && grant.contains("aether-cloud/<batch>"));
    args["checks"] = json!([["cargo", "build"]]);
    assert_ne!(make(&args, false).unwrap().card(), card);
}

#[test]
fn explicit_benchmark_is_mandatory_even_without_discovery() {
    let n=super::Night::new(&serde_json::json!({"kind":"objetivo","objective":"bajar la latencia","checks":[["cargo","test"]],"benchmark":["node","bench.js"],"executors":[{"program":"codex"}]}),&"a".repeat(40),&Default::default(),1,false).unwrap();
    assert_eq!(n.tracks[0].category, "performance");
}
