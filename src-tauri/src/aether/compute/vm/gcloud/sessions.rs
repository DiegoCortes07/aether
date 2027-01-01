//! The conversations that agents left in a VM of the person, read over the SSH of gcloud.
//!
//! What runs there is always `sessions.sh`, which only reads. Its arguments are the values of `Ask` and the accounts that
//! Aether registered, each checked here: nothing that a model or a person wrote ever gets into a command.
use super::{brief_err, gcloud_ssh_args, inventory::Rented, GceVm, GcloudRunner};
use crate::aether::compute::machines::b64_encode;
use serde_json::Value;
use std::{net::IpAddr, time::Duration};

const SCRIPT: &str = include_str!("sessions.sh");
/// Windows refuses a longer line, and gcloud adds its own paths to this one.
const MAX_COMMAND: usize = 7_000;
/// Each account has 12 s there.
const TIMEOUT: Duration = Duration::from_secs(75);
/// Accounts of Aether that are looked at, besides the one of the person.
pub(in crate::aether::compute) const ACCOUNTS: usize = 4;
/// Conversations of each account that are described.
const LISTED: u64 = 60;
/// Most entries of one conversation in one answer.
pub(in crate::aether::compute) const ENTRIES: u64 = 400;

/// The programs whose conversations are files that can be read there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::aether::compute) enum Program { Any, Claude, Codex, Pi, Agy }

