use super::driver::Look;
use super::model::Errand;
use super::stopped::{closed, out_of_quota, signed_out, Left};

fn left(head: &str) -> Left { Left { base: "a".into(), head: head.into(), ..Left::default() } }

fn worked() -> Left { left("b") }

fn ready() -> Look { Look::Ready("b".into()) }

fn task(text: &str) -> Look { closed(&Errand::Task, &worked(), text, text.trim_end().ends_with('?')) }

fn missing(look: Look) -> String { match look { Look::Unfinished(what) => what, other => panic!("expected something missing, got {other:?}") } }

fn asked(look: Look) -> String { match look { Look::Asks { what, here: true } => what, other => panic!("expected a question, got {other:?}") } }

#[test]
fn a_branch_with_commits_and_nothing_loose_can_be_joined_however_it_is_said() {
    for text in [
        "Hecho.\nRAMA LISTA PARA INTEGRAR: sí", "Hecho.\n**RAMA LISTA PARA INTEGRAR: sí**", "Hecho.\n\n`RAMA LISTA PARA INTEGRAR: sí`.",
        "Hecho.\nRama lista para integrar: Si", "AETHER:TASK_DONE", "RAMA LISTA PARA INTEGRAR: sí, con tres commits",
        // It forgot the line, and what is in the folder says enough.
        "Agregué el filtro y sus pruebas.", "",
        // What is left is what comes after it.
        "RAMA LISTA PARA INTEGRAR: no — falta validación externa", "RAMA LISTA PARA INTEGRAR: no, remote validation pending",
        "RAMA LISTA PARA INTEGRAR: no — falta ejecutar cargo test", "RAMA LISTA PARA INTEGRAR: no: falta integrarla y compilar en la nube",
        "RAMA LISTA PARA INTEGRAR: no — 2 tests fallan y son preexistentes: a, b",
        // It offers something more.
        "Listo, quedó el filtro.\n\n¿Quieres que también actualice la documentación?", "Done. Would you like me to also update the docs?",
    ] { assert_eq!(task(text), ready(), "{text:?}"); }
}

#[test]
fn what_is_in_the_folder_counts_more_than_its_words() {
    let done = "RAMA LISTA PARA INTEGRAR: sí";
    let loose = Left { loose: vec!["a.rs".into(), "b.rs".into(), "c.rs".into(), "d.rs".into()], ..worked() };
    assert_eq!(missing(closed(&Errand::Task, &loose, done, false)), "quedó trabajo sin commit: a.rs, b.rs, c.rs y 1 más");
    let halfway = Left { halfway: true, ..worked() };
    assert!(missing(closed(&Errand::Task, &halfway, done, false)).contains("a medias"));
    assert!(missing(closed(&Errand::Task, &left("a"), done, false)).contains("ningún commit"));
    assert!(missing(closed(&Errand::Task, &left("a"), "Estuve mirando el código.", false)).contains("ningún commit"));
}

#[test]
fn what_it_says_is_missing_goes_back_to_it() {
    for (text, said) in [
        ("RAMA LISTA PARA INTEGRAR: no — falta implementar el filtro", "falta implementar el filtro"),
        ("RAMA LISTA PARA INTEGRAR: no, falla el test nuevo", "falla el test nuevo"),
        ("**RAMA LISTA PARA INTEGRAR: no** (no compila por un error en a.rs)", "no compila por un error en a.rs"),
        ("RAMA LISTA PARA INTEGRAR: no", "sin decir por qué"),
    ] {
        let what = missing(task(text));
        assert!(what.contains(said), "{text:?}: {what}");
    }
}

#[test]
fn nothing_to_change_is_a_result_when_it_says_why() {
    let same = left("a");
    let none = |errand: &Errand, text: &str| closed(errand, &same, text, false);
    assert_eq!(none(&Errand::Task, "SIN CAMBIOS — el filtro ya existía y pasa sus pruebas"), Look::Ready("a".into()));
    assert_eq!(none(&Errand::Task, "**SIN CAMBIOS**: ya estaba hecho."), Look::Ready("a".into()));
    assert!(missing(none(&Errand::Task, "SIN CAMBIOS")).contains("sin decir por qué"));
    assert!(missing(none(&Errand::Task, "SIN CAMBIOS: no pude leer el repositorio")).contains("no pude leer"));
    // Whoever was sent to repair something has to repair it.
    let fix = Errand::Fix { check: "tests".into(), output: String::new(), slow: false };
    assert!(missing(none(&fix, "SIN CAMBIOS — la prueba ya pasaba")).contains("ningún commit"));
}

#[test]
fn a_question_reaches_the_user_with_what_it_needs_to_be_understood() {
    let long = "x ".repeat(600);
    let text = format!("{long}\n\nHay dos tablas con ese nombre.\n\n¿Migro la antigua o la borro?");
    assert_eq!(asked(task(&text)), "Hay dos tablas con ese nombre.\n\n¿Migro la antigua o la borro?");
    // Of two things to do it has to say which, even when it did something already.
    assert!(asked(task("Listo.\n\n¿Quieres que migre la tabla o la borre?")).contains("borre?"));
    // An offer about work that is not in any commit is a question like any other.
    let loose = Left { loose: vec!["a.rs".into()], ..worked() };
    assert!(asked(closed(&Errand::Task, &loose, "¿Quieres que siga?", true)).contains("siga?"));
    // It closed as it was asked to, and what it lacks is the user.
    for text in ["¿Uso Postgres o SQLite?\nRAMA LISTA PARA INTEGRAR: no, falta tu decisión sobre la base de datos", "RAMA LISTA PARA INTEGRAR: no — sin acceso al repositorio privado"] {
        assert!(asked(task(text)).contains("RAMA LISTA"), "{text:?}");
    }
    let whole = "y".repeat(2_000) + "?";
    assert!(asked(task(&whole)).chars().count() <= 900);
}

#[test]
fn an_account_with_nothing_left_is_told_from_one_that_talks_about_it() {
    for text in ["You've hit your limit · resets 5pm (America/Santiago)", "Claude usage limit reached. Your limit will reset at 3pm.", "429 Too Many Requests: rate limit exceeded",
        "Se agotó la cuota de tu plan.", "RESOURCE_EXHAUSTED"] {
        assert!(out_of_quota(text), "{text:?}");
        assert!(matches!(task(text), Look::NoQuota(_)), "{text:?}");
    }
    let about = format!("Agregué el aviso de límite de uso.{}", " Con sus pruebas.".repeat(40));
    assert!(!out_of_quota(&about));
    assert_eq!(task(&about), ready());
    assert_eq!(task("Agregué el aviso de cuota.\nRAMA LISTA PARA INTEGRAR: sí"), ready(), "it closed its work");
    assert!(signed_out("Invalid API key · Please run /login"));
    assert!(!signed_out("Corregí la pantalla de inicio."));
}
