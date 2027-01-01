//! Explicit chat follow-ups for one persisted mission comparison.
use crate::aether::dispatch::tools::Mission;
use crate::aether::protocol::Call;
use crate::aether::{Aether, ToolOutcome};
use crate::assistant::clean;
use crate::persistence::missions::MissionComparison;
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Followup<'a> {
    Choose(usize),
    DiscardOther,
    AskRefinement,
    Refine { side: usize, details: &'a str },
}

fn normalized(text: &str) -> String {
    crate::aether::dispatch::router::fold(text)
        .chars()
        .map(|ch| if ch.is_alphanumeric() || ch.is_whitespace() { ch } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
/// Accept a deliberately small, closed set of unambiguous typed follow-ups; ordinary chat and negations pass through.
fn parse(text: &str) -> Option<Followup<'_>> {
    // Questions are not decisions, even when their words match a recognized phrase.
    if text.contains('?') || text.contains('¿') {
        return None;
    }
    if let Some((prefix, details)) = text.split_once(':') {
        let side = match normalized(prefix).as_str() {
            "pide mejoras a a" => Some(0),
            "pide mejoras a b" => Some(1),
            _ => None,
        }?;
        let details = details.trim();
        return (!details.is_empty()).then_some(Followup::Refine { side, details });
    }

    Some(match normalized(text).as_str() {
        "elegir a" | "elige a" | "elijo a" | "prefiero a" | "quedate con a" | "quedate con el primero" |
        "quedate con la primera" | "prefiero el primero" | "prefiero la primera" | "me gusta mas el primero" |
        "me gusta mas la primera" => Followup::Choose(0),
        "elegir b" | "elige b" | "elijo b" | "prefiero b" | "quedate con b" | "quedate con el segundo" |
        "quedate con la segunda" | "prefiero el segundo" | "prefiero la segunda" | "me gusta mas el segundo" |
        "me gusta mas la segunda" | "me gusta mas el segundo quedate con ese" | "me gusta mas la segunda quedate con esa" => Followup::Choose(1),
        "descarta la otra" | "descartar la otra" => Followup::DiscardOther,
        "pedir mejoras" | "quiero pedir mejoras" | "solicitar mejoras" => Followup::AskRefinement,
        _ => return None,
    })
}

impl Aether {
    /// Handles only an explicitly typed, standalone follow-up scoped by the caller to one comparison.
    pub(in crate::aether) fn comparison_choice(&self, text: &str, pair: &MissionComparison) -> Option<String> {
        let followup = parse(text)?;
        let Some(memory) = self.assistant.memory() else {
            return Some("No puedo validar esta comparación ahora; consulta /missions y vuelve a abrir /compare.".into());
        };
        let saved = memory.mission_comparisons();
        if saved.iter().filter(|stored| *stored == pair).count() != 1 {
            return Some("No pude confirmar este par de misiones exacto y vigente; no propuse ninguna acción. Revisa /missions o vuelve a pedir /compare.".into());
        }

        let missions = match self.current_pair(pair) {
            Ok(missions) => missions,
            Err(why) => return Some(format!("{why} No propuse ninguna acción; revisa /missions o vuelve a pedir /compare.")),
        };

        match followup {
            Followup::Choose(side) => {
                if missions.iter().any(|m| m.merged.is_some()) {
                    return Some("Una candidata ya se integró. No propuse otra integración; si quieres, escribe «descarta la otra» para pedir su confirmación por separado.".into());
                }
                if missions.iter().any(|m| m.failed.is_some()) {
                    return Some("Una candidata falló; no voy a recomendar ni proponer su integración. Revisa /compare y la evidencia de /missions.".into());
                }
                if missions.iter().any(|m| m.settled.is_none()) {
                    return Some("Aún no hay resultado de ambas candidatas. Espera a que las dos terminen y vuelve a decir «Elegir A» o «Elegir B».".into());
                }
                self.mission_outcome(self.merge_mission(&Call { tool: super::mission::MERGE.into(), args: json!({"mission": pair.ids[side]}) }))
            }
            Followup::DiscardOther => {
                let merged: Vec<usize> = missions.iter().enumerate().filter_map(|(i, m)| m.merged.is_some().then_some(i)).collect();
                let [winner] = merged.as_slice() else {
                    return Some("Primero integra una candidata con su confirmación habitual; después puedes escribir «descarta la otra». No he descartado nada.".into());
                };
                let other = 1 - winner;
                if missions[other].discarded || missions[other].merged.is_some() {
                    return Some("La otra candidata ya no está disponible para descartar. No hice ningún cambio.".into());
                }
                self.mission_outcome(self.discard_mission(&Call { tool: super::mission::DISCARD.into(), args: json!({"mission": pair.ids[other]}) }))
            }
            Followup::AskRefinement => Some("¿A cuál candidata (A o B) quieres pedir mejoras y qué cambio concreto? Ejemplo: «Pide mejoras a B: agrega un estado vacío».".into()),
            Followup::Refine { side, details } => {
                let candidate = &missions[side];
                if candidate.discarded || candidate.merged.is_some() {
                    return Some("Esa candidata ya no está disponible para recibir mejoras. Revisa /compare y /missions; no envié ningún mensaje.".into());
                }
                let Some(host) = self.assistant.terminals() else {
                    return Some("No hay conexión con las terminales; no envié la petición de mejoras.".into());
                };
                let terminals = match host.list() {
                    Ok(terminals) => terminals,
                    Err(_) => return Some("No pude comprobar que el agente siga activo; no envié la petición de mejoras.".into()),
                };
                let is_live = terminals.iter().any(|terminal| terminal.id == candidate.hosted && terminal.alive && !self.assistant.internal_terminal(terminal));
                if !is_live {
                    return Some(format!("El agente de {} no está activo en esta sesión; no envié mejoras. Revisa /missions y /compare.", if side == 0 { "A" } else { "B" }));
                }
                let request = clean(details, 4_000);
                self.mission_outcome(self.message_agent_with(&Call {
                    tool: "message_agent".into(),
                    args: json!({"target": format!("t-{}", candidate.hosted), "text": request}),
                }, true))
            }
        }
    }

    fn current_pair(&self, pair: &MissionComparison) -> Result<[Mission; 2], String> {
        let live = self.missions.lock().unwrap();
        let mut candidates = Vec::with_capacity(2);
        for side in 0..2 {
            let mut found = live.iter().filter(|mission| mission.request.id == pair.ids[side]);
            let Some(mission) = found.next() else { return Err("Falta una de las dos misiones de esta comparación.".into()) };
            if found.next().is_some() { return Err("El id de una misión aparece más de una vez; la comparación es ambigua.".into()); }
            if mission.discarded || mission.request.plan.commit_base != pair.base
                || mission.request.launch.model.as_deref() != Some(pair.models[side].as_str()) {
                return Err("Las misiones actuales ya no coinciden con el par, los modelos o la base registrados.".into());
            }
            candidates.push(mission.clone());
        }
        if let (Some(a), Some(b)) = (&candidates[0].request.motive, &candidates[1].request.motive) {
            if a.objective != b.objective {
                return Err("Las dos misiones ya no comparten exactamente el objetivo registrado.".into());
            }
        }
        Ok([candidates.remove(0), candidates.remove(0)])
    }

    fn mission_outcome(&self, outcome: ToolOutcome) -> Option<String> {
        match outcome {
            ToolOutcome::Ask(question) => Some(question),
            ToolOutcome::Result(result) => Some(crate::aether::refusal::why(&result).unwrap_or(&result).to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_choice_recognizes_only_explicit_winner_and_confirmation_phrases() {
        assert_eq!(parse("Me gusta más el segundo, quédate con ese."), Some(Followup::Choose(1)));
        assert_eq!(parse("Elegir A"), Some(Followup::Choose(0)));
        assert_eq!(parse("quédate con la primera"), Some(Followup::Choose(0)));
        assert_eq!(parse("Elegir B"), Some(Followup::Choose(1)));
        assert_eq!(parse("descarta la otra"), Some(Followup::DiscardOther));
        assert_eq!(parse("Pedir mejoras"), Some(Followup::AskRefinement));
        assert_eq!(parse("¿Elegir B?"), None);
        assert_eq!(parse("Elegir B?"), None);
    }

    #[test]
    fn comparison_choice_keeps_refinement_text_exact_and_rejects_ambiguous_or_unrelated_chat() {
        assert_eq!(parse("Pide mejoras a B: agrega estado vacío"), Some(Followup::Refine { side: 1, details: "agrega estado vacío" }));
        for text in ["", "no me gusta más el segundo", "A podría ser mejor si...", "elige uno", "elige A o B", "Pide mejoras a B:"] {
            assert_eq!(parse(text), None, "{text:?} must not trigger a choice or write");
        }
    }
}
