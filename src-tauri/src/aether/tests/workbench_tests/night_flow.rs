//! End-to-end entry through the same tools as chat, never a user's provider account.
use super::*;

fn args(w: &World) -> serde_json::Value {
    let mut a = start_args(w, "toda la noche, 4 iteraciones");
    a["kind"] = json!("pistas");
    a["objective"] = json!("Una idea\nLiteral, con sus condiciones");
    a["executors"] = json!([{"program":"codex"},{"program":"claude","model":"sonnet"}]);
    a["checks"] = json!([["git", "status", "--porcelain"]]);
    a
}

fn begin_night(w: &World) -> String {
    asked(tool(w, "workbench_start", args(w)));
    let mut run = only(w);
    assert_eq!(run.status, WbStatus::PendingApproval);
    assert!(run.night.is_some());
    assert_eq!(spawns(w), 0);
    let confirmed = yes(w);
    run = load(w, &run.id);
    assert_eq!(run.status, WbStatus::Running, "{confirmed}");
    tick(w);
    assert_eq!(spawns(w), 0);
    assert!(w.prompts.lock().unwrap().is_empty());
    run.id
}

#[test]
fn one_written_grant_no_pty_and_no_second_coordinator() {
    let w = world();
    let id = begin_night(&w);
    let n = load(&w, &id).night.unwrap();
    assert_eq!(n.tracks.len(), 2);
    assert_eq!(n.grant.original, "Una idea\nLiteral, con sus condiciones");
    assert_eq!(n.grant.base_sha, git(&w.repo.repo, &["rev-parse", "HEAD"]));
    assert_eq!(confirms(&w).len(), 1);
    refused(tool(
        &w,
        "workbench_limits",
        json!({"id":id,"limits":"modo YOLO"}),
    ));
    result(tool(&w, "workbench_pause", json!({"id":id})));
    assert_eq!(load(&w, &id).status, WbStatus::Paused);
    result(tool(&w, "workbench_cancel", json!({"id":id})));
    assert_eq!(load(&w, &id).status, WbStatus::Cancelled);
}

#[test]
fn stop_all_after_identity_cancels_the_live_night_without_replay() {
    thread_local! { static CLIENT: std::cell::RefCell<Option<Arc<Aether>>> = const { std::cell::RefCell::new(None) }; }
    let w = world();
    let id = begin_night(&w);
    CLIENT.with(|c| c.replace(Some(w.r.aether.clone())));
    w.r.aether
        .night_run(
            &w.r.memory,
            load(&w, &id),
            |_, _, _, _, _, _, _, stop, identity| {
                identity("1.0", "reserved")?;
                CLIENT.with(|c| c.take().unwrap().stop_all());
                assert!(stop(), "owner ignored a durable stop request");
                Err("cancelled".into())
            },
        )
        .unwrap();
    let saved = load(&w, &id);
    assert_eq!(saved.status, WbStatus::Paused);
    let attempts = saved.night.unwrap().attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].state, "blocked");
    assert_eq!(attempts[0].session.as_deref(), Some("reserved"));
    wb::night::daemon::run_queue(&w.r.aether, &w.r.memory, synthetic_turn, |_| {
        panic!("replay")
    })
    .unwrap();
    assert_eq!(spawns(&w), 0);
}

#[test]
fn no_local_unattended_work_on_git_only_even_with_cloud_checks() {
    let w = world();
    w.r.memory.cloud_enable_for_test(&w.repo.repo);
    let mut a = args(&w);
    a["cloud"] = json!(true);
    assert!(refused(tool(&w, "workbench_start", a)).contains("git-only"));
    assert!(w.r.memory.workbenches_active().unwrap().is_empty());
    assert!(confirms(&w).is_empty());
}

#[test]
fn base_drift_invalidates_a_pending_card_without_launch() {
    let w = world();
    asked(tool(&w, "workbench_start", args(&w)));
    let id = only(&w).id;
    git(
        &w.repo.repo,
        &["commit", "--allow-empty", "-m", "changed base"],
    );
    yes(&w);
    assert_ne!(load(&w, &id).status, WbStatus::Running);
    assert_eq!(spawns(&w), 0);
}

#[test]
fn a_stalled_or_blocked_provider_does_not_launch_a_pty_or_poison_the_sibling() {
    let w = world();
    let id = begin_night(&w);
    let initial = git(&w.repo.repo, &["rev-parse", "main"]);
    w.r.aether
        .night_run(
            &w.r.memory,
            load(&w, &id),
            |_, _, _, _, _, ro, _, _, identity| {
                assert!(ro);
                identity("1.0", &uuid::Uuid::new_v4().to_string())?;
                Err("permission: ¿aceptas modificar permisos?".into())
            },
        )
        .unwrap();
    let after = load(&w, &id);
    let n = after.night.as_ref().unwrap();
    assert_eq!(after.status, WbStatus::Finished);
    assert_eq!(n.attempts.len(), 2);
    assert!(n
        .tracks
        .iter()
        .all(|t| t.status == "blocked" && t.last.is_none()));
    assert!(n
        .attempts
        .iter()
        .all(|a| a.state == "blocked" && a.detail.contains("permisos")));
    assert_ne!(n.attempts[0].path, n.attempts[1].path);
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);
    assert_eq!(confirms(&w).len(), 1);
    assert_eq!(spawns(&w), 0);
}

