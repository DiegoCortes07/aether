use super::*;
use super::super::{tests::{git, lab, Cloud}, Work};
use crate::aether::{compute::machines::Role, workspace::SystemRunner};
use crate::{model::{Agent, AgentEvent, Kind}, store::EventStore};
use std::fs;

const AGENT: &[(&str, &str, Role, &[(&str, &str)])] = &[("nube", "nube.invalid", Role::Agent, &[("claude", "opus")])];
const BUILD: &[(&str, &str, Role, &[(&str, &str)])] = &[("nube-compila", "nube.invalid", Role::Build, &[])];

fn finish(cloud: &Cloud, db: &mut Store, work: &Work, state: &'static str) -> Record {
    cloud.then(5, state);
    cloud.run(db, work)
}

fn tell(cloud: &Cloud, db: &Store, r: &Record, lost: bool) -> Report {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| report(db, &repo, r, Some("main"), lost, io)).unwrap()
}

#[test]
fn the_work_of_an_agent_arrives_in_a_branch_and_the_folder_of_the_person_stays_as_it_was() {
    let (cloud, mut db) = lab(AGENT);
    let base = cloud.commit("src/parser.rs", "fn parse() {}\n", "Parser");
    fs::write(cloud.pc.join("README.md"), "sin guardar\n").unwrap();
    cloud.leaves(&[("src/parser.rs", "fn parse() { fixed() }\n"), ("notes/plan.md", "hecho\n")]);
    *cloud.answer.borrow_mut() = "Arreglé el \"parser\".\nFalta probarlo.";
    // Somebody already used the name that this branch would take.
    fs::create_dir_all(cloud.pc.with_file_name("app-worktrees").join("nube-arregla-el-parser")).unwrap();
    let r = finish(&cloud, &mut db, &Work::agent(None, "Arregla el parser").unwrap(), "completed");
    assert!(!settled(&db, &r));

    let report = tell(&cloud, &db, &r, false);
    let landed = report.landed.unwrap();
    assert!(report.ok);
    assert_eq!(report.output.as_deref(), Some("Arreglé el 'parser'.\nFalta probarlo."));
    for text in ["Claude", "Cambió 2 archivos", &landed.plan.branch, "Dice, sin comprobar: «Arreglé el 'parser'. Falta probarlo.»",
        &format!("/merge {}", landed.plan.slug)] {
        assert!(report.text.contains(text), "{text}: {}", report.text);
    }
    assert_eq!((landed.plan.slug.as_str(), landed.profile), (format!("nube-{}-arregla-el-parser", &r.id()[..6]).as_str(), "claude"));
    assert_eq!((landed.plan.source_branch.as_deref(), landed.plan.commit_base.as_str()), (Some("main"), base.as_str()));
    // One commit over the approved one, with the exact bytes even if the folder writes other line endings.
    let show = |file: &str| git(&cloud.pc, &["show", &format!("{}:{file}", landed.plan.branch)]);
    assert_eq!((show("src/parser.rs").as_str(), show("notes/plan.md").as_str()), ("fn parse() { fixed() }", "hecho"));
    assert_eq!(git(&cloud.pc, &["rev-parse", &format!("{}^", landed.plan.branch)]), base);
    let log = git(&cloud.pc, &["log", "-1", "--format=%an%n%B", &landed.plan.branch]);
    assert!(log.starts_with("AETHER\nArregla el parser\n") && log.contains(&format!("Aether-Run: {}", r.id())), "{log}");
    assert!(landed.plan.path.join("notes/plan.md").is_file());
    assert_eq!(git(&landed.plan.path, &["-c", "core.autocrlf=true", "status", "--porcelain"]), "");
    // Nothing of this touched where the person works.
    assert_eq!(git(&cloud.pc, &["rev-parse", "HEAD"]), base);
    assert_eq!(fs::read_to_string(cloud.pc.join("README.md")).unwrap(), "sin guardar\n");
    assert!(!cloud.pc.join("notes").exists());

    // Asking again only reminds of it.
    assert!(settled(&db, &r));
    let branches = git(&cloud.pc, &["branch", "--list"]);
    let again = tell(&cloud, &db, &r, false);
    assert!(again.ok && again.text.contains(&format!("ya estaba en la rama {}", landed.plan.branch)), "{}", again.text);
    assert_eq!(git(&cloud.pc, &["branch", "--list"]), branches);
    // Aether may have been closed since, and /merge needs to know it again.
    let known = again.landed.unwrap();
    assert_eq!((known.plan, known.task), (landed.plan.clone(), landed.task));
    // Use the same normalization as the clean-status check above. The test
    // helper otherwise overrides the repository's core.autocrlf=true.
    git(&cloud.pc, &["-c", "core.autocrlf=true", "worktree", "remove", landed.plan.path.to_str().unwrap()]);
    assert!(tell(&cloud, &db, &r, false).landed.is_none());
    git(&cloud.pc, &["branch", "-D", &landed.plan.branch]);
    let gone = tell(&cloud, &db, &r, false).text;
    assert!(gone.contains("ya no existe") && gone.contains("changes.patch"), "{gone}");
}

