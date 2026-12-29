//! Apply explicit deterministic offline controls as one local change.
//! Durable 8-type capture (goals, decisions, preferences, constraints, blockers,
//! commitments, corrections) goes through the guarded `purpose_record` tool.
use super::{fold, language::{Clause, Intent}, select, Aether, Book, Frame, Link, Probe, Purpose, Resolution, Scope};
use crate::assistant;
use crate::persistence::Memory;
use std::collections::BTreeSet;

pub(super) const FAILURE: &str = "No pude actualizar el seguimiento local. Consulta los pendientes antes de volver a intentarlo.";

fn remove_last_decision(item: &mut Purpose, query: &str) -> bool {
    let terms = select::terms(query);
    let best_entry = item.entries.iter().enumerate()
        .filter(|(_, e)| e.status == "active" && matches!(e.entry_type.as_str(), "decision" | "preference" | "constraint"))
        .max_by_key(|(_, e)| (select::terms(&e.summary).intersection(&terms).count(), e.updated_at, e.id))
        .map(|(idx, e)| (idx, e.id, select::terms(&e.summary).intersection(&terms).count(), e.updated_at));
    let best_part = item.parts.iter()
        .filter(|(k, _)| select::declaration(k))
        .max_by_key(|(_, p)| (select::terms(&p.body).intersection(&terms).count(), p.at, p.turn))
        .map(|(k, p)| (k.clone(), select::terms(&p.body).intersection(&terms).count(), p.at));

    match (best_entry, best_part) {
        (Some((idx, id, e_hits, e_at)), Some((key, p_hits, p_at))) => {
            if (e_hits, e_at) >= (p_hits, p_at) {
                item.forget_entries.push(id);
                item.entries.remove(idx);
            } else {
                item.parts.remove(&key);
            }
            true
        }
        (Some((idx, id, _, _)), None) => {
            item.forget_entries.push(id);
            item.entries.remove(idx);
            true
        }
        (None, Some((key, _, _))) => {
            item.parts.remove(&key);
            true
        }
        (None, None) => false,
    }
}

impl super::Frame {
    pub(super) fn change(
        aether: &Aether,
        db: &Memory,
        scope: &Scope,
        book: &mut Book,
        clauses: &[Clause],
        has_non_control: bool,
        turn: i64,
        now: u64,
        selected: Option<&str>,
    ) -> Result<Self, String> {
        use Intent::*;
        let mut edited = BTreeSet::new();
        let mut reply = None;
        let mut focus = select::focus(book);
        let mut invalidation_checks: Vec<(i64, String, Option<String>, String, Option<Link>)> = Vec::new();
        for Clause { kind, text } in clauses {
            let kind = *kind;
            if !kind.is_control() || matches!(kind, OptIn | OptOut) {
                continue;
            }
            let candidates = select::targets(book, kind, text);
            let [index] = candidates.as_slice() else {
                return Err(select::ask(book, &candidates));
            };
            let index = *index;
            let item = &mut book.items[index];
            if item.title.is_empty() && matches!(kind, Cancel | Done | Wait | Pause | ForgetGoal | Mute | Unmute) {
                return Err("Eso es un recuerdo, no un objetivo abierto. ¿De qué trabajo hablamos?".into());
            }
            let label = select::label(item);
            let body = assistant::clean(text, 260);
            item.touched = now;
            let mut keep = true;
            let answer = match kind {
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
                    let old_wait = item.get("wait").and_then(|b| serde_json::from_str::<Link>(b).ok());
                    item.put("state", turn, now, if kind == Done { "done" } else { "cancelled" });
                    for slot in ["wait", "after", "condition", "offer", "notify"] { item.parts.remove(slot); }
                    if kind == Cancel {
                        invalidation_checks.push((
                            item.id,
                            item.title.clone(),
                            item.project.clone(),
                            format!("Objetivo cancelado: {label}"),
                            old_wait,
                        ));
                    }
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
                ForgetDecision => {
                    if !remove_last_decision(item, text) {
                        return Err("No identifiqué el recuerdo que quieres cambiar. ¿A qué dato te refieres?".into());
                    }
                    invalidation_checks.push((
                        item.id,
                        item.title.clone(),
                        item.project.clone(),
                        format!("Decisión retirada: {body}"),
                        None,
                    ));
                    let has_active_entries = item.entries.iter().any(|e| e.status == "active");
                    if item.title.is_empty() && item.parts.is_empty() && !has_active_entries {
                        keep = false;
                        item.forget = true;
                    }
                    Some("Retiré esa decisión de la memoria de trabajo; no borré el historial.".into())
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
                        _ => return Err("¿Qué agente o misión esperas? Indica su #etiqueta o selecciona un único agente en Radar. No enlacé ninguno.".into()),
                    }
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
        for (pid, ptitle, pproj, summary, old_wait) in invalidation_checks {
            super::conflicts::notify_decision_invalidation(
                aether,
                db,
                &scope.family,
                &scope.chat,
                pid,
                &ptitle,
                pproj.as_deref(),
                &summary,
                now,
                old_wait.as_ref(),
                now,
            );
        }
        if let Some(answer) = reply.filter(|_| !has_non_control) {
            return Ok(Frame::local(answer));
        }
        let mut frame = focus.map(|index| Frame::selected(&book.items[index], now)).unwrap_or_default();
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