fn synthetic_turn(
    e: &wb::night::Executor,
    path: &std::path::Path,
    brief: &str,
    _resume: Option<&str>,
    _images: Option<&[String; 2]>,
    read_only: bool,
    _deadline: u64,
    stop: &dyn Fn() -> bool,
    identity: &mut dyn FnMut(&str, &str) -> Result<(), String>,
) -> Result<String, String> {
    assert!(!stop());
    identity("synthetic-1", &uuid::Uuid::new_v4().to_string())?;
    let first = brief.contains(" / F1 ");
    let track = if first {
        "medir el caché"
    } else {
        "optimizar la lectura"
    };
    assert!(brief.contains("Una idea\nLiteral, con sus condiciones"));
    let result = if brief.starts_with("Aether · specify") {
        assert!(read_only);
        json!({"architecture":"README","invariants":["mantener línea inicial"],"criteria":["Descripción concreta"],"citation":"README.md:1","demo":{"action":"git show HEAD:README.md","expected":"incluye la descripción solicitada"}})
    } else if brief.starts_with("Aether · implement") {
        assert!(!read_only);
        assert!(brief.contains("Descripción concreta"));
        assert_eq!(e.program, if first { "codex" } else { "claude" });
        std::fs::write(path.join("README.md"), format!("# proj\n{track}\n")).unwrap();
        git(path, &["commit", "-am", "local delivery"]);
        json!({"summary":"Descripción añadida","addressed":["C1"],"checks":["git diff"]})
    } else {
        assert!(read_only);
        assert_eq!(e.program, if first { "claude" } else { "codex" });
        assert!(brief.contains("Diff observado"));
        assert!(brief.contains(&format!("+{track}")));
        assert!(brief.starts_with("Aether · critic_tech"));
        json!({"proof":[{"criterion":"C1","citation":"README.md:2","evidence":"línea añadida","passed":true}],
            "fidelity":{"original":track,"verdict":"faithful","citation":"README.md:2","evidence":"texto comprobado"},"findings":[]})
    };
    Ok(result.to_string())
}

#[test]
fn two_tracks_go_through_real_git_checks_and_review_then_only_one_is_accepted() {
    let w = world();
    let id = begin_night(&w);
    let initial = git(&w.repo.repo, &["rev-parse", "main"]);
    w.r.aether
        .night_run(&w.r.memory, load(&w, &id), synthetic_turn)
        .unwrap();
    let after = load(&w, &id);
    let n = after.night.as_ref().unwrap();
    assert_eq!(after.status, WbStatus::Finished);
    assert!(n.tracks.iter().all(|t| t.status == "ready"), "{n:#?}");
    assert_eq!(n.candidates.len(), 2);
    assert_ne!(n.candidates[0].sha, n.candidates[1].sha);
    assert!(n
        .candidates
        .iter()
        .all(|c| c.stage == "reviewed" && !c.recipe_sha.is_empty()));
    assert_eq!(n.attempts.len(), 8);
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);
    assert_eq!(confirms(&w).len(), 1);
    assert_eq!(spawns(&w), 0);
    let before = std::fs::read_to_string(w.reports.join(format!("{id}.md"))).unwrap();
    assert!(before.contains(&n.candidates[0].sha));
    assert!(before.contains(&n.candidates[1].sha));
    let ask = |action: &str, which: &str| {
        w.r.aether
            .run_direct(&Call {
                tool: action.into(),
                args: json!({"mission":format!("{id}:{which}")}),
            })
            .unwrap()
    };
    assert!(matches!(
        ask("mission_status", "F1,F2"),
        crate::aether::direct::Direct::Refused(_)
    ));
    assert!(matches!(
        ask("discard_mission", "F2"),
        crate::aether::direct::Direct::Asked(_)
    ));
    w.r.aether.say(crate::aether::MAX_PHRASE).unwrap();
    assert_eq!(load(&w, &id).night.unwrap().tracks[1].status, "rejected");
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);
    assert!(matches!(
        ask("merge_mission", "F1"),
        crate::aether::direct::Direct::Asked(_)
    ));
    let answer = yes(&w);
    assert_eq!(
        load(&w, &id).night.unwrap().tracks[0].status,
        "accepted",
        "{answer}"
    );
    assert_eq!(
        git(&w.repo.repo, &["show", "main:README.md"]),
        "# proj\nmedir el caché"
    );
    for a in &n.attempts {
        assert!(!a.path.exists(), "no se limpió {}", a.path.display());
    }
    assert_eq!(git(&w.repo.repo, &["status", "--porcelain"]), "");
}