fn revisit(cloud: &Cloud, db: &Store, r: &Record, generation: u64, revert: bool) -> Report {
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    cloud.with(|io| {
        let wrapped = Io {
            events: None, say: io.say, now: io.now, wait: io.wait,
            request: &|dir, machine, body| {
                assert_eq!(dir, db.dir);
                assert_eq!(body["visit"], generation);
                let mut reply = (io.request)(dir, machine, body)?;
                if revert {
                    assert_eq!(body["op"], "agent_result");
                    let offer = &mut reply["result"];
                    offer["commit"] = offer["base"].clone();
                    offer["files"] = json!(0);
                    offer["bytes"] = json!(0);
                    offer["sha256"] = json!(aether_run::sha256(&[]));
                }
                Ok(reply)
            },
        };
        visit(db, &repo, r, Some("main"), generation, &wrapped).unwrap()
    })
}

#[test]
fn visits_are_cumulative_idempotent_and_can_undo_the_entire_result() {
    let (cloud, mut db) = lab(AGENT);
    cloud.leaves(&[("README.md", "dos\n")]);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Cambia").unwrap(), "completed");
    let plan = tell(&cloud, &db, &r, false).landed.unwrap().plan;
    let head = || git(&plan.path, &["rev-parse", "HEAD"]);
    let first = head();
    assert_eq!(visited(&db, &r), 0);
    assert_eq!(revisit(&cloud, &db, &r, 1, false).landed.unwrap().plan, plan);
    assert_eq!(head(), first);
    assert_eq!(revisit(&cloud, &db, &r, 2, true).landed.unwrap().plan, plan);
    assert_eq!(git(&plan.path, &["rev-parse", "HEAD^"]), first);
    assert_eq!(git(&plan.path, &["show", "HEAD:README.md"]), "uno");
    let restored = head();
    assert_eq!(revisit(&cloud, &db, &r, 3, false).landed.unwrap().plan, plan);
    assert_eq!(git(&plan.path, &["rev-parse", "HEAD^"]), restored);
    assert_eq!(git(&plan.path, &["show", "HEAD:README.md"]), "dos");
    let tip = head();
    let requests = cloud.seen.borrow().len();
    for n in [3, 1] { assert!(revisit(&cloud, &db, &r, n, false).ok); }
    assert_eq!(cloud.seen.borrow().len(), requests);
    assert_eq!(visited(&db, &r), 3);
    assert_eq!(head(), tip);
    assert_eq!(git(&cloud.pc, &["rev-parse", "HEAD"]), plan.commit_base);
}

