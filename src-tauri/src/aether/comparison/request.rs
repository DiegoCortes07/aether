//! Local, deliberately narrow Spanish commands. Match normalized words, never reconstruct
//! the assignment from normalized text: accents, casing and literal identifiers matter.
use super::router::fold;

pub(super) struct Request {
    pub task: String,
    pub models: Option<[String; 2]>,
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ".;,:!".contains(c))
}

/// Match an actual direction to two agents, not a discussion of how that
/// direction would work. Preserve user criteria that follow the orchestration.
pub(super) fn request(text: &str) -> Option<Request> {
    let text = trim(text);
    if !text.split_whitespace().any(|w| trim(w).eq_ignore_ascii_case("agentes")) { return None; }
    if text.contains(['?', '¿', '«', '»', '`']) { return None; }

    // Only consider a trailing clause as a model choice. Decimal points in
    // model ids (e.g. gpt-6.2-astra) aren't statement boundaries.
    let (text, models) = text.rmatch_indices(['.', ';', '\n', ','])
        .filter(|(i, _)| text[*i + 1..].starts_with(char::is_whitespace))
        .take(1).find_map(|(i, _)| both(&text[i + 1..]).map(|m| (trim(&text[..i]), Some(m))))
        .unwrap_or((text, None));
    let starts: Vec<_> = text.char_indices().filter_map(|(j, ch)| {
        (!ch.is_whitespace() && (j == 0 || text[..j].ends_with(char::is_whitespace))).then_some(j)
    }).collect();
    let words: Vec<_> = text.split_whitespace().map(|w| fold(trim(w))).collect();
    let i = words.windows(2).position(|w| matches!(w[0].as_str(), "dos" | "2") && w[1] == "agentes")?;
    let mut verb = i.checked_sub(1)?;
    if matches!(words[verb].as_str(), "a" | "que") { verb = verb.checked_sub(1)?; }
    if !matches!(words[verb].as_str(), "manda" | "mandame" | "mandar" | "envia" | "enviame" | "enviar" |
        "lanza" | "lanzar" | "pon" | "usa" | "despacha" | "compara" | "quiero") {
        return None;
    }

    let prefix = trim(&text[..starts[verb]]);
    let before = fold(prefix);
    if prefix.matches('"').count() % 2 != 0 || before.split_whitespace().any(|w|
        matches!(trim(w), "no" | "nunca" | "como" | "podria" | "ejemplo" | "si" | "explica")) {
        return None;
    }
    let after = words[i + 2..].join(" ");
    if after.contains("no comp") || after.contains("por separado") { return None; }
    let competing = ["quien lo hace mejor", "cual lo hace mejor", "quien gana", "cual gana", "cual queda mejor",
        "cual es mejor", "comparar", "compara", "misma tarea", "mismo encargo", "compitan", "competir", "dos propuestas"];
    if words[verb] != "compara" && !competing.iter().any(|p| after.contains(p)) { return None; }

    let agent = text[starts[i + 1]..].split_whitespace().next()?;
    let start = starts[i + 1] + agent.trim_end_matches(['.', ';', ':', ',', '!']).len();
    let rest = &text[start..];
    let (brief, directive) = if !matches!(before.as_str(), "" | "quiero" | "por favor" | "puedes" | "quiero que") {
        (prefix, rest)
    } else if let Some((_, brief)) = rest.split_once(':') {
        (trim(brief), "")
    } else {
        // Reverse order: "Lanza dos agentes a diseñar X y compara los resultados".
        let end = (i + 2..words.len()).find(|&j| {
            let clause = words[j..words.len().min(j + 4)].join(" ");
            ["para ver quien", "para ver cual", "y compara", "para comparar", "y que compitan"]
                .iter().any(|s| clause.starts_with(s))
        }).map_or(text.len(), |j| starts[j]);
        let brief = trim(&text[start..end]);
        (brief.strip_prefix("a ").unwrap_or(brief), &text[end..])
    };
    let mut task = brief.strip_prefix("quiero hacer ").or_else(|| brief.strip_prefix("Quiero hacer "))
        .unwrap_or(brief).to_owned();
    if let Some((i, _)) = directive.match_indices(['.', ';', '\n', '|']).find(|(j, _)|
        directive[*j..].starts_with(['\n', '|']) || directive[*j + 1..].starts_with(char::is_whitespace)) {
        let suffix = &directive[i..];
        if suffix.starts_with('|') { task.push(' '); }
        task.push_str(suffix);
    }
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
        let precise = request("Diseña X. Manda 2 agentes para comparar. Conserva el logo | Funciona en móvil").unwrap();
        assert_eq!(precise.task, "Diseña X. Conserva el logo | Funciona en móvil");
        let reverse = request("Quiero que dos agentes compitan en la misma tarea: diseñar el inicio").unwrap();
        assert_eq!(reverse.task, "diseñar el inicio");
        let explicit = request("Diseña X. Manda dos agentes para comparar. Usa opus y gpt-6.2-astra").unwrap();
        assert_eq!(explicit.models.unwrap(), ["opus", "gpt-6.2-astra"]);
        for other in ["No mandes 2 agentes para comparar", "No, manda dos agentes para comparar",
            "¿Cómo hago para mandar dos agentes a competir?", "Manda dos agentes, uno a probar y otro a documentar",
            "Dame ejemplos de cómo enviar 2 agentes para ver quién gana"] {
            assert!(request(other).is_none(), "{other}");
        }
    }
}