#[test]
fn interrupted_unpublished_acceptance_does_not_trap_a_sibling() {
    use crate::aether::direct::Direct;
    let w = world();
    let id = begin_night(&w);
    let m = &w.r.memory;
    w.r.aether
        .night_run(m, load(&w, &id), synthetic_turn)
        .unwrap();
    let mut saved = load(&w, &id);
    let n = saved.night.as_mut().unwrap();
    let a = n
        .attempts
        .iter()
        .find(|a| a.track == "F1" && a.role == "implement")
        .unwrap()
        .clone();
    n.integration = Some(json!({
        "branch":"main", "base":n.grant.base_sha,
        "commit":a.head, "selected":[{
            "track":"F1","attempt":a.id,"sha":a.head
        }]
    }));
    m.night_save(&mut saved, crate::collector::now_ms())
        .unwrap();
    git(&w.repo.repo, &["commit", "--allow-empty", "-m", "external"]);
    let moved = git(&w.repo.repo, &["rev-parse", "main"]);
    let ask = |tool: &str, track: &str| {
        w.r.aether
            .run_direct(&Call {
                tool: tool.into(),
                args: json!({"mission":format!("{id}:{track}")}),
            })
            .unwrap()
    };
    assert!(matches!(ask("discard_mission", "F2"), Direct::Asked(_)));
    assert_eq!(
        load(&w, &id),
        saved,
        "the request alone must not clear the intent"
    );
    w.r.aether.say(crate::aether::MAX_PHRASE).unwrap();
    let end = load(&w, &id).night.unwrap();
    assert_eq!(end.tracks[1].status, "rejected");
    assert_eq!(end.tracks[0].status, "ready");
    assert!(a.path.is_dir());
    assert!(end.integration.is_none() && end.base_moved);
    assert!(end.incidents.iter().any(|s| s.contains(&moved)));
    assert!(matches!(ask("merge_mission", "F1"), Direct::Refused(_)));
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), moved);
    assert_eq!(git(&w.repo.repo, &["status", "--porcelain"]), "");
}

#[test]
fn retry_after_published_joint_reconciles_without_a_second_merge() {
    retry_published(false);
}

#[test]
fn retry_after_published_joint_preserves_a_later_descendant() {
    retry_published(true);
}

fn retry_published(descendant: bool) {
    use crate::aether::direct::Direct;
    let w = world();
    let id = begin_night(&w);
    let m = &w.r.memory;
    w.r.aether
        .night_run(m, load(&w, &id), synthetic_turn)
        .unwrap();
    let mut saved = load(&w, &id);
    let n = saved.night.as_mut().unwrap();
    let base = n.grant.base_sha.clone();
    let a = n
        .attempts
        .iter()
        .find(|a| a.track == "F1" && a.role == "implement")
        .unwrap()
        .clone();
    let target = a.head.clone().unwrap();
    n.integration = Some(
        json!({"branch":"main","base":base,"commit":target,"selected":[{"track":"F1","attempt":a.id,"sha":target}]}),
    );
    let mut wrong = saved.clone();
    wrong.night.as_mut().unwrap().integration.as_mut().unwrap()["base"] = json!("b".repeat(40));
    assert!(m
        .night_save(&mut wrong, crate::collector::now_ms())
        .is_err());
    let mut stale = saved.clone();
    m.night_save(&mut saved, crate::collector::now_ms())
        .unwrap();
    wb::night::trees::publish(&w.repo.repo, "main", &base, &[a], &target).unwrap();
    let expected_tip = if descendant {
        git(
            &w.repo.repo,
            &["commit", "--allow-empty", "-m", "after joint"],
        );
        git(&w.repo.repo, &["rev-parse", "main"])
    } else {
        target.clone()
    };
    assert!(m
        .night_save(&mut stale, crate::collector::now_ms())
        .is_err());
    let ask = |tool: &str, tracks: &str| {
        w.r.aether
            .run_direct(&Call {
                tool: tool.into(),
                args: json!({"mission":format!("{id}:{tracks}")}),
            })
            .unwrap()
    };
    assert!(matches!(ask("merge_mission", "F2"), Direct::Refused(_)));
    assert!(matches!(ask("discard_mission", "F2"), Direct::Refused(_)));
    assert!(matches!(ask("merge_mission", "F1"), Direct::Asked(_)));
    let answer = yes(&w);
    assert_eq!(
        load(&w, &id).night.unwrap().tracks[0].status,
        "accepted",
        "{answer}"
    );
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), expected_tip);
    let Direct::Answer(raw) = ask("mission_status", "F1") else {
        panic!("missing integrated diff")
    };
    let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(data["rows"][0]["merged"], target);
    assert_eq!(data["rows"][0]["into"], "main");
}

#[test]
fn chat_source_overrides_a_narrower_model_summary_and_prevents_legacy_fallback() {
    let w = world();
    let literal = "Implementa el caché toda la noche\nsin eliminar la lectura sin conexión.";
    let _source = w.r.aether.workbenches.bind_original(literal);
    let plain = start_args(&w, "toda la noche");
    assert!(refused(tool(&w, "workbench_start", plain)).contains("ejecutores"));
    assert!(w.r.memory.workbenches_active().unwrap().is_empty());
    let mut input = args(&w);
    input["objective"] = json!("Añadir caché");
    let question = asked(tool(&w, "workbench_start", input));
    assert!(question.contains("autorizar el encargo autónomo"));
    let cards = confirms(&w);
    assert_eq!(cards.len(), 1);
    let card = &cards[0];
    assert!(card.contains("sin eliminar la lectura sin conexión"));
    assert_eq!(only(&w).night.unwrap().grant.original, literal);
    assert_eq!(spawns(&w), 0);
}