#[test]
fn an_empty_first_visit_needs_no_branch_and_a_failed_transfer_cannot_settle_the_next_one() {
    let (cloud, mut db) = lab(AGENT);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "completed");
    let branches = git(&cloud.pc, &["branch", "--list"]);
    assert!(revisit(&cloud, &db, &r, 1, false).landed.is_none());
    cloud.leaves(&[("README.md", "nuevo\n")]);
    cloud.silent.borrow_mut().push("agent_recv");
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    assert!(cloud.with(|io| visit(&db, &repo, &r, Some("main"), 2, io)).is_err());
    assert_eq!(visited(&db, &r), 1);
    assert_eq!(git(&cloud.pc, &["branch", "--list"]), branches);
    cloud.silent.take();
    let plan = revisit(&cloud, &db, &r, 2, false).landed.unwrap().plan;
    assert_eq!(git(&plan.path, &["rev-parse", "HEAD^"]), plan.commit_base);
    assert_eq!(git(&plan.path, &["show", "HEAD:README.md"]), "nuevo");
    assert_eq!(tell(&cloud, &db, &r, false).landed.unwrap().plan, plan);
}

#[test]
fn visits_never_move_a_dirty_or_advanced_branch_even_on_full_reversion() {
    for dirty in [true, false] {
        let (cloud, mut db) = lab(AGENT);
        cloud.leaves(&[("README.md", "dos\n")]);
        let r = finish(&cloud, &mut db, &Work::agent(None, "Cambia").unwrap(), "completed");
        let old = tell(&cloud, &db, &r, false).landed.unwrap().plan;
        fs::write(old.path.join("personal"), "mío").unwrap();
        if !dirty {
            git(&old.path, &["add", "personal"]);
            git(&old.path, &["commit", "-m", "personal"]);
        }
        let tip = git(&old.path, &["rev-parse", "HEAD"]);
        let new = revisit(&cloud, &db, &r, 2, true).landed.unwrap().plan;
        assert_ne!(new.branch, old.branch);
        assert_eq!(git(&new.path, &["rev-parse", "HEAD"]), old.commit_base);
        assert_eq!(git(&old.path, &["rev-parse", "HEAD"]), tip);
        assert_eq!(fs::read_to_string(old.path.join("personal")).unwrap(), "mío");
        assert_eq!(branch(&db, &r), Some(new.branch));
    }
}

#[test]
fn the_name_of_the_person_signs_the_commit_when_git_knows_it() {
    let (cloud, mut db) = lab(AGENT);
    for (key, value) in [("user.name", "Ana"), ("user.email", "ana@invalid")] { git(&cloud.pc, &["config", key, value]); }
    cloud.leaves(&[("README.md", "dos\n")]);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Cambia el texto").unwrap(), "completed");
    let landed = tell(&cloud, &db, &r, false).landed.unwrap();
    assert_eq!(landed.plan.slug, "nube-cambia-el-texto");
    assert_eq!(git(&cloud.pc, &["log", "-1", "--format=%an", &landed.plan.branch]), "Ana");
}

#[test]
fn an_agent_that_ran_out_of_quota_brings_what_it_had() {
    let (cloud, mut db) = lab(AGENT);
    cloud.leaves(&[("README.md", "a medias\n")]);
    *cloud.answer.borrow_mut() = "";
    let r = finish(&cloud, &mut db, &Work::agent(None, "Escribe la guía").unwrap(), "quota");
    assert_eq!(r.outcome, Some(Outcome::Incomplete));
    assert!(!settled(&db, &r));
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("agotó su cuota") && report.text.contains("a medias"), "{}", report.text);
    assert!(!report.text.contains("Dice"));
    assert_eq!(git(&cloud.pc, &["show", &format!("{}:README.md", report.landed.unwrap().plan.branch)]), "a medias");
    assert!(settled(&db, &r));
}

#[test]
fn an_agent_without_changes_or_without_success_leaves_no_branch() {
    let (cloud, mut db) = lab(AGENT);
    let branches = git(&cloud.pc, &["branch", "--list"]);
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "completed");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.landed.is_none() && report.text.contains("no cambió ningún archivo"), "{}", report.text);
    assert!(settled(&db, &r));

    *cloud.states.borrow_mut() = vec![(0, "running")];
    *cloud.answer.borrow_mut() = concat!("API Error: 500 · clave sk-proj-", "abcdefghijklmnop", "qrstuvwxyz");
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira otra vez").unwrap(), "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok && report.text.contains("falló tras") && report.text.contains("Error que dio: «API Error: 500"), "{}", report.text);
    assert!(!report.text.contains("sk-proj-abc") && !report.text.contains("No pude leer el motivo"), "{}", report.text);
    let output = report.output.unwrap();
    assert!(output.starts_with("API Error: 500 · clave ") && !output.contains("sk-proj-abc"), "{output}");
    assert_eq!(git(&cloud.pc, &["branch", "--list"]), branches);
}

