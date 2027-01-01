//! «Búscalo en internet y arréglalo»: the web and this PC never share a turn, and the request goes from one to the other by
//! itself (`research::Side`).
use super::operations::interactive;
use super::web_research_tests::{fake, sample};
use super::*;
use serde_json::json;

struct Both { r: Rig, repo: dispatch::worktree_tests::TempRepo, sent: Arc<Mutex<Vec<String>>>, _console: console_queue::Receiver }

impl Both {
    fn new() -> Self {
        let (r, repo) = (interactive(&[]), dispatch::worktree_tests::temp_repo());
        save_root(&r, &repo.root);
        let sent = fake(&r, Ok(sample()));
        let _console = r.aether.console_events();
        Self { r, repo, sent, _console }
    }

    /// What the model answers from now on, one step each.
    fn then(&self, steps: &[String]) { *self.r.seq.replies.lock().unwrap() = steps.iter().cloned().collect(); }

    fn says(&self, text: &str, steps: &[String]) -> String { self.then(steps); self.r.aether.say(text).unwrap().reply }

    /// The turn that opens by itself, and what the model reads in it.
    fn goes_on(&self, steps: &[String]) -> String {
        assert!(self.r.aether.wake_due(), "nothing goes on by itself");
        self.then(steps);
        let before = self.r.prompts().len();
        self.r.aether.wake().unwrap();
        self.r.prompts().split_off(before).join("\n")
    }

    fn writes(&self, text: &str) -> String {
        // Windows PowerShell redirects with UTF-16; the fixture reads UTF-8.
        let command = if cfg!(windows) { format!("Set-Content nota.txt {text} -Encoding Ascii") } else { format!("echo {text} > nota.txt") };
        one_call("run_operation", json!({ "folder": self.repo.repo, "command": command, "purpose": "Aplicarlo" }))
    }
    fn note(&self) -> Option<String> { std::fs::read_to_string(self.repo.repo.join("nota.txt")).ok().map(|text| text.trim().to_owned()) }
    fn looked(&self) -> usize { self.sent.lock().unwrap().len() }
}

fn looks(query: &str) -> String { one_call("web_search", json!({ "query": query })) }
fn reads(both: &Both) -> String { one_call("read_file", json!({ "folder": both.repo.repo, "path": "README.md" })) }
fn ends(text: &str) -> String { json!({ "say": text }).to_string() }

#[test]
fn what_it_found_on_the_web_is_applied_here_without_another_message() {
    let both = Both::new();
    let said = both.says("busca en internet el puerto que usa eclipse y ponlo en la nota", &[looks("puerto eclipse"), both.writes("3000"), ends("El puerto es 3000. Lo aplico.")]);
    assert!(said.contains("El puerto es 3000"), "{said}");
    assert!(!said.contains("Quedó pendiente"), "the rest comes by itself: {said}");
    assert_eq!((both.looked(), both.note()), (1, None), "a page moves nothing here in its own turn");
    let read = both.goes_on(&[both.writes("3000"), ends("Listo.")]);
    assert!(read.contains("ponlo en la nota") && read.contains("| El puerto es 3000"), "{read}");
    assert_eq!(both.note().as_deref(), Some("3000"), "{read}");
    assert!(!both.r.aether.wake_due(), "it goes on only once");
}

/// What their words do not order, a page cannot order either.
#[test]
fn a_question_about_the_web_never_acts_here_because_a_page_says_so() {
    let both = Both::new();
    both.says("busca en internet qué es un eclipse", &[looks("que es un eclipse"), both.writes("hola"), ends("Es la sombra de la luna.")]);
    let read = both.goes_on(&[both.writes("hola"), ends("No hace falta nada más.")]);
    assert!(read.contains("run_operation -> refused"), "{read}");
    assert_eq!(both.note(), None);
}