impl Program {
    fn key(self) -> &'static str {
        match self { Self::Any => "any", Self::Claude => "claude", Self::Codex => "codex", Self::Pi => "pi", Self::Agy => "agy" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::aether::compute) enum Ask<'a> {
    List(Program),
    /// From an entry on, or the last ones.
    Read { program: Program, id: &'a str, from: Option<u64>, count: u64 },
}

pub(in crate::aether::compute) fn id_ok(id: &str) -> bool {
    (4..=100).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn account_ok(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn command(ask: Ask<'_>, accounts: &[&str]) -> Result<String, String> {
    let (op, program, id, from, count) = match ask {
        Ask::List(program) => ("list", program, "-", 0, LISTED),
        Ask::Read { program, id, from, count } => ("read", program, id, from.unwrap_or(0), count.clamp(1, ENTRIES)),
    };
    if id != "-" && !id_ok(id) { return Err("ese identificador de sesión no es válido".into()); }
    if !accounts.iter().all(|name| account_ok(name)) { return Err("una cuenta registrada de esa máquina no es válida".into()); }
    let script: String = SCRIPT.lines().map(str::trim).filter(|line| !(line.is_empty() || line.starts_with('#') || line.starts_with("//")))
        .flat_map(|line| [line, "\n"]).collect();
    let mut text = format!("echo {}|base64 -d|bash -s -- {op} {} {id} {from} {count}", b64_encode(script.as_bytes()), program.key());
    for name in accounts.iter().take(ACCOUNTS) { text.push_str(&format!(" {name}")); }
    if text.len() > MAX_COMMAND { return Err("la consulta no cabe en una orden".into()); }
    Ok(text)
}

/// One answer for each account, by its place: 1 is the one of the person and the rest are `accounts`, in their order.
pub(in crate::aether::compute) fn ask(runner: &dyn GcloudRunner, vm: &Rented, accounts: &[&str], ask: Ask<'_>) -> Result<Vec<Value>, String> {
    let vm = GceVm {
        project: vm.project.clone(), zone: vm.zone.clone(), name: vm.name.clone(), status: vm.status.clone(),
        nat_ip: vm.ip.clone(), machine_type: vm.machine_type.clone(), last_start_ts: None,
    };
    let args = gcloud_ssh_args(&vm, &command(ask, accounts)?)?;
    let (code, out, err) = runner.run(&args, None, TIMEOUT).map_err(|why| quiet(&why))?;
    let said: Vec<Value> = out.lines().filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok()).filter(|v| v["aether"] == 1).collect();
    if said.iter().any(|v| v["node"] == 0) { return Err("en la máquina no está Node, que hace falta para leer sus sesiones; «prepara la VM» lo instala".into()); }
    if said.is_empty() { return Err(if code == 0 { "la máquina no respondió a la consulta".into() } else { quiet(&brief_err(&err, "")) }); }
    Ok(said)
}

/// What gcloud said, without accounts or addresses.
fn quiet(why: &str) -> String {
    let private = |word: &&str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        word.contains('@') || word.parse::<IpAddr>().is_ok()
    };
    why.split_whitespace().filter(|word| !private(word)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::compute::vm::gcloud::inventory::tests::Google;
    use serde_json::json;

    fn lab() -> Rented { Rented { project: "my-project".into(), zone: "us-central1-f".into(), name: "lab".into(), status: "RUNNING".into(), ..Rented::default() } }

    #[test]
    fn the_command_is_the_script_of_the_source_and_checked_values() {
        let id = "11111111-1111-4111-8111-111111111111";
        let text = command(Ask::Read { program: Program::Claude, id, from: Some(7), count: 40 }, &["aether-agent", "aether-build"]).unwrap();
        assert!(text.starts_with("echo ") && text.ends_with(&format!("|base64 -d|bash -s -- read claude {id} 7 40 aether-agent aether-build")), "{text}");
        assert!(text.len() < MAX_COMMAND, "{}", text.len());
        // Windows runs gcloud through a batch file: nothing in it may mean something there.
        assert!(!text.contains(['"', '%', '\'', '!', '^', '&', '\n']), "{text}");
        for bad in ["a b c", "$(id)", "x;rm", "../../etc", "-rf-", "abc", "sesión", ""] {
            assert!(command(Ask::Read { program: Program::Any, id: bad, from: None, count: 1 }, &[]).is_err(), "{bad}");
        }
        for bad in ["root;id", "-u", "", "a b", "1x"] { assert!(command(Ask::List(Program::Any), &[bad]).is_err(), "{bad}"); }
        let many = command(Ask::Read { program: Program::Pi, id, from: None, count: u64::MAX }, &["a1"; 9]).unwrap();
        assert!(many.ends_with(" pi 11111111-1111-4111-8111-111111111111 0 400 a1 a1 a1 a1"), "bounded whatever is asked: {many}");
    }

    #[test]
    fn the_script_reads_and_nothing_else() {
        for word in ["writeFile", "appendFile", "unlink", "rmSync", "mkdir", "child_process", "fetch(", "http", "curl", "wget", " > ", ">>", "rm ", "chmod", "sudo bash", "sudo sh"] {
            assert!(!SCRIPT.contains(word), "{word}");
        }
        assert_eq!(SCRIPT.matches("sudo").count(), 1);
        assert!(SCRIPT.contains(r#"as=(sudo -n -H -u "$u")"#), "as that account, never as the administrator");
    }

    #[test]
    fn what_the_machine_prints_around_the_answer_is_left_out_and_a_failure_says_no_address() {
        let said = |answer: (i32, &str, &str)| {
            let google = Google::new(vec![("compute ssh --quiet --zone=us-central1-f --project=my-project lab --command=echo ", Ok((answer.0, answer.1.into(), answer.2.into())))]);
            ask(&google, &lab(), &["aether-agent"], Ask::List(Program::Any))
        };
        let good = said((0, "Bienvenido\n{\"aether\":1,\"who\":1,\"rows\":[]}\r\n{\"otro\":1}\n", "")).unwrap();
        assert_eq!(good, [json!({"aether":1, "who":1, "rows":[]})]);
        assert!(said((0, "{\"aether\":1,\"node\":0}\n", "")).unwrap_err().contains("Node"));
        assert!(said((0, "hola\n", "")).unwrap_err().contains("no respondió"));
        let why = said((255, "", "ssh: connect to host 35.1.2.3: timed out for person@example.com")).unwrap_err();
        assert!(why.contains("timed out") && !why.contains("35.1.2.3") && !why.contains('@'), "{why}");
    }
}
