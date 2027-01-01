//! What follows from a yes, for the card that asks for it: a short block under what will be done, right over the
//! buttons, so the user weighs what changes and not only what the operation is called.
//!
//! Each line is something the code behind the operation does, or cannot take back, never a guess about the agent or
//! the command it starts. An operation whose own sentence already says all of it has none. They are words on a card:
//! they decide nothing, and neither the question, the danger phrase nor what a yes authorizes depends on them.
use super::dispatch::global::GlobalKind;
use super::{ConfirmPart, Op, PartKind};
use crate::assistant::actions::Proposal;

/// What heads the block.
pub(super) const LABEL: &str = "Si autorizas";

const AS_YOU: &str = "El agente lo recibe como si lo escribieras tú y puede actuar sobre tus archivos.";
const KEPT: &str = "Se corta lo que esté haciendo; lo que ya escribió en disco se queda.";
const GOES_ON: &str = "Sigue en segundo plano: puedes seguir escribiendo y te aviso al terminar.";

/// What a yes to `op` brings.
pub(super) fn of_op(op: &Op) -> Vec<&'static str> {
    match op {
        Op::CreateProject { .. } => vec!["Se crean archivos en tu disco; no se publica nada."],
        Op::CreateRepo { public: true, .. } => vec!["Cualquiera en internet podrá ver el repositorio."],
        Op::CreateRepo { public: false, .. } => vec!["Solo lo verás tú y a quien invites."],
        Op::PushInitial { .. } => vec!["Tu código sale de este equipo y lo ve quien tenga acceso al repositorio."],
        Op::Publish(_) => vec!["Los commits salen de este equipo y los ve quien tenga acceso al repositorio."],
        Op::Process(plan) => plan.consequences(),
        Op::StopProcess(plan) if plan.is_program() => vec!["Se cierra solo ese programa. Lo que no haya guardado se pierde."],
        Op::StopProcess(_) => vec!["Se pedirá detener solo este proceso. Los cambios ya aplicados no se deshacen."],
        Op::Operation(_) => vec![
            "Se ejecutará con tu usuario, sin aislamiento de archivos ni de red. Puede afectar a otras carpetas o servicios.",
            "El modelo recibirá la salida resumida. /undo no deshace los efectos de un comando.",
        ],
        Op::IntegrateWorktrees(_) | Op::AgentIntegration(_) => vec![GOES_ON],
        // With nobody to wait for, it starts at once.
        Op::ScheduleIntegration(s) if s.waiting_on.is_empty() => vec![GOES_ON],
        Op::ScheduleIntegration(_) => vec!["Se hará más tarde. Si un agente queda a medias, volveré a preguntarte."],
        Op::Dispatch(m) => mission(m.plan.is_folder()),
        Op::Delegate(m) => mission(m.mission.plan.is_folder()),
        Op::Compare(_) => vec!["Dos agentes trabajan a la vez y los dos consumen uso.", "Cada uno tiene una carpeta y una rama propias; no toco tu árbol."],
        Op::MergeMission(_) => vec!["Tu rama recibe un commit de integración; no se sube nada a origin."],
        Op::DeliverMission(_) => vec![AS_YOU],
        Op::EditsOn => vec!["Un «sí» puede cubrir un cambio y la comprobación que veas en la misma tarjeta."],
        Op::Edit(e) if e.check.is_some() => vec!["Primero escribo el cambio sin commit. Solo si se aplica, ejecuto la comprobación indicada con tu usuario.", "/undo revierte el cambio, no los efectos de la comprobación."],
        Op::Edit(_) => vec!["Se escribe en tu carpeta de trabajo, sin commit.", "/undo lo devuelve mientras el archivo no cambie después."],
        Op::Run(r) if r.local.is_some() => vec!["Corre en este PC solo esta vez. La política git-only no cambia.", "/undo no deshace lo que escriban estos pasos."],
        Op::Run(r) if r.declared.is_some() => vec!["Corre el código del proyecto en tu equipo con tu usuario; puedes cortarlo mientras corre.", "/undo no deshace lo que los pasos escriban."],
        Op::Run(_) => vec!["Corre en tu equipo con tu usuario, 10 minutos como mucho.", "/undo no deshace lo que el comando escriba."],
        Op::McpCall(_) => vec!["Lo que haga ese programa queda fuera de AETHER: no puedo deshacerlo."],
        Op::Pilot(_) => vec!["Actúo sobre lo que tengas abierto, con tu usuario y tus sesiones: lo que haga en otros programas no puedo deshacerlo."],
        Op::ComputerUse(_) => vec!["This affects the selected application and cannot be undone by Aether."],
        Op::Cloud(p) if p.origin.is_some() => match p.action {
            super::cloud::Action::Publish => vec!["The listed commits leave this PC using the Git credential for origin."],
            super::cloud::Action::Promote => vec!["This advances the configured integration branch. It does not update the default branch."],
            super::cloud::Action::Refresh | super::cloud::Action::Notify => vec!["This reads GitHub evidence with the indicated session. It grants no write access."],
            super::cloud::Action::Download => vec!["This writes the selected artifact to a new local folder. It does not run it."],
            super::cloud::Action::Cancel => vec!["This requests cancellation of the current GitHub run. It does not delete branches."],
            _ => vec!["This contacts GitHub and can trigger hosted workflows or incur provider charges."],
        },
        Op::CloudMachine(ask) => ask.consequences(),
        Op::Cloud(_) => vec!["This changes only the shown project's Cloud integration state; it does not authorize any other operation."],
        Op::GlobalAgents(g) => match &g.kind {
            GlobalKind::Message { .. } => vec!["Cada agente lo recibe como si lo escribieras tú y puede actuar sobre tus archivos."],
            GlobalKind::Stop => vec![KEPT],
        },
        _ => Vec::new(),
    }
}

