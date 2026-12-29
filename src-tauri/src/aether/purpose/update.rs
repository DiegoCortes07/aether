//! Apply the user's own clauses as one local change. Nothing in a model
//! response, a notification or a visible UI label can reach this path.
use super::{fold, language::{self, Clause, Intent}, select, Aether, Book, Frame, Link, Probe, Purpose, Resolution, Scope};
use crate::assistant;
use crate::persistence::Memory;
use std::collections::BTreeSet;

pub(super) const FAILURE: &str = "No pude actualizar el seguimiento local. Consulta los pendientes antes de volver a intentarlo.";

fn key_for_fact(item: &Purpose, kind: &str, text: &str) -> String {
    // Corrections replace a current facet; unrelated decisions coexist.
    let terms = select::terms(text);
    let update = fold(text);
    let replace = update.contains("cambie de opinion") || update.contains("cambiado de opinion")
        || update.contains("en lugar de") || update.contains("en vez de") || update.contains("mejor no");
    let mut slots: Vec<_> = item.parts.iter().filter(|(k, _)| k.starts_with(kind)).collect();
    slots.sort_by_key(|(_, p)| std::cmp::Reverse(p.turn));
    if let Some((key, _)) = slots.iter().find(|(_, p)| replace || !terms.is_disjoint(&select::terms(&p.body))) {
        return (*key).clone();
    }
    // Four different recent facets per category. No unbounded model history.
    (0..4).map(|i| format!("{kind}:{i}")).find(|slot| !item.parts.contains_key(slot))
        .unwrap_or_else(|| slots.last().unwrap().0.clone())
}

fn remove_last(item: &mut Purpose, decision_only: bool, query: &str) -> bool {
    let terms = select::terms(query);
    let chosen = item.parts.iter().filter(|(k, _)| select::declaration(k) || (!decision_only
        && matches!(k.as_str(), "progress" | "next" | "block" | "unblocked" | "checked" | "correction"
            | "reported" | "remaining" | "obstacle" | "promise" | "intent")))
        .max_by_key(|(_, p)| (select::terms(&p.body).intersection(&terms).count(), p.turn, p.at))
        .map(|(key, _)| key.clone());
    if let Some(key) = chosen { item.parts.remove(&key); true } else { false }
}

