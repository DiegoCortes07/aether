//! Local, deliberately narrow Spanish commands. Match normalized words, never reconstruct
//! the assignment from normalized text: accents, casing and literal identifiers matter.
use super::router::fold;

pub(super) struct Request<'a> {
    pub task: &'a str,
    pub models: Option<[String; 2]>,
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ".;,:!".contains(c))
}

/// Keep the same task on both sides. Two agents doing separate jobs are not a comparison.
pub(super) fn request(text: &str) -> Option<Request<'_>> {
    let text = trim(text);
    // A model id itself may contain dots (e.g. gpt-6.2-astra).
    let (text, models) = text.rmatch_indices(['.', ';', '\n', ',']).find_map(|(i, _)| {
        both(&text[i + 1..]).map(|models| (trim(&text[..i]), Some(models)))
    }).unwrap_or((text, None));
    let tokens: Vec<_> = text.split_whitespace().collect();
    let words: Vec<_> = tokens.iter().map(|w| fold(trim(w))).collect();
    let i = words.windows(2).position(|w| matches!(w[0].as_str(), "dos" | "2") && w[1] == "agentes")?;
    let verb = i.checked_sub(1)?;
    if !matches!(words[verb].as_str(), "manda" | "mandame" | "mandar" | "envia" | "enviame" | "enviar" | "lanza" | "lanzar" | "pon" | "usa" | "despacha" | "compara" | "trabajen" | "quiero") {
        return None;
    }
    let starts: Vec<_> = text.char_indices().filter_map(|(j, ch)| {
        (!ch.is_whitespace() && (j == 0 || text[..j].ends_with(char::is_whitespace))).then_some(j)
    }).collect();
    let at = |j: usize| starts[j];
    let prefix = trim(&text[..at(verb)]);
    let before = fold(prefix);
    if text.contains(['?', '¿', '"', '«', '»', '`']) ||
        before.split_whitespace().any(|w| matches!(trim(w), "no" | "nunca" | "como" | "podria" | "ejemplo" | "si" | "explica")) {
        return None;
    }
    let after = words[i + 2..].join(" ");
    if after.contains("no comp") || after.contains("por separado") { return None; }
    let competing = ["quien lo hace mejor", "quien lo hace mas", "cual lo hace mejor", "quien gana",
        "cual queda mejor", "cual es mejor", "comparar", "compara", "misma tarea", "mismo encargo",
        "compitan", "competir", "dos propuestas"];
    if words[verb] != "compara" && !competing.iter().any(|p| after.contains(p)) { return None; }
    let task = if !matches!(before.as_str(), "" | "quiero" | "por favor" | "puedes" | "quiero que") {
        prefix
    } else {
        // Also accept the reverse order, with a task introduced by a colon or a trailing comparison clause.
        let rest = text.get(at(i + 1) + tokens[i + 1].len()..)?.trim();
        if let Some((_, task)) = rest.split_once(':') {
            trim(task)
        } else {
            let end = (i + 2..words.len()).find(|&j| {
                let clause = words[j..words.len().min(j + 4)].join(" ");
                ["para ver quien", "para ver cual", "y compara", "para comparar", "y que compitan"]
                    .iter().any(|s| clause.starts_with(s))
            }).map_or(text.len(), at);
            let task = trim(&text[at(i + 1) + tokens[i + 1].len()..end]);
            task.strip_prefix("a ").unwrap_or(task)
        }
    };
    let task = task.strip_prefix("quiero hacer ").or_else(|| task.strip_prefix("Quiero hacer ")).unwrap_or(task);
    Some(Request { task, models })
}

fn both(text: &str) -> Option<[String; 2]> {
    let words: Vec<_> = trim(text).split_whitespace().collect();
    match words.as_slice() {
        [verb, a, and, b] if matches!(fold(verb).as_str(), "usa" | "utiliza" | "prefiero" | "con")
            && fold(and) == "y" => Some([a.to_string(), b.to_string()]),
        _ => None,
    }
}

pub(super) fn change(text: &str, mut models: [String; 2]) -> Option<[String; 2]> {
    if let Some(both) = both(text) { return Some(both); }
    let text = fold(trim(text));
    let rest = text.strip_prefix("cambia ")?.trim_start();
    let rest = rest.strip_prefix("el ").or_else(|| rest.strip_prefix("la ")).unwrap_or(rest);
    let (side, model) = rest.split_once(" por ").or_else(|| rest.split_once(" a "))?;
    let index = match side.trim() {
        "a" | "modelo a" | "agente a" | "primero" | "primera" | "primer modelo" | "1" => 0,
        "b" | "modelo b" | "agente b" | "segundo" | "segunda" | "segundo modelo" | "2" => 1,
        _ => return None,
    };
    models[index] = model.trim().to_owned();
    Some(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_natural_separates_the_directive_from_the_real_brief() {
        for (message, expected) in [
            ("Diseña el INICIO. Manda 2 agentes para ver quién lo hace mejor", "Diseña el INICIO"),
            ("Lanza dos agentes a diseñar la página y compara sus resultados", "diseñar la página"),
            ("Pon 2 agentes en la misma tarea: rediseña mi menú", "rediseña mi menú"),
        ] {
            assert_eq!(request(message).unwrap().task, expected);
        }
        let explicit = request("Diseña X. Manda dos agentes para comparar. Usa opus y gpt-6.2-astra").unwrap();
        assert_eq!(explicit.models.unwrap(), ["opus", "gpt-6.2-astra"]);
        for other in ["No mandes 2 agentes para comparar", "No, manda dos agentes para comparar",
            "¿Cómo hago para mandar dos agentes a competir?", "Manda dos agentes, uno a probar y otro a documentar",
            "Dame ejemplos de cómo enviar 2 agentes para ver quién gana"] {
            assert!(request(other).is_none(), "{other}");
        }
    }
}
