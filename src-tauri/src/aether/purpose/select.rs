//! Select from a bounded, already-authorized book. No stemming of identifiers,
//! no matching on raw history, and no "most recent wins" tie-break for actions.
use super::{Book, Purpose, language::{self, Intent}, fold};
use std::collections::BTreeSet;

pub(super) fn closed(item: &Purpose) -> bool {
    matches!(item.status.as_str(), "completed" | "abandoned" | "superseded" | "lifted")
        || matches!(item.get("state"), Some("done" | "cancelled"))
}

pub(super) fn paused(item: &Purpose, now: u64) -> bool {
    if item.status == "paused" {
        return item.wake_at.or_else(|| item.get("after").and_then(|s| s.parse::<u64>().ok())).is_none_or(|ts| ts > now);
    }
    match item.get("state") {
        Some("paused") => true,
        Some("tomorrow") => item.get("after").and_then(|s| s.parse::<u64>().ok()).is_none_or(|ts| ts > now),
        _ => false,
    }
}

pub(super) fn declaration(slot: &str) -> bool {
    matches!(slot.split(':').next(), Some("decision" | "preference" | "constraint"))
}

pub(super) fn terms(text: &str) -> BTreeSet<String> {
    let mut keys = language::terms(text);
    keys.retain(|s| !matches!(s.as_str(),
        "del" | "las" | "los" | "mis" | "datos" | "por" | "cual" | "aqui" | "habiamos" | "hecho" | "puedo"
        | "hola" | "dias" | "buenos" | "buenas" | "tardes" | "noches" | "ver" | "haciendo" | "nuevo" | "nueva"
        | "cancela" | "terminado" | "olvidar" | "acerca" | "cosas" | "sentido" | "entre" | "todos" | "algo"
        | "todas" | "sacaste" | "informacion" | "esas" | "habia" | "piensas" | "avises" | "vuelvas" | "avisar"
        | "mismo" | "posteriormente" | "hacerlo" | "nosotros" | "cierto" | "corrige" | "cierta"
        | "tienes" | "conmigo" | "pedi" | "todavia" | "terminamos" | "donde" | "ibamos" | "recuerdas"
        | "proyecto" | "agente" | "sesion" | "proyectos" | "cambiado" | "cambie" | "opinion" | "prefiero"
        | "tema" | "falta" | "hacer" | "sigue" | "siguiente" | "paso" | "avanzar" | "esta" | "funcionando"
        | "otra" | "otro" | "saber" | "estar" | "tiene" | "nada" | "luego" | "centremonos" | "enfoquemonos"));
    keys
}

/// A title match beats incidental overlap with details; notes and next steps
/// can still retrieve a decision without knowing the goal's exact title.
fn score(item: &Purpose, query: &BTreeSet<String>) -> usize {
    let hits = |s: &str| terms(s).intersection(query).count();
    let title = hits(&item.title);
    let part_facts = item.parts.iter().filter(|(k, _)| declaration(k) || matches!(k.as_str(), "block" | "next" | "progress" | "correction"))
        .map(|(_, p)| hits(&p.body)).max().unwrap_or_default();
    let entry_facts = item.entries.iter().filter(|e| e.status == "active")
        .map(|e| hits(&e.summary).max(e.rationale.as_deref().map_or(0, hits)))
        .max().unwrap_or_default();
    8 * title + part_facts.max(entry_facts).min(7)
}

fn most_relevant(items: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
    let (mut best, mut result) = (0, Vec::new());
    for (index, relevance) in items.filter(|(_, score)| *score != 0) {
        if relevance > best { best = relevance; result.clear(); }
        if relevance == best { result.push(index); }
    }
    result
}

pub(super) fn matches(book: &Book, text: &str, include_closed: bool) -> Vec<usize> {
    let keys = terms(text);
    if keys.is_empty() { return Vec::new(); }
    most_relevant(book.items.iter().enumerate().filter(|(_, p)| !p.forget && (include_closed || !closed(p)))
        .map(|(i, p)| (i, score(p, &keys))))
}

pub(super) fn pending(book: &Book) -> Vec<usize> {
    book.items.iter().enumerate().filter(|(_, p)| !p.forget && !closed(p) && !p.title.is_empty())
        .map(|(i, _)| i).collect()
}