fn mission(folder: bool) -> Vec<&'static str> {
    if folder {
        vec!["El agente trabaja directamente en esa carpeta, sin una rama aparte, y consume uso."]
    } else {
        vec!["El agente trabaja en una carpeta y una rama nuevas, y consume uso; no toco tu árbol.", "/discard borra esa carpeta y esa rama."]
    }
}

/// What a yes to the terminal action `p` brings; `remembers`: it also saves its folder (`actions::folders`).
pub(super) fn of_action(p: &Proposal, remembers: bool) -> Vec<&'static str> {
    let mut lines = match (p.action.as_str(), p.payload.as_str()) {
        ("term_write", _) => vec![AS_YOU],
        ("term_spawn", _) => vec!["El agente trabaja directamente en esa carpeta y consume uso."],
        ("term_resume", _) => vec!["El agente vuelve con lo que sabía y puede seguir con lo que hacía; consume uso."],
        ("term_kill", _) | ("term_key", "interrupt") => vec![KEPT],
        ("term_key", "approve") => vec!["El agente recibe el permiso que pide en su pantalla."],
        _ => Vec::new(),
    };
    if remembers { lines.push("Recuerdo esta carpeta: no volveré a preguntar por ella."); }
    lines
}

/// `parts` with `lines`, and then `note` (a budget reason), as the last block of the card. A card that had only its
/// sentence, `what`, keeps it word for word over them, and it holds the note already.
pub(super) fn add(mut parts: Vec<ConfirmPart>, what: &str, lines: Vec<&'static str>, note: Option<&str>) -> Vec<ConfirmPart> {
    let sentence = parts.is_empty();
    let note = note.filter(|note| !sentence && !parts.iter().any(|part| part.text.contains(*note)));
    let text = lines.into_iter().chain(note).collect::<Vec<_>>().join("\n");
    if text.is_empty() { return parts; }
    if sentence { parts.push(ConfirmPart::action(what)); }
    parts.push(ConfirmPart { kind: PartKind::Consequence, label: LABEL.into(), text });
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_keeps_what_it_said_and_ends_with_what_follows_from_a_yes() {
        let parts = add(vec![ConfirmPart::action("ejecutar «cargo test»")], "otra frase", vec!["Corre en tu equipo."], Some("Presupuesto: 4 de 5 USD."));
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], ConfirmPart::action("ejecutar «cargo test»"));
        assert_eq!((parts[1].kind, parts[1].label.as_str(), parts[1].text.as_str()), (PartKind::Consequence, LABEL, "Corre en tu equipo.\nPresupuesto: 4 de 5 USD."));
        // A card that was only its sentence keeps it whole, and the note it holds is not said twice.
        let parts = add(Vec::new(), "crear el proyecto «demo»\nPresupuesto: 4 de 5 USD.", vec!["Se crean archivos."], Some("Presupuesto: 4 de 5 USD."));
        assert_eq!(parts[0].text, "crear el proyecto «demo»\nPresupuesto: 4 de 5 USD.");
        assert_eq!(parts[1].text, "Se crean archivos.");
        // Nothing to say leaves the card as it was.
        assert!(add(Vec::new(), "quitar una raíz", Vec::new(), None).is_empty());
    }

    #[test]
    fn a_terminal_action_says_what_it_really_does() {
        let p = |action: &str, payload: &str| Proposal {
            title: String::new(), target_session: "t-a".into(), action: action.into(), payload: payload.into(), explanation: String::new(), launch: Default::default(),
        };
        assert_eq!(of_action(&p("term_write", "hola"), false), [AS_YOU]);
        assert_eq!(of_action(&p("term_key", "interrupt"), false), [KEPT]);
        assert!(of_action(&p("term_key", "deny"), false).is_empty());
        assert_eq!(of_action(&p("term_spawn", "claude"), true).len(), 2, "a yes that also saves the folder says so");
    }
}