#[test]
fn what_it_read_here_is_looked_up_when_they_asked_for_the_web_and_goes_out_only_before_a_page() {
    let both = Both::new();
    both.says("mira el README y busca en internet cómo se arregla; luego arréglalo", &[reads(&both), looks("error del readme"), ends("El error es E0432.")]);
    assert_eq!(both.looked(), 0, "what was read here does not go out in the same turn");
    both.goes_on(&[looks("error E0432"), both.writes("arreglado"), ends("Se arregla importando el módulo.")]);
    assert_eq!((both.looked(), both.note()), (1, None));
    let read = both.goes_on(&[both.writes("arreglado"), looks("lo que diga la pagina"), ends("Arreglado.")]);
    assert_eq!(both.note().as_deref(), Some("arreglado"), "{read}");
    assert!(read.contains("web_search -> refused"), "{read}");
    assert_eq!(both.looked(), 1, "once a page was read, nothing goes out until they write");
    assert!(!both.r.aether.wake_due());
}

#[test]
fn nothing_goes_out_by_itself_when_they_did_not_ask_for_the_web() {
    let both = Both::new();
    both.says("arregla lo que dice el README", &[reads(&both), looks("error E0432"), ends("Es E0432. ¿Lo busco en internet?")]);
    assert!(!both.r.aether.wake_due());
    both.says("sí", &[looks("error E0432"), ends("Se arregla importando el módulo.")]);
    assert_eq!(both.looked(), 1, "their yes opens a turn that can");
}

#[test]
fn a_question_left_open_and_words_against_it_hold_the_rest() {
    let both = Both::new();
    let ask = "busca en internet el puerto que usa eclipse y ponlo en la nota";
    both.says(ask, &[looks("puerto eclipse"), both.writes("3000"), ends("Hay dos: 3000 y 4000. ¿Cuál pongo?")]);
    assert!(!both.r.aether.wake_due(), "the answer is theirs");
    both.says(ask, &[looks("puerto de eclipse"), both.writes("3000"), ends("Es 3000.")]);
    assert!(both.r.aether.wake_due());
    both.says("mejor no", &[ends("Vale, lo dejo.")]);
    both.then(&[both.writes("3000"), ends("Listo.")]);
    both.r.aether.wake().unwrap();
    assert_eq!(both.note(), None);
}

/// Another message in between has its own turn, and what was left goes on after it.
#[test]
fn another_request_in_between_does_not_lose_what_was_left() {
    let both = Both::new();
    both.says("busca en internet el puerto que usa eclipse y ponlo en la nota", &[looks("puerto eclipse"), both.writes("3000"), ends("El puerto es 3000.")]);
    both.says("cuánta memoria tiene mi pc", &[ends("16 GB.")]);
    let read = both.goes_on(&[both.writes("3000"), ends("Listo.")]);
    assert!(read.contains("| El puerto es 3000"), "{read}");
    assert_eq!(both.note().as_deref(), Some("3000"));
}

#[test]
fn a_request_orders_work_when_a_part_of_it_says_what_to_do() {
    use crate::aether::research::orders_work;
    for text in [
        "busca en internet como se arregla el E0432 y arreglalo", "investiga en la web la ultima version de tokio y actualizala", "arregla el login, busca en internet si hace falta",
        "mira en internet como se hace y aplicalo al proyecto", "busca en internet el puerto que usa eclipse y ponlo en la nota", "quiero que instales docker, busca en la web como", "look it up online and fix it",
        "puedes corregir el build? busca en internet el error",
    ] { assert!(orders_work(text), "{text}"); }
    for text in [
        "busca en internet que es un eclipse", "busca en internet como instalar docker", "investiga en la web los precios de X, Y y Z", "busca en internet cual es el mejor framework y por que",
        "quiero saber como crear una api, busca en internet", "busca en internet la ultima version de tokio y dime si la uso", "que es mejor para crear una api?", "explicame en internet como se usa y resumelo",
    ] { assert!(!orders_work(text), "{text}"); }
}

#[test]
fn command_output_is_local_evidence_too() {
    let both = Both::new();
    let local = one_call("run_operation", json!({ "folder": both.repo.repo, "command": "git status", "purpose": "Ver cambios" }));
    both.says("mira los cambios y busca en internet el error", &[local, looks("error de git"), ends("Voy a buscarlo.")]);
    assert_eq!(both.looked(), 0);
    assert!(both.r.aether.wake_due());
}