pub(super) fn focus(book: &Book) -> Option<usize> {
    book.items.iter().position(|p| Some(p.id) == book.focus && !p.forget && !closed(p))
}

/// True only for a message whose substance is a reference, not a fresh topic.
pub(super) fn followup(text: &str) -> bool {
    let q = fold(text);
    let short = q.trim_matches(|c: char| !c.is_alphanumeric());
    ["que sigue", "y ahora", "y entonces", "como seguimos", "continuamos", "que falta", "por donde sigo",
     "cual es el siguiente paso", "que hacemos ahora", "que hago ahora", "cual era el bloqueo", "y el agente",
     "que paso con eso", "y eso", "what next", "what's next"].contains(&short)
}

/// A reference can only move a goal when it identifies exactly one. Do not
/// silently cancel the focused goal if the user actually named an unknown one.
pub(super) fn targets(book: &Book, kind: Intent, text: &str) -> Vec<usize> {
    use Intent::*;
    let include_closed = matches!(kind, Source | Recall | ForgetGoal | ForgetDecision);
    let q = fold(text);
    let explicit = match kind {
        ForgetGoal | Cancel | Pause | Done | Mute | Unmute | ForgetDecision | Correct => {
            ["objetivo de ", "decision de ", "sobre ", "con ", "volvemos a ", "pausa la ", "pausa el "]
                .iter().find_map(|cue| q.split_once(*cue).map(|(_, detail)| detail))
        }
        Resume => Some(q.as_str()),
        _ => None,
    };
    if let Some(named) = explicit.filter(|s| !terms(s).is_empty()) {
        return matches(book, named, include_closed);
    }
    let by_name = matches(book, text, include_closed);
    if !by_name.is_empty() { return by_name; }
    if let Some(i) = focus(book) { return vec![i]; }
    if matches!(kind, Cancel | Done | ForgetGoal | ForgetDecision | Correct | ProjectOnly) {
        return vec![];
    }
    if matches!(kind, Resume | Pause | Wait | Mute | Unmute) {
        return pending(book);
    }
    book.items.iter().enumerate().filter(|(_, p)| !p.forget && !closed(p)).map(|(i, _)| i).collect()
}

pub(super) fn label(item: &Purpose) -> String {
    let subject = if item.title.is_empty() {
        item.entries.iter().filter(|e| e.status == "active").max_by_key(|e| (e.updated_at, e.id))
            .map(|e| e.summary.as_str())
            .or_else(|| item.parts.iter().filter(|(k, _)| declaration(k)).max_by_key(|(_, part)| part.turn)
                .map(|(_, part)| part.body.as_str()))
            .unwrap_or("recuerdo")
    } else { &item.title };
    crate::assistant::clean(subject, 132)
}

pub(super) fn ask(book: &Book, indexes: &[usize]) -> String {
    if indexes.is_empty() { return "¿A qué objetivo o decisión te refieres? No cambié nada.".into(); }
    let names = indexes.iter().take(4).map(|&i| format!("«{}»", label(&book.items[i]))).collect::<Vec<_>>();
    format!("¿A cuál te refieres: {}? No cambié nada.", names.join(" o "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Scope;

    #[test]
    fn a_specific_name_wins_but_a_shared_topic_never_breaks_a_tie_by_recency() {
        let scope = Scope { family: "tui".into(), chat: "tui".into(), project: None, overview: true };
        let mut book = Book { items: vec![
            Purpose::new(&scope, 2, 2, "Configurar la VM de pruebas".into()),
            Purpose::new(&scope, 1, 1, "Configurar la máquina virtual de producción".into()),
        ], focus: Some(2), more: false };
        assert_eq!(targets(&book, Intent::Resume, "Volvamos a la VM"), [0, 1]);
        assert_eq!(targets(&book, Intent::ForgetGoal, "Olvida el objetivo de producción"), [1]);
        assert!(targets(&book, Intent::Cancel, "Cancela el objetivo de los diseños").is_empty());
        book.items[0].put("state", 3, 4, "done");
        assert_eq!(pending(&book), [1]);
        assert_eq!(targets(&book, Intent::Resume, "Volvamos a la VM"), [1]);
        assert_eq!(matches(&book, "producción", true), [1]);
    }
}