#[test]
fn discovery_falls_back_on_quota_and_a_real_benchmark_can_veto_the_delivery() {
    let w = world();
    let mut input = args(&w);
    input["kind"] = json!("descubrimiento");
    input["count"] = json!(1);
    std::fs::write(
        w.repo.repo.join("bench.cjs"),
        "console.log(JSON.stringify({value:100,metrics:{rss:9}}))",
    )
    .unwrap();
    git(&w.repo.repo, &["add", "bench.cjs"]);
    git(&w.repo.repo, &["commit", "-m", "benchmark fixture"]);
    input["benchmark"] = json!(["node", "bench.cjs"]);
    asked(tool(&w, "workbench_start", input));
    let id = only(&w).id;
    yes(&w);
    let original = git(&w.repo.repo, &["rev-parse", "main"]);
    w.r.aether.night_run(&w.r.memory,load(&w,&id),|e,path,brief,_,_,ro,_,_,identity|{
        identity("synthetic-1",&uuid::Uuid::new_v4().to_string())?;
        if e.program=="codex"{return Err("rate limit 429".into())}
        assert_eq!(e.program,"claude");
        if brief.starts_with("Aether · discover"){
            assert!(ro && brief.contains("README.md:1") && brief.contains("# proj"),"missing observed project context");
            return Ok(json!({"proposals":[{"category":"performance","title":"Lectura rápida","criteria":["baja la latencia"],"impact":"menos espera","measure":"benchmark local","citation":"README.md:1","quality":"useful"}]}).to_string())
        }
        if brief.starts_with("Aether · specify"){
            assert!(ro && brief.contains("README.md:1") && brief.contains("# proj"));
            return Ok(json!({"architecture":"lectura","invariants":["mismo texto"],"criteria":["baja la latencia"],"citation":"README.md:1","demo":{"action":"leer un fichero","expected":"tiempo menor"}}).to_string())
        }
        assert!(!ro && brief.starts_with("Aether · implement"),"{brief}");
        std::fs::write(path.join("README.md"),"# Más rápido\n").unwrap();
        git(path,&["commit","-am","experiment"]);
        Ok(json!({"summary":"optimización","addressed":["C1"],"checks":["git diff"]}).to_string())
    }).unwrap();
    let after = load(&w, &id);
    assert_eq!(after.status, WbStatus::Finished);
    let n = after.night.as_ref().unwrap();
    assert_eq!(n.unavailable, [0]);
    assert_eq!(n.tracks.len(), 1);
    assert_eq!(n.tracks[0].status, "no_gain", "{n:#?}");
    assert!(n.tracks[0].last.is_none());
    assert_eq!(n.candidates[0].before["value"], 100);
    assert_eq!(n.candidates[0].after["value"], 100);
    assert_eq!(n.candidates[0].stage, "no_gain");
    assert!(n.candidates[0].review.is_null());
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), original);
    assert_eq!(spawns(&w), 0);
    assert!(n.report(&after).contains("Experimento sin mejora"));
}