#[test]
fn an_observed_signal_and_the_provider_message_reach_chat_and_continuation_together() {
    let (cloud, mut db) = lab(super::super::tests::VM);
    *cloud.answer.borrow_mut() = "Aether: el proceso terminó por SIGXFSZ (señal de límite de tamaño por archivo). El proveedor se desconectó.";
    let r = finish(&cloud, &mut db, &Work::agent(Some("codex"), "Revisa").unwrap(), "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok && report.landed.is_none());
    for text in [report.text.as_str(), report.output.as_deref().unwrap()] {
        assert!(text.contains("SIGXFSZ") && text.contains("El proveedor se desconectó"), "{text}");
        assert!(!text.contains("Código de salida: 153"), "{text}");
    }
}

#[test]
fn exit_153_reaches_chat_and_continuation_without_turning_a_clue_into_a_diagnosis() {
    let (cloud, mut db) = lab(super::super::tests::VM);
    *cloud.answer.borrow_mut() = "Voy a revisar el recorrido de la respuesta.";
    let r = finish(&cloud, &mut db, &Work::agent(Some("codex"), "Revisa").unwrap(), "failed_153");
    for error in [false, true] {
        if error {
            cloud.then(0, "failed");
            *cloud.answer.borrow_mut() = "El proveedor se desconectó.";
        }
        let report = tell(&cloud, &db, &r, false);
        assert!(!report.ok && report.landed.is_none());
        for text in [report.text.as_str(), report.output.as_deref().unwrap()] {
            assert!(text.contains(*cloud.answer.borrow()), "{text}");
            assert!(text.contains("Código de salida: 153") && text.contains("SIGXFSZ"), "{text}");
            assert!(text.contains("no confirma la causa") && !text.contains("64 MiB"), "{text}");
        }
    }
    assert!(!tell(&cloud, &db, &r, true).text.contains("SIGXFSZ"));
}

/// A model that is not told promises to bring the reason later, and it never comes.
#[test]
fn a_reason_that_cannot_be_read_is_said_to_be_missing() {
    let (cloud, mut db) = lab(AGENT);
    let mut r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "failed");
    cloud.silent.borrow_mut().push("agent_answer");
    cloud.seen.take();
    let report = tell(&cloud, &db, &r, false);
    assert!(report.text.contains("\nNo pude leer el motivo: la máquina no entregó su último mensaje; cuando responda, pide el resultado otra vez. Código de salida: 1."), "{}", report.text);
    assert!(report.text.contains(&format!("Identificador del trabajo: {:.12}.", r.id())), "{}", report.text);
    assert_eq!(report.output.as_deref(), Some(""));
    assert_eq!(cloud.seen.borrow().len(), 3, "a connection that was cut is tried again");

    cloud.silent.take();
    *cloud.answer.borrow_mut() = "";
    let text = tell(&cloud, &db, &r, false).text;
    assert!(text.contains("\nNo pude leer el motivo: el agente no dejó ningún mensaje de error. Código de salida: 1."), "{text}");
    assert!(text.contains(&format!("Identificador del trabajo: {:.12}.", r.id())), "{text}");
    // Its last words may say nothing of the failure, and a signal leaves no code.
    *cloud.answer.borrow_mut() = "Voy a mirar el parser.";
    cloud.then(0, "completed");
    r.receipt.as_mut().unwrap()["exit_code"] = json!(null);
    let text = tell(&cloud, &db, &r, false).text;
    assert!(text.contains("\nDice, sin comprobar: «Voy a mirar el parser.»\nNo pude leer el motivo: ") && text.contains(". No hay código de salida: "), "{text}");
    assert!(text.contains(&format!("Identificador del trabajo: {:.12}.", r.id())), "{text}");

    let (cloud, mut db) = lab(BUILD);
    cloud.commit("scripts/verify.mjs", "// verify\n", "Verificación");
    let r = finish(&cloud, &mut db, &Work::Build { level: "full" }, "failed");
    let text = tell(&cloud, &db, &r, false).text;
    assert!(text.contains("\nNo pude leer el motivo: su registro está vacío. Código de salida: 1."), "{text}");
    cloud.silent.borrow_mut().push("log");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.text.contains("\nNo pude leer el motivo: la máquina no entregó su registro; cuando responda, pide el resultado otra vez. Código de salida: 1."), "{}", report.text);
    assert_eq!(report.output.as_deref(), Some(""));
}