impl super::Frame {
    pub(super) fn change(aether: &Aether, db: &Memory, scope: &Scope, book: &mut Book,
        clauses: &[Clause], turn: i64, now: u64, selected: Option<&str>) -> Result<Self, String> {
        use Intent::*;
        let mut edited = BTreeSet::new();
        let mut reply = None;
        let mut created = false;
        let mut focus = select::focus(book);
        let mut has_request = false;
        for Clause { kind, text } in clauses {
            let kind = *kind;
            let declaration = matches!(kind, Decision | Preference | Constraint);
            let fields = select::terms(text);
            let mut candidates = if kind == Start {
                // Repeated requests for the same purpose must not duplicate it;
                // a second VM with a different qualifier is a different purpose.
                book.items.iter().enumerate().filter(|(_, item)| !item.title.is_empty() && !item.forget
                    && !select::closed(item) && !fields.is_empty() && select::terms(&item.title) == fields)
                    .map(|(index, _)| index).collect()
            } else if declaration {
                let matched = select::matches(book, text, false);
                if matched.is_empty() { focus.into_iter().collect() } else { matched }
            } else {
                select::targets(book, kind, text)
            };
            if candidates.is_empty() && (kind == Start || declaration) {
                if created { return Err("Hay más de un asunto nuevo. ¿Cuál quieres dejar en seguimiento primero?".into()); }
                created = true;
                let title = if kind == Start { assistant::clean(text, 240) } else { String::new() };
                candidates.push(book.items.len());
                book.items.push(Purpose::new(scope, turn, now, title));
            }
            let [index] = candidates.as_slice() else {
                if book.items.is_empty() && matches!(kind, Resume | Blocked | Unblocked | Reported | Verified | Promise | Pending) {
                    // Keep the original single-chat recall and ordinary assistant intact.
                    return Ok(Frame::default());
                }
                if candidates.is_empty() && matches!(kind, Pending | Blocked | Reported | Verified | Promise | Unblocked) {
                    return Ok(Frame::default());
                }
                return Err(select::ask(book, &candidates));
            };
            let index = *index;
            let item = &mut book.items[index];
            if item.title.is_empty() && matches!(kind, Cancel | Done | Wait | Pause | ForgetGoal | Resume | Mute | Unmute) {
                return Err("Eso es un recuerdo, no un objetivo abierto. ¿De qué trabajo hablamos?".into());
            }
            let label = select::label(item);
            let body = assistant::clean(text, 260);
            item.touched = now;
            let mut keep = true;
            let answer = match kind {
                Start => {
                    if select::paused(item, now) { item.put("state", turn, now, "active"); }
                    has_request = true;
                    None
                }
                Resume => {
                    if select::closed(item) { return Err("Ese objetivo ya está cerrado. ¿Quieres iniciar uno nuevo?".into()); }
                    item.put("state", turn, now, "active");
                    item.parts.remove("after");
                    // Resuming the focus is deterministic. Answering how to
                    // continue belongs to the model, with its ordinary tools.
                    has_request = true;
                    None
                }
                Pause => {
                    keep = false;
                    let tomorrow = fold(text).contains("manana");
                    item.put("state", turn, now, if tomorrow { "tomorrow" } else { "paused" });
                    if tomorrow {
                        let after = db.purpose_tomorrow(now).ok_or(FAILURE)?;
                        item.put("after", turn, now, after.to_string());
                    } else {
                        item.parts.remove("after");
                        item.wake_at = None;
                    }
                    let until = if tomorrow { "hasta mañana" } else { "hasta que lo retomes" };
                    Some(format!("Dejo «{label}» en pausa {until}. No lo cancelé."))
                }
                Cancel | Done => {
                    keep = false;
                    item.put("state", turn, now, if kind == Done { "done" } else { "cancelled" });
                    for slot in ["wait", "after", "condition", "offer", "notify"] { item.parts.remove(slot); }
                    Some(format!("Marqué «{label}» como {}. Ya no queda pendiente. No detuve ni cambié ningún agente.",
                        if kind == Done { "terminado por indicación tuya" } else { "cancelado" }))
                }
                Mute | Unmute => {
                    if kind == Mute {
                        item.put("mute", turn, now, "yes");
                        item.parts.remove("offer");
                        Some(format!("No volveré a emitir avisos de «{label}». El objetivo no se ha borrado."))
                    } else {
                        item.parts.remove("mute");
                        item.put("notify", turn, now, now.to_string());
                        Some(format!("Quité el silencio de «{label}». Siguen vigentes tus ajustes de proactividad."))
                    }
                }
                ForgetGoal => {
                    keep = false;
                    item.forget = true;
                    Some("Retiré el objetivo y su seguimiento de la memoria de trabajo. El historial original sigue en el chat.".into())
                }
                ForgetDecision | Correct => {
                    if !remove_last(item, kind == ForgetDecision, text) {
                        return Err("No identifiqué el recuerdo que quieres cambiar. ¿A qué dato te refieres?".into());
                    }
                    let correction = (kind == Correct).then(|| text.split_once(':')).flatten()
                        .map(|(_, value)| value.trim()).filter(|value| !value.is_empty());
                    if let Some(value) = correction {
                        item.put("correction", turn, now, assistant::clean(value, 240));
                    }
                    if item.title.is_empty() && item.parts.is_empty() { keep = false; item.forget = true; }
                    Some(if kind == ForgetDecision { "Retiré esa decisión de la memoria de trabajo; no borré el historial.".into() }
                        else if correction.is_some() { "Corregí el dato anterior con lo que acabas de indicar.".into() }
                        else { "Dejé de usar ese dato. ¿Con qué información debería reemplazarlo?".into() })
                }
                ProjectOnly => {
                    item.restricted = true;
                    if item.project.is_none() { item.project = scope.project.clone(); }
                    Some(if item.project.is_some() { "Solo usaré este asunto dentro de su proyecto.".into() }
                        else { "No tengo un proyecto inequívoco. Por precaución limité este asunto a la conversación de origen.".into() })
                }
                Wait => {
                    let events = aether.assistant.events_arc();
                    let probe = Probe::new(aether, &events, now);
                    match probe.resolve(text, selected) {
                        Resolution::Bound(link) => {
                            if let Link::Session { project: Some(folder), .. } = &link {
                                if item.project.as_ref().is_some_and(|p| p != &assistant::norm(folder)) {
                                    return Err("El agente pertenece a otro proyecto. No lo enlacé a este objetivo.".into());
                                }
                            }
                            bind(item, turn, now, &link)?;
                            item.put("condition", turn, now, body);
                            Some(format!("Vinculé la espera a «{label}». Un informe del agente no demostrará que el objetivo esté cumplido. No ejecutaré nada por mi cuenta."))
                        }
                        Resolution::Missing if !text.contains('#') && !fold(text).contains("agente") && !fold(text).contains("cuando termine") => {
                            item.put("condition", turn, now, body);
                            Some(format!("Anoté la condición de «{label}». Aún no tengo una señal local para comprobarla automáticamente."))
                        }
                        _ => return Err("¿Qué agente o misión esperas? Indica su #etiqueta o selecciona un único agente en Radar. No enlacé ninguno.".into()),
                    }
                }
                Decision | Preference | Constraint => {
                    let category = match kind { Decision => "decision", Preference => "preference", _ => "constraint" };
                    let amended = fold(text);
                    if amended.contains("cambie de opinion") || amended.contains("cambiado de opinion") {
                        remove_last(item, true, text);
                    }
                    let key = key_for_fact(item, category, text);
                    item.put(&key, turn, now, body);
                    None
                }
                Pending | Blocked | Unblocked | Verified | Promise | Reported => {
                    let slot = match kind {
                        Pending => { item.parts.remove("remaining"); "next" }
                        Blocked => { item.parts.remove("unblocked"); item.parts.remove("obstacle"); "block" }
                        Unblocked => { item.parts.remove("block"); item.parts.remove("obstacle"); "unblocked" }
                        Verified => "checked", Promise => "intent", _ => "progress",
                    };
                    item.put(slot, turn, now, body);
                    None
                }
                Overview | Source | Recall | OptIn | OptOut => continue,
            };
            if answer.is_some() { reply = answer; }
            edited.insert(index);
            focus = keep.then_some(index);
            book.focus = focus.map(|i| book.items[i].id);
        }
        let items: Vec<_> = edited.iter().map(|&i| &book.items[i]).collect();
        let revised = !items.is_empty() && db.edit_purposes(scope, turn, &items, book.focus).map_err(|_| FAILURE)?;
        if revised {
            aether.thread.leases.invalidate();
            aether.thread.portable.clear(Some(&scope.chat));
        }
        if let Some(answer) = reply.filter(|_| !has_request) { return Ok(Frame::local(answer)); }
        let mut frame = focus.map(|index| Frame::selected(scope, &book.items[index], turn, now)).unwrap_or_default();
        frame.revised = revised;
        Ok(frame)
    }
}

pub(super) fn bind(item: &mut Purpose, turn: i64, now: u64, link: &Link) -> Result<(), String> {
    let body = serde_json::to_string(link).map_err(|_| FAILURE)?;
    for slot in ["signal", "receipt", "integration", "cursor", "notify", "offer"] { item.parts.remove(slot); }
    item.put("wait", turn, now, body);
    if let Link::Session { id, .. } = link {
        item.parts.get_mut("wait").unwrap().session = Some(id.clone());
    }
    Ok(())
}

/// A model can contribute a bounded claim under an established purpose; it
/// cannot set its state, link a session, change a decision, or establish proof.
pub(super) fn claims(item: &mut Purpose, turn: i64, now: u64, answer: &str) -> bool {
    let mut changed = false;
    for clause in language::reports(answer) {
        let slot = match clause.kind {
            Intent::Reported => "reported", Intent::Pending => "remaining",
            Intent::Blocked if item.get("unblocked").is_none() => "obstacle",
            Intent::Promise => "promise", _ => continue,
        };
        if !super::safe_text(&clause.text) || item.get(slot) == Some(clause.text.as_str()) { continue; }
        item.put(slot, turn, now, assistant::clean(&clause.text, 240));
        changed = true;
    }
    changed
}
