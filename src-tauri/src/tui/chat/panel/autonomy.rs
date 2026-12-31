//! `/autonomy` (C1 T3), on the panel's side. Every change goes through `Memory::set_autonomy` /
//! `autonomy_emergency_stop`, which audit it with before and after in the same step; nothing here writes settings.
//!
//! - `/autonomy` shows the switches globally and for the selected session's project, the profile of each, and the rate limits.
//! - `/autonomy preset <strict|dev> [--project <ruta>]` shows before → after and waits: the next line typed is the answer
//!   (`sí`, `si`, `s`, `y`, `yes` apply; anything else cancels, and says so).
//! - `/autonomy set <bandera> <on|off> [--project <ruta>]` moves one switch at once.
//! - `/autonomy stop` is the emergency brake: no confirmation, and it withdraws a confirmation that waits.
use super::{commands, Panel};
use crate::aether::{CREATE_WINDOW_MS, MAX_CREATES_PER_WINDOW};
use crate::assistant::actions::{AUTO_WINDOW_MS, MAX_AUTO_KILLS_PER_WINDOW, MAX_AUTO_PER_WINDOW};
use crate::persistence::autonomy::{set_flag, Preset, Scope, FLAGS};
use crate::persistence::{AutonomySettings, Memory};
use std::sync::Arc;

const NO_MEMORY: &str = "La memoria de AETHER no está disponible: /autonomy no puede leer ni guardar la autonomía.";
const CEILING: &str = "En el chat, tu pedido basta para ejecutar sus pasos. Solo se pide confirmación para cerrar o eliminar terminales de agentes o reiniciar agentes activos, incluso con auto_kill. Los bloqueos de seguridad siguen vigentes.";
const AUTO_VERIFY_NOTE: &str = "auto_verify queda guardada, pero ninguna función lo usa todavía.";

/// A preset that waits for the user's answer.
pub(super) struct Pending {
    scope: Scope,
    after: AutonomySettings,
    origin: String,
}

#[cfg(test)]
impl Pending {
    /// A preset that waits, for the tests of other answers (the voice never gives one).
    pub(super) fn for_test() -> Self {
        Self { scope: Scope::Global, after: AutonomySettings::default(), origin: String::new() }
    }
}

enum Parsed {
    Show,
    Preset(Preset, Scope),
    Set(String, bool, Scope),
    Stop,
}

fn flag(s: &AutonomySettings, name: &str) -> bool {
    match name {
        "enabled" => s.enabled,
        "auto_spawn" => s.auto_spawn,
        "auto_kill" => s.auto_kill,
        "auto_create" => s.auto_create,
        "edits" => s.edits,
        _ => s.auto_verify,
    }
}

fn yes_no(on: bool) -> &'static str { if on { "sí" } else { "no" } }

/// The words of the line, and where they apply: `--project <ruta>` ends the line (the folder may hold spaces).
fn parse(arg: &str) -> Option<Parsed> {
    let (head, scope) = match arg.find("--project") {
        None => (arg.trim(), Scope::Global),
        Some(at) => {
            let folder = arg[at + "--project".len()..].trim().trim_matches('"').trim();
            if folder.is_empty() { return None; }
            // Saved by where the folder really is, the way automatic starts and missions look it up; a path that
            // cannot be resolved is kept as typed and refused by the store.
            let real = crate::aether::workspace::real_path(std::path::Path::new(folder)).map(|p| p.to_string_lossy().into_owned());
            (arg[..at].trim(), Scope::Project(real.unwrap_or_else(|_| folder.to_owned())))
        }
    };
    let words: Vec<&str> = head.split_whitespace().collect();
    match (words.as_slice(), &scope) {
        ([], Scope::Global) => Some(Parsed::Show),
        (["stop"], Scope::Global) => Some(Parsed::Stop),
        (["preset", name], _) => Some(Parsed::Preset(Preset::parse(name)?, scope)),
        (["set", name, value], _) => {
            let on = match value.to_lowercase().as_str() {
                "on" | "sí" | "si" | "activar" => true,
                "off" | "no" | "desactivar" => false,
                _ => return None,
            };
            Some(Parsed::Set((*name).to_owned(), on, scope))
        }
        _ => None,
    }
}

fn label(scope: &Scope) -> String {
    match scope {
        Scope::Global => "global".to_owned(),
        Scope::Project(p) => format!("el proyecto {}", p.replace('\\', "/")),
    }
}

fn is_yes(text: &str) -> bool {
    matches!(text.trim().to_lowercase().as_str(), "sí" | "si" | "s" | "y" | "yes")
}

impl Panel {
    fn autonomy_memory(&self) -> Option<Arc<Memory>> {
        self.engine.as_ref().and_then(|engine| engine.live_memory())
    }