#[test]
fn real_visual_artifacts_block_a_clipped_candidate_and_chain_only_after_repair() {
    let w = world();
    std::fs::create_dir_all(&w.reports).unwrap();
    // A fixed-size renderer whose visible row distinguishes the original,
    // clipped, repaired and second-pass screens. Review reads the PNG bytes.
    for (name, cols) in [("base", 2), ("clipped", 1), ("fixed", 3), ("polished", 4)] {
        let file = std::fs::File::create(w.reports.join(name)).unwrap();
        let mut png = png::Encoder::new(file, cols, 1);
        png.set_color(png::ColorType::Grayscale);
        png.write_header()
            .unwrap()
            .write_image_data(&vec![127; cols as usize])
            .unwrap();
    }
    let mut input = args(&w);
    input["kind"] = json!("mejora");
    input["plan"] = json!(["mostrar la fila"]);
    input["objective"] = json!("Mejorar la fila");
    input["count"] = json!(2);
    let render = format!("const inputDir={};\n", json!(w.reports))
        + r#"const f=require('fs');const name=f.readFileSync('README.md','utf8').trim();f.copyFileSync(require('path').join(inputDir,['fixed','clipped','polished'].includes(name)?name:'base'),process.env.AETHER_VISUAL_OUTPUT)"#;
    std::fs::write(w.repo.repo.join("render.cjs"), render).unwrap();
    git(&w.repo.repo, &["add", "render.cjs"]);
    git(&w.repo.repo, &["commit", "-m", "visual fixture"]);
    input["visual"] = json!(["node", "render.cjs"]);
    asked(tool(&w, "workbench_start", input));
    let id = only(&w).id;
    yes(&w);
    let original = git(&w.repo.repo, &["rev-parse", "main"]);
    w.r.aether.night_run(&w.r.memory,load(&w,&id),|e,path,brief,resume,images,ro,_,_,identity|{
        const FIRST:&str="10000000-0000-4000-8000-000000000000";
        if brief.starts_with("Aether · fix"){
            assert_eq!(resume,Some(FIRST));
        } else {
            assert!(resume.is_none(),"unrelated pass reused a session");
        }
        if !ro && e.program=="codex" { identity("synthetic-visual",FIRST)?; }
        else { identity("synthetic-visual",&uuid::Uuid::new_v4().to_string())?; }
        if !ro {
            let prev=std::fs::read_to_string(path.join("README.md")).unwrap();
            let next=match prev.trim(){
                "clipped"=>{assert!(brief.starts_with("Aether · fix") && brief.contains("fila recortada"));"fixed"},
                "fixed"=>{assert_eq!(e.program,"claude");"polished"},
                _=>"clipped",
            };
            std::fs::write(path.join("README.md"),format!("{next}\n")).unwrap();
            git(path,&["commit","-am",next]);
            return Ok(json!({"summary":"ajuste de la fila","addressed":["C1"],"checks":["git diff"]}).to_string())
        }
        if brief.starts_with("Aether · supervise") {
            assert!(ro);
            return Ok(json!({
                "summary": "Ronda 1 revisada: V1 reparada y lista para segunda pasada",
                "track_verdicts": [{
                    "track": "V1",
                    "goal_state": "in_progress",
                    "verification_state": "verified",
                    "action": "continue",
                    "reason": "continuar segunda pasada visual",
                    "pending_items": [],
                    "pending_verifications": [],
                    "design_improvements": ["refinar segunda pasada visual"]
                }],
                "design_improvements": ["refinar segunda pasada visual"],
                "extra_proposals": []
            }).to_string());
        }
        assert!(brief.starts_with("Aether · critic_visual"));
        let [before,after]=images.unwrap();
        let width=|p:&str| {
            let file=std::io::BufReader::new(std::fs::File::open(p).unwrap());
            png::Decoder::new(file).read_info().unwrap().info().width
        };
        assert_eq!(width(before),2);
        let ok=width(after)>1;
        let findings=if ok {json!([])} else {json!([{"kind":"visual","criterion":"C1","severity":"blocker","citation":after,"evidence":"fila recortada","suggestion":"restaurar columnas"}])};
        Ok(json!({"proof":[{"criterion":"C1","citation":"README.md:1","evidence":"ancho de la fila","passed":ok}],"fidelity":{"original":"Mejorar la fila","verdict":"faithful","citation":"README.md:1","evidence":"pantalla observada"},"visual":{"before":before,"after":after,"scenario":"fila de prueba","contrast":true,"hierarchy":true,"unclipped":ok,"empty":true,"error":true,"scroll":true},"findings":findings}).to_string())
    }).unwrap();
    let after = load(&w, &id);
    let n = after.night.unwrap();
    assert_eq!(n.tracks[0].status, "ready", "{n:#?}");
    assert_eq!(n.tracks[0].passes, 2);
    assert_eq!(
        n.candidates
            .iter()
            .map(|c| c.stage.as_str())
            .collect::<Vec<_>>(),
        ["rejected", "reviewed", "reviewed"]
    );
    assert_eq!(n.findings[0].status, "fixed");
    assert_eq!(
        n.findings[0].resolved_by.as_ref(),
        Some(&n.candidates[1].id)
    );
    assert_eq!(n.tracks[0].last.as_ref(), Some(&n.candidates[2].id));
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), original);
    assert_eq!(spawns(&w), 0);
}

#[test]
fn restarting_a_two_project_queue_never_duplicates_an_uncertain_or_expired_turn() {
    restarting_queue(|| {});
}

fn restarting_queue(when_queued: impl FnOnce()) {
    let w = world();
    let other = temp_repo();
    let m = &w.r.memory;
    for (id, repo, at) in [("older", &w.repo.repo, 1), ("later", &other.repo, 2)] {
        let mut run = Workbench::new(
            id,
            None,
            &repo.to_string_lossy(),
            "main",
            "análisis",
            wb::Kind::Goal,
            WbLimits::default(),
            &[],
            at,
        )
        .unwrap();
        let mut input = args(&w);
        input["kind"] = json!("objetivo");
        input["repo"] = json!(repo);
        run.night = Some(
            wb::night::Night::new(
                &input,
                &git(repo, &["rev-parse", "HEAD"]),
                &run.limits,
                at,
                false,
            )
            .unwrap(),
        );
        m.workbench_create(&run, "queue", at).unwrap();
        run.approve(at).unwrap();
        m.night_save(&mut run, at).unwrap();
        if id == "older" {
            run.night
                .as_mut()
                .unwrap()
                .attempts
                .push(wb::night::Attempt {
                    id: "reserved".into(),
                    key: "reserved".into(),
                    track: "G1".into(),
                    role: "implement".into(),
                    state: "launching".into(),
                    ..Default::default()
                });
            m.night_save(&mut run, 3).unwrap();
        }
    }
    when_queued();
    let mut order = Vec::new();
    for _ in 0..2 {
        m.night_recover(crate::collector::now_ms()).unwrap();
        wb::night::daemon::run_queue(
            &w.r.aether,
            m,
            |_, _, _, _, _, _, _, _, _| panic!("unapproved replay"),
            |id| order.push(id.to_owned()),
        )
        .unwrap();
    }
    assert_eq!(order, ["older", "later"]);
    assert_eq!(load(&w, "older").status, WbStatus::Finished);
    let old = load(&w, "older").night.unwrap();
    assert_eq!(old.attempts.len(), 1);
    assert_eq!(old.attempts[0].state, "uncertain");
    let late = load(&w, "later");
    assert_eq!(late.status, WbStatus::Finished);
    assert!(late.night.unwrap().attempts.is_empty());
    assert_eq!(spawns(&w), 0);
    for id in ["older", "later"] {
        assert!(w.reports.join(format!("{id}.md")).is_file())
    }
}