#[test]
fn an_explicit_remote_auth_failure_is_actionable_and_does_not_continue() {
    let (cloud, mut db) = lab(AGENT);
    *cloud.answer.borrow_mut() = "authentication failed or timed out";
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "failed");

    let report = tell(&cloud, &db, &r, false);
    assert!(report.text.contains(&r.id()[..12]), "job id: {}", report.text);
    assert!(report.text.contains("authentication failed or timed out"), "evidence: {}", report.text);
    assert!(report.text.contains("Comprueba la sesión") && report.text.contains("agotó el tiempo"), "{}", report.text);
    assert!(report.text.contains("Código de salida: 1"), "exit evidence: {}", report.text);
    assert!(report.text.contains("auth_login") && report.text.contains("agent=\"claude\""), "guided login hint: {}", report.text);
    assert_eq!(report.output, None, "authentication failures must not trigger an automatic follow-up");

    // A non-auth server error keeps the normal continuation path.
    *cloud.answer.borrow_mut() = "API Error: 500 internal server error";
    let report = tell(&cloud, &db, &r, false);
    assert_ne!(report.output, None, "non-auth failures keep the normal continuation path");
    assert!(!report.text.contains("No lo reintentaré automáticamente"), "{}", report.text);
}

#[test]
fn remote_auth_failures_cover_all_five_providers_and_surface_multiline_redacted_stderr() {
    let (cloud, mut db) = lab(super::super::tests::VM);
    let cases = [
        ("codex", "Not logged in. Please run `codex login`.", None, None),
        ("claude", "API Error: 401 Unauthorized", None, None),
        (
            "agy",
            "authentication failed or timed out",
            Some("\u{1b}[31mError: org.freedesktop.secrets failed to unlock keyring\u{1b}[0m\ntoken ya29.a0AfH6SMC_1234567890abcdef123456\nplease re-authenticate with agy login"),
            Some("auth"),
        ),
        ("gentle-shell", "OAuth error: invalid_grant (token has expired)", None, None),
        ("opencode", "provider.auth: missing credentials", None, Some("auth")),
    ];

    for (profile, primary, stderr, kind) in cases {
        *cloud.states.borrow_mut() = vec![(0, "running")];
        *cloud.answer.borrow_mut() = primary;
        *cloud.answer_stderr.borrow_mut() = stderr;
        *cloud.answer_error_kind.borrow_mut() = kind;
        *cloud.answer_signal.borrow_mut() = None;
        let r = finish(&cloud, &mut db, &Work::agent(Some(profile), "Comprueba").unwrap(), "failed");
        let report = tell(&cloud, &db, &r, false);
        assert!(!report.ok, "{profile}");
        assert_eq!(report.output, None, "{profile} auth failure must halt auto-retry: {}", report.text);
        assert!(
            report.text.contains(&format!("agent=\"{profile}\"")) && report.text.contains("machine=\"nube\""),
            "{profile}: {}",
            report.text
        );
        if stderr.is_some() {
            assert!(report.text.contains("Salida de error (stderr):\n"), "multiline stderr header: {}", report.text);
            assert!(
                report.text.contains("  Error: org.freedesktop.secrets failed to unlock keyring\n  token "),
                "stderr must stay multiline with ANSI stripped: {}",
                report.text
            );
            assert!(
                !report.text.contains("ya29.a0AfH6SMC") && !report.text.contains('\u{1b}'),
                "stderr must redact secrets and strip ANSI: {}",
                report.text
            );
        }
    }

    // Structured signal on a non-auth failure surfaces without losing continuation.
    *cloud.states.borrow_mut() = vec![(0, "running")];
    *cloud.answer.borrow_mut() = "El proveedor cerró la conexión.";
    *cloud.answer_stderr.borrow_mut() = Some("write error: file too large");
    *cloud.answer_error_kind.borrow_mut() = None;
    *cloud.answer_signal.borrow_mut() = Some("SIGXFSZ");
    let r = finish(&cloud, &mut db, &Work::agent(Some("agy"), "Prueba").unwrap(), "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.text.contains("Señal observada: SIGXFSZ."), "{}", report.text);
    assert!(report.text.contains("write error: file too large"), "{}", report.text);
    let output = report.output.unwrap();
    assert!(output.contains("SIGXFSZ") && output.contains("write error: file too large"), "{output}");
}

#[test]
fn what_an_agent_did_before_it_failed_is_for_the_model_and_not_for_the_chat() {
    let (cloud, mut db) = lab(AGENT);
    *cloud.answer.borrow_mut() = "API Error: 500 internal server error";
    let r = finish(&cloud, &mut db, &Work::agent(None, "Mira").unwrap(), "failed");
    let events = EventStore::new(8);
    for (run, text) in [(r.id(), "Leo el parser"), ("otro", "De otro encargo")] {
        let mut said = AgentEvent::new(Agent::Claude, format!("cloud-{run}"), 1, Kind::Message);
        said.text = Some(text.into());
        events.push(said);
    }
    let mut ran = AgentEvent::new(Agent::Claude, format!("cloud-{}", r.id()), 2, Kind::ToolStart);
    ran.detail = Some("cargo check".into());
    events.push(ran);
    let repo = Checkout::new(&SystemRunner, &cloud.pc);
    let told = cloud.with(|io| {
        let live = Io { events: Some(&events), say: io.say, now: io.now, wait: io.wait, request: io.request };
        report(&db, &repo, &r, Some("main"), false, &live)
    }).unwrap();
    assert_eq!(told.output.as_deref(), Some("Leo el parser\ncargo check\nAPI Error: 500 internal server error"));
    assert!(!told.text.contains("Leo el parser") && !told.text.contains("cargo check"), "{}", told.text);
}

#[test]
fn the_model_reads_the_end_of_an_output_without_its_colours_or_its_secrets() {
    let log: String = (1..=60).map(|n| format!("línea {n}\n\n")).collect();
    // A secret with a colour inside looks like one only once the colour is gone.
    let shown = last_lines(&format!("{log}clave \u{1b}[1msk-proj-{}\u{1b}[0m{}\r\n", "abcdefghijklmnop", "qrstuvwxyz"));
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!((lines.len(), lines[0]), (OUTPUT_LINES, "línea 22"));
    assert!(lines[OUTPUT_LINES - 1].starts_with("clave ") && !shown.contains("sk-proj-abc") && !shown.contains("qrstuvwxyz"), "{shown}");
    assert_eq!(last_lines(" \n\n"), "");
}

#[test]
fn a_release_brings_its_five_programs_and_continues_the_ones_that_were_missing() {
    let (cloud, mut db) = lab(BUILD);
    cloud.commit("scripts/verify.mjs", "// verify\n", "Verificación");
    let r = finish(&cloud, &mut db, &Work::Build { level: "release" }, "completed");
    cloud.silent.borrow_mut().push("recv");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok && report.text.contains("traje 0 de 5 programas"), "{}", report.text);
    assert!(!settled(&db, &r));
    cloud.silent.take();
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("Los 5 programas están en") && report.text.contains("para Linux"), "{}", report.text);
    assert!(settled(&db, &r));
    let folder = transfers::directory(&db, &r).unwrap();
    for file in transfers::FILES { assert_eq!(fs::read(folder.join(file)).unwrap(), format!("bytes of {file}").into_bytes()); }
}

