//! Standalone chat requests to switch Aether's chat or web-search provider.
//! Reports the current local state and exact command without silently changing settings.
use super::investigation_intent::fold as fold_ascii;
use super::Aether;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Chat(Option<&'static str>),
    Web(Option<&'static str>),
}

const PHRASES: &[&str] = &[
    "cambiar el proveedor", "cambia el proveedor", "cambio el proveedor",
    "cambiar de proveedor", "cambia de proveedor", "cambio de proveedor",
    "cambiar a otro proveedor", "cambia a otro proveedor",
    "usar otro proveedor", "usa otro proveedor",
    "cambiar proveedor", "cambia proveedor",
    "cambiar el motor", "cambia el motor", "cambio el motor",
    "cambiar de motor", "cambia de motor", "cambio de motor",
    "cambiar a otro motor", "cambia a otro motor",
    "cambiar motor", "cambia motor",
    "switch the provider", "change the provider", "switch provider", "change provider",
    "switch the engine", "change the engine", "switch engine", "change engine",
];

fn words(text: &str) -> String {
    fold_ascii(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_phrase<'a>(text: &'a str, phrase: &str) -> Option<(&'a str, &'a str)> {
    text.match_indices(phrase).find_map(|(start, _)| {
        let end = start + phrase.len();
        let left_ok = start == 0 || text.as_bytes()[start - 1] == b' ';
        let right_ok = end == text.len() || text.as_bytes()[end] == b' ';
        (left_ok && right_ok).then(|| (text[..start].trim(), text[end..].trim()))
    })
}

fn allowed_lead_in(before: &str, phrase: &str) -> bool {
    if before.is_empty() { return true; }
    let tokens: Vec<_> = before.split_whitespace().collect();
    if tokens.len() > 8 { return false; }
    let noun_form = phrase.starts_with("cambio ");
    if noun_form && !tokens.iter().any(|w| matches!(*w, "como" | "quiero" | "necesito" | "hacer" | "un")) {
        return false;
    }
    tokens.iter().all(|w| matches!(*w,
        "hola" | "oye" | "hey" | "hi" | "hello" | "aether" | "ahora" | "mejor" | "bueno"
        | "ok" | "vale" | "listo" | "gracias" | "entonces" | "pues" | "por" | "favor" | "porfa"
        | "plis" | "please" | "quiero" | "quisiera" | "queria" | "necesito" | "deseo"
        | "prefiero" | "voy" | "vamos" | "a" | "me" | "gustaria" | "puedo" | "podemos"
        | "puedes" | "podrias" | "podes" | "como" | "donde" | "cual" | "es" | "el" | "comando"
        | "para" | "hacer" | "un" | "i" | "want" | "need" | "would" | "like" | "to" | "can"
        | "could" | "we" | "you" | "how" | "do" | "now"
    ))
}

fn strip_tail_fillers(mut text: &str) -> &str {
    loop {
        let next = [" por favor", " porfa", " plis", " please", " ahora", " now", " aether"]
            .iter()
            .find_map(|suffix| text.strip_suffix(suffix))
            .map(str::trim_end)
            .or_else(|| {
                matches!(text, "por favor" | "porfa" | "plis" | "please" | "ahora" | "now" | "aether").then_some("")
            });
        match next {
            Some(trimmed) => text = trimmed,
            None => return text,
        }
    }
}

fn resolve_chat_engine(raw: &str) -> Option<&'static str> {
    match raw {
        "auto" | "automatico" => Some("auto"),
        "claude" | "claude code" => Some("claude"),
        "openai" | "codex" | "codex cli" => Some("openai"),
        "deepseek" => Some("deepseek"),
        "agy" | "antigravity" => Some("agy"),
        "opencode" | "open code" => Some("opencode"),
        "anthropic api" | "anthropic" => Some("anthropic-api"),
        "openai api" => Some("openai-api"),
        "local" | "ollama" => Some("local"),
        "openrouter" | "open router" => Some("openrouter"),
        "groq" => Some("groq"),
        "kimi" | "moonshot" => Some("kimi"),
        "zai" | "z ai" => Some("zai"),
        "gemini" => Some("gemini"),
        _ => None,
    }
}

fn parse_web_target(rest: &str) -> Option<Option<&'static str>> {
    if rest.is_empty() { return Some(None); }
    let value = ["a ", "al ", "por ", "con ", "to "]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix))
        .unwrap_or(rest);
    match value {
        "auto" | "automatico" => Some(Some("auto")),
        "exa" => Some(Some("exa")),
        "tavily" => Some(Some("tavily")),
        _ => None,
    }
}