// A short-lived client launches the same test executable in a detached session.
// Use a loopback barrier so the queue cannot drain until the client has exited.
// No provider, account, desktop observer or user database is involved.
#[test]
fn detached_queue_survives_client_exit() {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        process::{Command, Stdio},
        time::Duration,
    };
    const MODE: &str = "AETHER_TEST_NIGHT_BARRIER";
    let this = || {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "aether::tests::workbench_tests::night_flow::detached_queue_survives_client_exit",
            "--nocapture",
        ]);
        cmd
    };
    let duration = Duration::from_secs(40);
    if let Ok(mode) = std::env::var(MODE) {
        let (role, port) = mode.split_once(':').unwrap();
        let port: u16 = port.parse().unwrap();
        if role == "client" {
            let mut cmd = this();
            cmd.env(MODE, format!("owner:{port}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            wb::night::daemon::detach(&mut cmd);
            let _child = cmd.spawn().unwrap();
            std::io::stdin().read_exact(&mut [0; 1]).unwrap();
            return;
        }
        assert_eq!(role, "owner");
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(duration)).unwrap();
        let mut go = [0; 1];
        restarting_queue(|| {
            stream.write_all(b"Q").unwrap();
            stream.read_exact(&mut go).unwrap();
            assert_eq!(go, *b"G");
        });
        stream.write_all(b"D").unwrap();
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(listener.accept());
    });
    let mut client = this()
        .stdin(Stdio::piped())
        .env(MODE, format!("client:{port}"))
        .spawn()
        .unwrap();
    let (mut stream, _) = rx.recv_timeout(duration).unwrap().unwrap();
    stream.set_read_timeout(Some(duration)).unwrap();
    let mut ack = [0; 1];
    stream.read_exact(&mut ack).unwrap();
    assert_eq!(ack, *b"Q");
    client.stdin.take().unwrap().write_all(b"X").unwrap();
    assert!(client.wait().unwrap().success());
    stream.write_all(b"G").unwrap();
    stream.read_exact(&mut ack).unwrap();
    assert_eq!(ack, *b"D");
}

#[test]
fn until_return_absence_shows_allocation_and_closes_cleanly_on_workbench_return() {
    let w = world();
    let mut input = args(&w);
    input["limits"] = json!("hasta que yo vuelva, 4 iteraciones");
    input["horizon"] = json!("until_return");
    input["max_ideas"] = json!(2);
    asked(tool(&w, "workbench_start", input));
    let cards = confirms(&w);
    assert_eq!(cards.len(), 1);
    assert!(cards[0].contains("hasta que vuelvas"), "{}", cards[0]);
    assert!(cards[0].contains("Reparto de ideas entre agentes"), "{}", cards[0]);
    assert!(cards[0].contains("|F1|codex|claude (sonnet)|"), "{}", cards[0]);
    assert!(cards[0].contains("|F2|claude (sonnet)|codex|"), "{}", cards[0]);
    let id = only(&w).id;
    let initial = git(&w.repo.repo, &["rev-parse", "main"]);
    yes(&w);
    let stored = load(&w, &id);
    assert_eq!(stored.status, WbStatus::Running);
    let n = stored.night.as_ref().unwrap();
    assert_eq!(n.grant.horizon, wb::night::Horizon::UntilReturn);
    assert_eq!(n.grant.deadline, 0);
    assert!(n.grant.approval_sha.is_some());

    let out = result(tool(&w, "workbench_return", json!({ "id": id })));
    assert!(out.contains("Regreso registrado") || out.contains("cerrado"), "{out}");
    let after = load(&w, &id);
    assert_eq!(after.status, WbStatus::Finished);
    let n = after.night.as_ref().unwrap();
    assert!(n.return_requested_ms.is_some());
    assert!(n.tracks.iter().all(|t| t.status == "partial" && t.reason.contains("volvió")));
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);
    assert_eq!(spawns(&w), 0);
}