#[test]
fn a_failed_check_says_which_step_failed_and_why() {
    let (cloud, mut db) = lab(BUILD);
    cloud.commit("scripts/verify.mjs", "// verify\n", "Verificación");
    *cloud.log.borrow_mut() = "== pruebas\ntest a::b ... ok\ntest a::c ... FAILED\nthread 'a::c' panicked at src/a.rs:3:5:\n\
        error: test failed, to rerun pass `--lib`\nVerificación full:\nok        formato\nFALLÓ     pruebas\nno ejecutado  paquetes\nTests fallidos: a::c\n".into();
    let r = finish(&cloud, &mut db, &Work::Build { level: "full" }, "failed");
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok);
    for text in ["falló tras", "test a::c ... FAILED", "panicked at src/a.rs:3:5", "FALLÓ pruebas", "Tests fallidos: a::c"] {
        assert!(report.text.contains(text), "{text}: {}", report.text);
    }
    assert!(!report.text.contains("ok formato") && settled(&db, &r));
    // The model reads the end of the log whole, with what the line of the chat leaves out.
    let output = report.output.unwrap();
    assert!(output.starts_with("== pruebas\ntest a::b ... ok\n")
        && output.ends_with("\nok formato\nFALLÓ pruebas\nno ejecutado paquetes\nTests fallidos: a::c"), "{output}");

    *cloud.states.borrow_mut() = vec![(0, "running")];
    let r = finish(&cloud, &mut db, &Work::Build { level: "full" }, "completed");
    let report = tell(&cloud, &db, &r, false);
    assert!(report.ok && report.text.contains("con pruebas") && settled(&db, &r), "{}", report.text);
}