    pub(super) fn autonomy_command(&mut self, arg: &str, session: Option<&str>) {
        let cancelled = self.autonomy_pending.take().is_some();
        let Some(parsed) = parse(arg) else {
            self.note = Some(commands::direct::usage_note("autonomy"));
            return;
        };
        let Some(memory) = self.autonomy_memory() else {
            self.note = Some(NO_MEMORY.to_owned());
            return;
        };
        match parsed {
            Parsed::Show => {
                self.note = None;
                let body = self.autonomy_table(&memory, session);
                self.print(("Autonomía".to_owned(), body));
            }
            Parsed::Stop => {
                self.note = Some(match memory.autonomy_emergency_stop(crate::collector::now_ms()) {
                    Ok(n) => format!(
                        "Freno de emergencia: autonomía apagada (interruptor maestro en no). {n} {} de proyecto {}.{}",
                        if n == 1 { "anulación" } else { "anulaciones" },
                        if n == 1 { "limpiada" } else { "limpiadas" },
                        if cancelled { " Confirmación pendiente cancelada." } else { "" },
                    ),
                    Err(why) => why,
                });
            }
            Parsed::Preset(preset, scope) => self.autonomy_preset(&memory, preset, scope),
            Parsed::Set(name, on, scope) => self.autonomy_set(&memory, &name, on, scope),
        }
    }

    /// The switches a change to `scope` starts from, and whether the scope already has its own.
    fn autonomy_base(memory: &Memory, scope: &Scope) -> Result<(AutonomySettings, bool), String> {
        match scope {
            Scope::Global => Ok((memory.settings(), true)),
            Scope::Project(p) => Ok(match memory.autonomy_override(p)? {
                Some(own) => (own.flags, true),
                None => (memory.settings(), false),
            }),
        }
    }

    fn autonomy_preset(&mut self, memory: &Memory, preset: Preset, scope: Scope) {
        let (before, exists) = match Self::autonomy_base(memory, &scope) {
            Ok(base) => base,
            Err(why) => {
                self.note = Some(why);
                return;
            }
        };
        let after = preset.flags();
        if before == after && exists {
            self.note = Some(format!("El perfil {} ya está aplicado en {}: no hay nada que cambiar.", preset.name(), label(&scope)));
            return;
        }
        let mut lines = vec![format!("Preset {} para {}: {} → {}", preset.name(), label(&scope), Preset::of(before).name(), preset.name())];
        lines.extend(FLAGS.iter().filter(|f| flag(&before, f) != flag(&after, f)).map(|f| format!("  {f}: {} → {}", yes_no(flag(&before, f)), yes_no(flag(&after, f)))));
        if matches!(scope, Scope::Project(_)) && !memory.settings().enabled {
            lines.push("Aviso: el interruptor maestro global está apagado; esta anulación no tendrá efecto hasta que lo enciendas.".to_owned());
        }
        self.print(("Autonomía".to_owned(), lines.join("\n")));
        self.note = Some("Escribe «sí» para aplicarlo; cualquier otra respuesta cancela.".to_owned());
        let origin = match &scope {
            Scope::Global => format!("/autonomy preset {}", preset.name()),
            Scope::Project(p) => format!("/autonomy preset {} --project {p}", preset.name()),
        };
        self.autonomy_pending = Some(Pending { scope, after, origin });
    }

    fn autonomy_set(&mut self, memory: &Memory, name: &str, on: bool, scope: Scope) {
        let (before, exists) = match Self::autonomy_base(memory, &scope) {
            Ok(base) => base,
            Err(why) => {
                self.note = Some(why);
                return;
            }
        };
        let mut after = before;
        if let Err(why) = set_flag(&mut after, name, on) {
            self.note = Some(why);
            return;
        }
        let name = name.trim().to_lowercase();
        if after == before && exists {
            self.note = Some(format!("{name} ya estaba en {} en {}: no cambié nada.", yes_no(on), label(&scope)));
            return;
        }
        let origin = match &scope {
            Scope::Global => format!("/autonomy set {name} {}", if on { "on" } else { "off" }),
            Scope::Project(p) => format!("/autonomy set {name} {} --project {p}", if on { "on" } else { "off" }),
        };
        self.note = Some(match memory.set_autonomy(&scope, after, &origin, crate::collector::now_ms()) {
            Ok(()) => {
                let mut said = format!("Autonomía de {}: {name} → {}.", label(&scope), yes_no(on));
                if name == "auto_verify" { said.push(' '); said.push_str(AUTO_VERIFY_NOTE); }
                if matches!(scope, Scope::Project(_)) && !memory.settings().enabled {
                    said.push_str(" El interruptor maestro global está apagado: no tendrá efecto hasta que lo enciendas.");
                }
                said
            }
            Err(why) => why,
        });
    }

    /// The line typed while a preset waits: a yes applies it, anything else cancels it. Said in the note; never sent to the model.
    pub(super) fn answer_autonomy(&mut self, text: &str) {
        let Some(pending) = self.autonomy_pending.take() else { return };
        if !is_yes(text) {
            self.note = Some("Confirmación cancelada: no cambié nada.".to_owned());
            return;
        }
        let Some(memory) = self.autonomy_memory() else {
            self.note = Some(NO_MEMORY.to_owned());
            return;
        };
        self.note = Some(match memory.set_autonomy(&pending.scope, pending.after, &pending.origin, crate::collector::now_ms()) {
            Ok(()) => format!("Autonomía de {}: perfil {} aplicado.", label(&pending.scope), Preset::of(pending.after).name()),
            Err(why) => why,
        });
        self.refresh_engine_view();
    }

