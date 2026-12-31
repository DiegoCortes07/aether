//! Evidence for a future check must come from the user's request, not a tool argument,
//! a promise the model already made, or a quoted task for the dispatched agent.
use crate::aether::{backlog::scan_quotes, context::work_state::fold};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FollowUp {
    pub(super) reply: bool,
    pub(super) ongoing: bool,
    pub(super) timer: bool,
}

impl FollowUp {
    pub(super) fn requested(text: &str) -> Self {
        let mut plain = String::new();
        scan_quotes(text, |_, c, outside| plain.push(if outside { c } else { ' ' }));
        let mut requested = Self::default();
        // One message can ask for an agent's reply AND a separate timed reminder.
        let plain = fold(&plain);
        let clauses = plain.split(['.', ';', '!', '?', '\n', ',', ':'])
            .flat_map(|s| s.split(" y ")).flat_map(|s| s.split(" and "));
        for clause in clauses {
            let words: Vec<_> = clause.split(|c: char| !c.is_alphanumeric() && c != '\'')
                .filter(|word| !word.is_empty()).collect();
            let has = |choices: &[&str]| words.iter().any(|word| choices.contains(word));
            if words.is_empty() || has(&["no", "sin", "nunca", "don't", "never", "not", "without"]) {
                continue;
            }
            let line = format!(" {} ", words.join(" "));
            let says = |phrases: &[&str]| phrases.iter().any(|s| line.contains(s));
            if says(&[" mantenme al tanto ", " mantenme informado ", " mantenme al dia ", " keep me posted ", " keep me updated "]) {
                requested.ongoing = true;
                requested.reply = true;
                continue;
            }
            let notify = has(&["avisame", "notificame", "informame"]) || says(&[" me avisas ", " let me know ", " notify me "]);
            let delay = says(&[" en un rato ", " mas tarde ", " later ", " a las "])
                || has(&["en", "in", "after", "within", "dentro", "espera", "wait"])
                    && has(&["min", "mins", "minuto", "minutos", "minute", "minutes", "hora", "horas", "hour", "hours"]);
            // A timed reminder is not also a request for a message on delivery or completion.
            if delay && (notify || has(&["mira", "revisa", "comprueba", "consulta", "dime", "recuerdame", "espera",
                "check", "remind", "wait"]) || says(&[" vuelve a revisar ", " vuelve a comprobar "])) {
                requested.timer = true;
            }
            // “Inform me” can mean right now. Look for the future event, not just the verb.
            let event = has(&["termine", "acabe", "finalice", "responda", "conteste", "falle", "llegue"])
                || says(&[" al terminar ", " al final ", " al acabar ", " en cuanto ", " de su respuesta ",
                    " que responde ", " que contesta ", " when done ", " when it finishes ",
                    " when the agent finishes ", " when it replies ", " once it ", " upon completion "]);
            requested.reply |= (event && (notify || has(&["dime", "cuentame"]) || says(&[" tell me "])))
                || matches!(line.trim(), "avisame" | "notificame" | "notify me")
                || says(&[
                    " avisame que dice ", " avisame si ",
                    " espera su respuesta ", " espera a que ", " espera al agente ", " quedate pendiente ",
                    " wait for the agent ", " wait for its reply ", " wait for a reply ",
                ]);
        }
        requested
    }
}

#[cfg(test)]
mod tests {
    use super::FollowUp;

    #[test]
    fn independent_reply_and_timer_requests_are_both_preserved() {
        for request in [
            "avísame qué dice el agente y revisa el despliegue en un minuto",
            "revisa el despliegue en una hora y avísame qué dice el agente",
        ] {
            let follow = FollowUp::requested(request);
            assert!(follow.reply && follow.timer && !follow.ongoing, "{request}");
        }
    }

    #[test]
    fn an_explicit_current_state_report_is_not_a_future_notification() {
        for request in [
            "Infórmame del estado actual del agente", "Avísame cómo va ahora",
            "Let me know the agent's current status", "Dime cuándo empezó",
        ] {
            let follow = FollowUp::requested(request);
            assert!(!follow.reply && !follow.timer && !follow.ongoing, "{request}");
        }
    }

    #[test]
    fn a_task_quote_a_veto_and_a_snapshot_are_not_follow_up_requests() {
        for request in [
            "Dile «avísame cuando termine»", "Lanza la misión sin avisarme. No esperes su respuesta.",
            "Lanza un agente para revisar las mediciones en cinco minutos", "¿Cómo va? Dime qué dice el agente.",
            "Dispatch a worker. Don't wait for the result.",
        ] {
            let follow = FollowUp::requested(request);
            assert!(!follow.timer && !follow.reply, "{request}");
        }
        let follow = FollowUp::requested("Lánzalo y avísame en cinco minutos");
        assert!(follow.timer && !follow.reply);
        let follow = FollowUp::requested("Dispatch it and let me know when it finishes");
        assert!(follow.reply && !follow.timer && !follow.ongoing);
    }
}