#[test]
fn a_log_without_known_errors_is_told_by_its_end() {
    assert_eq!(wrong(""), "");
    let text = wrong(&(1..=20).map(|n| format!("línea {n}\n")).collect::<String>());
    assert!(text.contains("línea 13") && text.contains("línea 20") && !text.contains("línea 12"), "{text}");
}

#[test]
fn a_job_the_machine_lost_is_told_apart_from_a_cancelled_one() {
    let (cloud, mut db) = lab(AGENT);
    // Only an unacknowledged start can be fenced as missing. A later
    // contradiction of an acknowledged start stays uncertain instead.
    cloud.silent.borrow_mut().push("agent_start");
    cloud.then(0, "lost");
    let r = cloud.run(&mut db, &Work::agent(None, "Mira").unwrap());
    assert_eq!(r.outcome, Some(Outcome::Cancelled));
    let (lost, stopped) = (tell(&cloud, &db, &r, true), tell(&cloud, &db, &r, false));
    assert!(lost.text.contains("la máquina se reinició o lo perdió") && stopped.text.contains("se canceló"));
    assert!(lost.output.is_some() && stopped.output.is_none(), "the model goes on from the first one only");
    for text in [&lost.text, &stopped.text] { assert!(!text.contains("No pude leer el motivo"), "{text}"); }
    assert!(settled(&db, &r));
}

#[test]
fn agent_permit_elapsed_reports_4h_limit_without_auth_or_missing_reason_warning() {
    let (cloud, mut db) = lab(AGENT);
    cloud.then(0, "permit_elapsed");
    let r = cloud.run(&mut db, &Work::agent(None, "Mira").unwrap());
    assert_eq!(r.outcome, Some(Outcome::Failed));
    let report = tell(&cloud, &db, &r, false);
    assert!(!report.ok);
    assert!(report.text.contains("límite de 4 h") && report.text.contains("VM sigue activa"), "{}", report.text);
    assert!(!report.text.contains("dejó de responder"), "{}", report.text);
    assert!(!report.text.contains("No pude leer el motivo"), "{}", report.text);
    assert!(!report.text.contains("autenticación"), "{}", report.text);
}