#[test]
fn incomplete_turn_pending_verification_and_supervisor_proactive_track_flow_end_to_end() {
    let w = world();
    let mut input = args(&w);
    input["limits"] = json!("hasta que yo vuelva, 6 iteraciones");
    input["horizon"] = json!("until_return");
    input["max_ideas"] = json!(3);
    asked(tool(&w, "workbench_start", input));
    let id = only(&w).id;
    yes(&w);

    let initial = git(&w.repo.repo, &["rev-parse", "main"]);
    w.r.aether
        .night_run(&w.r.memory, load(&w, &id), |e, path, brief, _, _, ro, _, _, identity| {
            identity("synthetic-2", &uuid::Uuid::new_v4().to_string())?;
            if brief.starts_with("Aether · specify") {
                assert!(ro);
                return Ok(json!({
                    "architecture": "README",
                    "invariants": ["mantener cabecera"],
                    "criteria": ["Implementar cambio"],
                    "citation": "README.md:1",
                    "demo": {"action": "git show HEAD:README.md", "expected": "cambio visible"}
                }).to_string());
            }
            if brief.starts_with("Aether · supervise") {
                assert!(ro);
                let already_x1 = brief.contains("\"X1\"");
                let extra = if already_x1 {
                    json!([])
                } else {
                    json!([{
                        "title": "Documentar uso básico",
                        "category": "feature",
                        "criteria": ["Agregar sección de uso"],
                        "citation": "README.md:1",
                        "impact": "Facilita revisar el proyecto",
                        "measure": "Verificar línea añadida en README",
                        "quality": "useful"
                    }])
                };
                return Ok(json!({
                    "summary": "Ronda revisada por el supervisor",
                    "track_verdicts": [{
                        "track": "F1",
                        "goal_state": "incomplete",
                        "verification_state": "unverified",
                        "action": "continue",
                        "reason": "completar trabajo pendiente en F1",
                        "pending_items": ["cerrar caso borde"],
                        "pending_verifications": [],
                        "design_improvements": ["clarificar formato"]
                    }],
                    "design_improvements": ["clarificar formato"],
                    "extra_proposals": extra
                }).to_string());
            }
            if brief.starts_with("Aether · implement") {
                assert!(!ro);
                if brief.contains(" / F1 ") {
                    let prev = std::fs::read_to_string(path.join("README.md")).unwrap_or_default();
                    if !prev.contains("F1 parcial") {
                        std::fs::write(path.join("README.md"), "# proj\nF1 parcial\n").unwrap();
                        git(path, &["commit", "-am", "F1 parcial"]);
                        return Ok(json!({
                            "summary": "Avance inicial de F1",
                            "addressed": [],
                            "checks": [],
                            "pending_work": ["cerrar caso borde"],
                            "goal_state": "incomplete"
                        }).to_string());
                    }
                    std::fs::write(path.join("README.md"), "# proj\nF1 completo\n").unwrap();
                    git(path, &["commit", "-am", "F1 completo"]);
                    return Ok(json!({
                        "summary": "F1 completada",
                        "addressed": ["C1"],
                        "checks": ["git status --porcelain"]
                    }).to_string());
                }
                if brief.contains(" / F2 ") {
                    std::fs::write(path.join("README.md"), "# proj\nF2 lista\n").unwrap();
                    git(path, &["commit", "-am", "F2 lista"]);
                    return Ok(json!({
                        "summary": "F2 implementada con verificación externa pendiente",
                        "addressed": ["C1"],
                        "checks": ["git status --porcelain"],
                        "pending_verifications": ["validar binario en máquina externa"],
                        "goal_state": "implemented_pending_verification"
                    }).to_string());
                }
                let _ = e;
                std::fs::write(path.join("README.md"), "# proj\nX1 extra\n").unwrap();
                git(path, &["commit", "-am", "X1 extra"]);
                return Ok(json!({
                    "summary": "Mejora adicional X1",
                    "addressed": ["C1"],
                    "checks": ["git status --porcelain"]
                }).to_string());
            }
            assert!(ro && brief.starts_with("Aether · critic_tech"), "{brief}");
            let title = if brief.contains(" / F1 ") {
                "medir el caché"
            } else if brief.contains(" / F2 ") {
                "optimizar la lectura"
            } else {
                "Documentar uso básico"
            };
            let pv = if brief.contains(" / F2 ") {
                json!(["validar binario en máquina externa"])
            } else {
                json!([])
            };
            Ok(json!({
                "proof": [{"criterion": "C1", "citation": "README.md:2", "evidence": "cambio en README", "passed": true}],
                "fidelity": {"original": title, "verdict": "faithful", "citation": "README.md:2", "evidence": "cambio verificado"},
                "findings": [],
                "pending_verifications": pv,
                "design_improvements": ["mantener formato consistente"]
            }).to_string())
        })
        .unwrap();

    let after = load(&w, &id);
    assert_eq!(after.status, WbStatus::Finished);
    let n = after.night.as_ref().unwrap();
    assert_eq!(n.tracks.len(), 3, "proactive X1 added within max_ideas=3: {n:#?}");
    assert_eq!(n.tracks[2].id, "X1");
    assert_eq!(n.tracks[2].origin, "supervisor_proposed");
    assert_eq!(n.tracks[0].status, "ready");
    assert_eq!(n.tracks[1].goal_state, wb::night::GoalState::ImplementedPendingVerification);
    assert_eq!(n.tracks[1].verification_state, wb::night::VerificationState::Partial);
    assert!(n.tracks[1].pending_verifications.iter().any(|s| s.contains("máquina externa")));
    assert!(!n.round_reviews.is_empty());
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);

    let report = std::fs::read_to_string(w.reports.join(format!("{id}.md"))).unwrap();
    assert!(report.contains("Revisiones de ronda"), "{report}");
    assert!(report.contains("validar binario en máquina externa"), "{report}");
    assert!(report.contains("X1"), "{report}");

    // Multi-track /discard routes through night_decision cleanly.
    let discard = w
        .r
        .aether
        .run_direct(&Call {
            tool: "discard_mission".into(),
            args: json!({"mission": format!("{id}:F1,X1")}),
        })
        .unwrap();
    assert!(matches!(discard, crate::aether::direct::Direct::Asked(_)));
}