fn parse_after(after: &str) -> Option<Target> {
    let after = strip_tail_fillers(after.trim());
    if after.is_empty() { return Some(Target::Chat(None)); }
    if after.split_whitespace().count() > 6 { return None; }
    for web_cue in [
        "de busqueda web", "de busqueda en internet", "para busqueda web",
        "para buscar en internet", "de busqueda", "de internet", "web", "for web search",
    ] {
        if after == web_cue {
            return Some(Target::Web(None));
        }
        if let Some(rest) = after.strip_prefix(web_cue).and_then(|r| r.strip_prefix(' ')) {
            return parse_web_target(rest.trim()).map(Target::Web);
        }
    }
    let after = ["del chat", "de chat", "de aether", "del asistente", "de este chat", "del modelo", "of the chat", "for chat"]
        .iter()
        .find_map(|scope| {
            if after == *scope { Some("") }
            else { after.strip_prefix(scope).and_then(|r| r.strip_prefix(' ')).map(str::trim) }
        })
        .unwrap_or(after);
    if after.is_empty() { return Some(Target::Chat(None)); }
    let target = ["a ", "al ", "por ", "con ", "to "]
        .iter()
        .find_map(|prefix| after.strip_prefix(prefix))?;
    resolve_chat_engine(target.trim()).map(|id| Target::Chat(Some(id)))
}

pub(super) fn detect(user: &str) -> Option<Target> {
    let trimmed = user.trim();
    if trimmed.is_empty() || trimmed.len() > 200 || trimmed.contains(['\n', '\r'])
        || trimmed.contains("https://") || trimmed.contains("http://")
    {
        return None;
    }
    let text = words(trimmed);
    let (phrase, before, after) = PHRASES.iter().find_map(|&phrase| {
        split_phrase(&text, phrase).map(|(before, after)| (phrase, before, after))
    })?;
    if !allowed_lead_in(before, phrase) { return None; }
    parse_after(after)
}

impl Aether {
    pub(super) fn provider_switch_chat(&self, user: &str) -> Option<String> {
        let target = detect(user)?;
        self.clear_web_turn_offer("Solicitud de cambio de proveedor: no se realizó búsqueda web.");
        let info = self.assistant.engine_info();
        let model = self.chat_model_override(info.effective)
            .unwrap_or_else(|| self.assistant.engine_model(info.effective));
        let current = if info.engine == "auto" {
            if model.is_empty() { format!("auto (responde: {})", info.effective) }
            else { format!("auto (responde: {}, modelo: {model})", info.effective) }
        } else if model.is_empty() {
            info.engine.clone()
        } else {
            format!("{} (modelo: {model})", info.engine)
        };
        let engines = crate::assistant::registry::IDS.join(", ");
        let reply = match target {
            Target::Chat(None) => format!(
                "Proveedor actual del chat: {current}.\n\n\
                 Para cambiar el proveedor del chat, escribe `/provider` para abrir el selector o `/provider <motor>` \
                 (disponibles: {engines}), y `/model` para elegir el modelo.\n\n\
                 Si lo que quieres cambiar es el proveedor de búsqueda web, usa `/web proveedor auto|exa|tavily`."
            ),
            Target::Chat(Some(id)) => format!(
                "Proveedor actual del chat: {current}.\n\n\
                 Para cambiar a `{id}`, escribe `/provider {id}` (o abre `/provider` para elegirlo en el selector) \
                 y luego `/model` si quieres seleccionar su modelo. El cambio se aplica desde el próximo turno."
            ),
            Target::Web(None) => format!(
                "Estado actual de búsqueda web: {}.\n\n\
                 Para cambiar el proveedor de búsqueda web, escribe `/web proveedor auto`, `/web proveedor exa` o `/web proveedor tavily`.\n\n\
                 Si lo que quieres cambiar es el motor del chat (actual: {current}), usa `/provider`.",
                crate::web_research::settings::status(),
            ),
            Target::Web(Some(web_id)) => format!(
                "Estado actual de búsqueda web: {}.\n\n\
                 Para cambiar el proveedor de búsqueda web a `{web_id}`, escribe `/web proveedor {web_id}`.",
                crate::web_research::settings::status(),
            ),
        };
        Some(reply)
    }
}