    /// The text of bare `/autonomy`: a table of the six switches, the profiles, the limits and the hard ceiling.
    fn autonomy_table(&self, memory: &Memory, session: Option<&str>) -> String {
        let global = memory.settings();
        let folder = if session.is_some() && self.selected.as_deref() == session && self.selected_folder_known {
            self.selected_folder.clone().or_else(|| session.and_then(|row| self.engine.as_ref().and_then(|e| e.session_folder(row))))
        } else {
            session.and_then(|row| self.engine.as_ref().and_then(|e| e.session_folder(row)))
        };
        let own = folder.as_deref().and_then(|f| memory.autonomy_override_for(f).ok().flatten());
        let effective = memory.effective_autonomy_for(folder.as_deref());
        let mut lines = vec![match (session, folder.as_deref()) {
            (None, _) => "Proyecto: sin proyecto seleccionado (se muestra el estado global)".to_owned(),
            (Some(_), None) => "Proyecto: la sesión seleccionada no tiene carpeta conocida (se muestra el estado global)".to_owned(),
            (Some(_), Some(f)) => match &own {
                Some(o) => format!("Proyecto: {f} (anulación de {})", o.project),
                None => format!("Proyecto: {f} (sin anulación propia)"),
            },
        }];
        lines.push(format!("{:<12} {:<7} {:<9} {}", "interruptor", "global", "proyecto", "efectivo"));
        for name in FLAGS {
            let project = match (&own, folder.is_some()) {
                (Some(o), _) => yes_no(flag(&o.flags, name)),
                (None, true) => "hereda",
                (None, false) => "—",
            };
            lines.push(format!("{name:<12} {:<7} {project:<9} {}", yes_no(flag(&global, name)), yes_no(flag(&effective, name))));
        }
        lines.push(format!(
            "Perfil global: {} · perfil del proyecto: {} · efectivo: {}",
            Preset::of(global).name(),
            own.as_ref().map_or("hereda", |o| o.profile.name()),
            Preset::of(effective).name(),
        ));
        lines.push("Con el interruptor maestro (enabled) apagado todo queda apagado, tenga o no anulación el proyecto.".to_owned());
        lines.push("Límites de tasa:".to_owned());
        lines.push(format!("  create_project: máx. {MAX_CREATES_PER_WINDOW} cada {} min", CREATE_WINDOW_MS / 60_000));
        lines.push(format!("  acciones automáticas: máx. {MAX_AUTO_PER_WINDOW} cada {} min (paradas: máx. {MAX_AUTO_KILLS_PER_WINDOW})", AUTO_WINDOW_MS / 60_000));
        lines.push(CEILING.to_owned());
        lines.join("\n")
    }

    /// Whether the effective autonomy of the selected session's project (global when none) has an automatic switch on,
    /// and then its profile. The master switch alone grants nothing, so it alone shows no badge.
    pub(super) fn autonomy_badge_now(&self) -> Option<String> {
        let memory = self.autonomy_memory()?;
        let folder = if self.selected_folder_known {
            self.selected_folder.clone()
        } else {
            self.selected.as_deref().and_then(|row| self.engine.as_ref().and_then(|e| e.session_folder(row)))
        };
        let effective = memory.effective_autonomy_for(folder.as_deref());
        FLAGS.iter().any(|f| *f != "enabled" && flag(&effective, f)).then(|| Preset::of(effective).name().to_owned())
    }

    /// The radar row the user selected, so the badge follows its project. Reads the database only when the row changed.
    pub(in crate::tui) fn select_session(&mut self, row: Option<&str>) {
        if self.selected.as_deref() == row && !self.selected_folder_known { return; }
        self.selected = row.map(str::to_owned);
        self.selected_folder = None;
        self.selected_folder_known = false;
        self.autonomy_badge = self.autonomy_badge_now();
    }

    /// Like `select_session`, with the radar row's already-resolved folder from `Board` so UI-thread navigation
    /// never clones the event store or calls synchronous terminal-host IPC.
    pub(in crate::tui) fn select_session_with_folder(&mut self, row: Option<&str>, folder: Option<&str>) {
        let next_folder = row.and(folder);
        if self.selected.as_deref() == row && self.selected_folder.as_deref() == next_folder && self.selected_folder_known {
            return;
        }
        self.selected = row.map(str::to_owned);
        self.selected_folder = next_folder.map(str::to_owned);
        self.selected_folder_known = true;
        self.autonomy_badge = self.autonomy_badge_now();
    }

    /// `AUTO: <perfil>` for the status bar, when something automatic is on for the selected project.
    pub(in crate::tui) fn autonomy_badge(&self) -> Option<&str> { self.autonomy_badge.as_deref() }
}
