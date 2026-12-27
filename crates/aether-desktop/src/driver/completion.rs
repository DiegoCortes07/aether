//! A completion is a claim about the current goal, not another successful input event.
//! The driver can check the inputs and the shape of the report. Reading the result still takes the vision model.
use super::End;
use crate::grammar::plain;
use crate::{Act, Key, Spot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need { Read, Window, Work, Write, Command }

/// Only clear sequences of orders make a checklist. Never split application names, dictated strings or
/// the contents of a command on a bare “and”. This is a completion hint, never authority to take an action.
fn outcomes(goal: &str) -> Vec<Need> {
    let mut text = String::new();
    let mut quote = None;
    for ch in plain(goal).chars() {
        if let Some(end) = quote {
            if ch == end { quote = None; }
        } else {
            match ch {
                '"' | '«' | '“' | '\u{60}' | '\'' => {
                    quote = Some(match ch { '«' => '»', '“' => '”', _ => ch });
                    text.push(' ');
                }
                ',' | ';' | '\n' | '\r' => text.push_str(" ; "),
                _ => text.push(ch),
            }
        }
    }
    let words = || text.split_whitespace().map(|s| s.trim_matches(['¿', '¡', '!', '?', '.', ':']));
    let shell = words().any(|word| matches!(word, "terminal" | "consola" | "cmd" | "powershell" | "pwsh" | "console"))
        || text.contains("simbolo del sistema") || text.contains("command prompt");
    let mut needs = Vec::new();
    let mut boundary = true;
    let mut tokens = words().peekable();
    while let Some(word) = tokens.next() {
        if matches!(word, ";" | "y" | "e" | "luego" | "despues" | "para" | "tambien" | "and" | "then" | "to" | "also") {
            boundary = true;
            continue;
        }
        if !boundary && !needs.is_empty() { continue; }
        let need = match word {
            "abre" | "abreme" | "abras" | "abrir" | "inicia" | "lanza" | "open" | "launch" | "focus" => Need::Window,
            "escribe" | "escribas" | "escribir" | "teclea" | "pega" | "pegar" | "type" | "write" | "paste" => Need::Write,
            "usa" | "utiliza" | "use" if shell => Need::Window,
            "ejecuta" | "run" if matches!(tokens.peek().copied(), Some("powershell" | "pwsh" | "cmd")) => Need::Window,
            "ejecuta" | "ejecutar" | "corre" | "correr" | "run" if shell => Need::Command,
            "dime" | "lee" | "leer" | "muestra" | "verifica" | "comprueba" | "confirma" | "tell" | "read" | "check" | "verify" => Need::Read,
            "haz" | "guarda" | "guardar" | "envia" | "enviar" | "manda" | "mandale" | "pon" | "poner" | "reproduce" | "busca" | "buscar" |
            "cambia" | "selecciona" | "copia" | "cierra" | "crea" | "suma" | "calcula" | "pulsa" | "presiona" | "ejecuta" | "corre" |
            "click" | "save" | "send" | "play" | "search" | "change" | "select" | "copy" | "close" | "create" | "add" | "calculate" | "press" | "run" => Need::Work,
            _ => { boundary = false; continue; }
        };
        needs.push(need);
        boundary = false;
    }
    needs
}

/// Only outcomes of acts actually sent by the hands count. No input, titles or pixels are stored here.
#[derive(Clone, Copy, Default)]
pub(super) struct Evidence {
    acted: bool,
    changed: bool,
    operated: bool,
    wrote: bool,
    wrote_here: bool,
    command_pending: bool,
    submissions: usize,
    missed: bool,
    denied: bool,
}

impl Evidence {
    pub fn missed(&mut self, denied: bool) {
        self.missed = true;
        self.denied |= denied;
    }

    pub fn saw(&mut self, act: &Act<Spot>, console_input: bool) {
        if matches!(act, Act::Move { .. }) { return; }
        self.missed = false;
        self.acted = true;
        if matches!(act, Act::Open { .. } | Act::Focus { .. }) {
            // Do not pair text in one shell with an Enter in a different one.
            self.command_pending = false;
            if matches!(act, Act::Open { .. }) { self.wrote_here = false; }
            return;
        }
        self.operated = true;
        let mut enter = false;
        match act {
            Act::Type { text } => {
                let wrote = text.chars().any(|c| !c.is_control());
                self.wrote |= wrote;
                self.wrote_here |= wrote;
                self.command_pending |= console_input && wrote;
                enter = text.ends_with('\n');
            }
            Act::Press { chord, .. } => {
                let wrote = matches!(chord.key, Key::Char('v') if chord.ctrl)
                    || matches!(chord.key, Key::Char(_) if !chord.ctrl && !chord.alt && !chord.win)
                    || chord.shift && chord.key == Key::Insert;
                self.wrote |= wrote;
                self.wrote_here |= wrote;
                enter = chord.key == Key::Enter;
            }
            _ => {}
        }
        if console_input && enter && self.command_pending {
            self.submissions += 1;
            self.command_pending = false;
        }
    }
}

pub(super) struct Check {
    needs: Vec<Need>,
    pub evidence: Evidence,
    challenged: bool,
    refresh: bool,
}

impl Check {
    pub fn new(goal: &str) -> Self {
        Self { needs: outcomes(goal), evidence: Evidence::default(), challenged: false, refresh: false }
    }

    /// The first turn already contains the reporting format: doing the task correctly costs no extra turn.
    pub fn instructions(&self) -> Option<String> {
        let n = self.needs.len();
        (n > 1).then(|| format!(
            "Check all {n} outcomes in order, including work after opening an app. Only when all are verified: done RESULT 1 | RESULT 2 ... (one visible result per outcome, separated by |)."
        ))
    }

    pub fn correct(&mut self, words: &[String]) {
        self.challenged = false;
        self.refresh = true;
        // A clarification must not force the model to retype or resubmit something it already did.
        self.evidence.changed = false;
        self.evidence.missed = false;
        self.evidence.denied = false;
        for line in words {
            let revised = outcomes(line);
            if revised.is_empty() { continue; } // a detail or an answer, not a new set of steps
            let folded = plain(line);
            if ["y ", "ademas ", "tambien ", "and ", "also "].iter().any(|s| folded.trim_start().starts_with(s)) {
                self.needs.extend(revised);
            } else {
                self.needs = revised;
                self.evidence = Evidence::default();
            }
        }
    }

    pub fn refresh(&mut self) -> bool { std::mem::take(&mut self.refresh) }
    pub fn challenged(&self) -> bool { self.challenged }

    pub fn observe(&mut self, evidence: Evidence, moved: bool) {
        self.evidence = evidence;
        if moved {
            self.evidence.changed = true;
            self.challenged = false;
        }
    }

    fn missing(&self, visible: bool) -> Option<&'static str> {
        let e = self.evidence;
        if e.missed && !(self.challenged && visible) {
            return Some("The last attempt failed or its effect is unknown. Check what actually happened.");
        }
        let commands = self.needs.iter().filter(|&&n| n == Need::Command).count();
        let last_is_command = self.needs.iter().rev().find(|n| matches!(n, Need::Write | Need::Command)) == Some(&Need::Command);
        if e.submissions < commands || e.command_pending && last_is_command {
            return Some("Opening a shell or typing is not running a command. Check which requested line lacks an approved Enter in the session console.");
        }
        let text_after_open = self.needs.iter().rposition(|n| *n == Need::Window)
            .is_some_and(|at| self.needs[at + 1..].contains(&Need::Write));
        if self.needs.contains(&Need::Write) && (!e.wrote || text_after_open && !e.wrote_here) {
            return Some("No successful text input was observed. Opening or focusing a window is not writing.");
        }
        if self.needs.contains(&Need::Work) && !e.operated {
            return Some("Opening an app alone does not perform the requested work inside it.");
        }
        if self.needs.contains(&Need::Window) && !e.acted && !visible {
            return Some("No action ran. If already satisfied on screen, use done visible: followed by the actual result.");
        }
        if e.acted && !e.changed && !visible {
            return Some("There was no confirmed change. Use done visible: with the result only if you can see it.");
        }
        None
    }

    /// Ok asks for another observation, not a replay. A second unsupported claim with no progress stops honestly.
    pub fn finish(&mut self, result: String, trailing: bool, news: &mut Vec<String>) -> Result<(), End> {
        if self.evidence.denied {
            return Err(End::Failed("Quedó una acción sin autorizar. No la repetí ni di por terminado el encargo.".into()));
        }
        let seen = result.trim().split_once(':').filter(|(label, _)| label.eq_ignore_ascii_case("visible")).map(|(_, text)| text);
        let report = seen.unwrap_or(&result).trim();
        let parts: Vec<_> = if self.needs.len() > 1 { report.split('|').map(str::trim).collect() } else { vec![report] };
        let incomplete = parts.len() != self.needs.len().max(1) || parts.iter().enumerate().any(|(i, part)| {
            part.is_empty() || parts[..i].contains(part)
                || (!self.evidence.acted || seen.is_some() || parts.len() > 1) && matches!(plain(part).trim_matches(['.', '!']), "ok" | "ya" | "hecho" | "listo" | "done")
        });
        let reason = if trailing { "Other actions followed done and did not run." }
            else if let Some(why) = self.missing(seen.is_some()) { why }
            else if incomplete { "The report lacks a distinct result for each part." }
            else { return Err(End::Done(parts.join(" · "))); };
        if self.challenged {
            return Err(End::Failed("faltó verificar el encargo completo en pantalla. La tarea quedó sin terminar.".into()));
        }
        self.challenged = true;
        self.refresh = true;
        news.push(format!("not run: done. {reason} Recheck the whole goal and corrections on the fresh image. Continue only missing work; never repeat an uncertain effect. Ask or fail if blocked."));
        if let Some(check) = self.instructions() { news.push(check); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requested_outcomes_count_not_names_or_dictation() {
        assert_eq!(outcomes("abre el Centro de redes y recursos compartidos"), [Need::Window]);
        assert_eq!(outcomes("abre el bloc y escribe «abre cmd y ejecuta dir»"), [Need::Window, Need::Write]);
        assert_eq!(outcomes("Open Notepad, type hello and then save it; check the result"), [Need::Window, Need::Write, Need::Work, Need::Read]);
        assert_eq!(outcomes("abre una terminal para ejecutar dir\ndime qué aparece"), [Need::Window, Need::Command, Need::Read]);
        assert_eq!(outcomes("ejecuta dir en la consola"), [Need::Command]);
    }
}