#[test]
fn concurrent_repeated_workbench_return_during_launching_attempt_closes_cleanly() {
    thread_local! {
        static CLIENT: std::cell::RefCell<Option<Arc<Aether>>> = const { std::cell::RefCell::new(None) };
        static ID: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    let w = world();
    let mut input = args(&w);
    input["limits"] = json!("hasta que yo vuelva, 4 iteraciones");
    input["horizon"] = json!("until_return");
    input["max_ideas"] = json!(2);
    asked(tool(&w, "workbench_start", input));
    let id = only(&w).id;
    yes(&w);
    let initial = git(&w.repo.repo, &["rev-parse", "main"]);
    CLIENT.with(|c| c.replace(Some(w.r.aether.clone())));
    ID.with(|s| s.replace(id.clone()));

    w.r.aether
        .night_run(
            &w.r.memory,
            load(&w, &id),
            |_, _, brief, _, _, ro, _, _, identity| {
                if let Some(client) = CLIENT.with(|c| c.take()) {
                    let target = ID.with(|s| s.borrow().clone());
                    for idx in 0..2 {
                        let out = result(client.run_tool(
                            &Call {
                                tool: "workbench_return".into(),
                                args: json!({ "id": target }),
                            },
                            12_000,
                        ));
                        assert!(
                            !out.starts_with("refused: ") && out.contains("Regreso registrado"),
                            "workbench_return #{idx} failed: {out}"
                        );
                    }
                }
                identity("1.0", &uuid::Uuid::new_v4().to_string())?;
                assert!(ro && brief.starts_with("Aether · specify"), "{brief}");
                Ok(json!({
                    "architecture": "README",
                    "invariants": ["mantener línea inicial"],
                    "criteria": ["Descripción concreta"],
                    "citation": "README.md:1",
                    "demo": {"action": "git show HEAD:README.md", "expected": "incluye la descripción"}
                })
                .to_string())
            },
        )
        .unwrap();

    let after = load(&w, &id);
    assert_eq!(
        after.status,
        WbStatus::Finished,
        "pause_reason={:?}, summary={:?}",
        after.pause_reason,
        after.summary
    );
    let n = after.night.as_ref().unwrap();
    assert!(n.return_requested_ms.is_some());
    assert_eq!(n.attempts.len(), 1);
    assert_eq!(n.attempts[0].state, "ok");
    assert!(n
        .attempts
        .iter()
        .all(|a| a.failure_class != Some(wb::night::FailureClass::CodeOrCheckFailure)));
    assert!(n
        .tracks
        .iter()
        .all(|t| t.status == "partial" && t.reason.contains("volvió")));
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), initial);
    assert_eq!(spawns(&w), 0);
}

#[test]
fn workbench_return_refuses_paused_encargo_with_unreconciled_attempt() {
    let w = world();
    let mut input = args(&w);
    input["limits"] = json!("hasta que yo vuelva, 4 iteraciones");
    input["horizon"] = json!("until_return");
    asked(tool(&w, "workbench_start", input));
    let id = only(&w).id;
    yes(&w);
    let mut saved = load(&w, &id);
    saved
        .night
        .as_mut()
        .unwrap()
        .attempts
        .push(wb::night::Attempt {
            id: "pending-1".into(),
            key: "pending-1".into(),
            track: "F1".into(),
            role: "specify".into(),
            state: "launching".into(),
            ..Default::default()
        });
    w.r.memory
        .night_save(&mut saved, crate::collector::now_ms())
        .unwrap();
    saved.pause("pausa de prueba").unwrap();
    w.r.memory
        .night_save(&mut saved, crate::collector::now_ms())
        .unwrap();

    let msg = refused(tool(&w, "workbench_return", json!({ "id": id })));
    assert!(
        msg.contains("en pausa con un intento sin reconciliar"),
        "{msg}"
    );
    let after = load(&w, &id);
    assert_eq!(after.status, WbStatus::Paused);
    assert!(after.night.unwrap().return_requested_ms.is_none());
}
