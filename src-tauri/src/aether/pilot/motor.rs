//! Which model looks at the screen. It is chosen apart from the chat's: here what counts is to see well and to answer at once.
use super::*;
use crate::assistant::native_api::driver::ApiBrain;
use super::plan::PlanBrain;
use crate::assistant::{registry, vision};
use aether_desktop::driver::Brain;

struct Motor { alias: &'static str, engine: &'static str, model: &'static str, effort: Option<&'static str>, about: &'static str }

/// In the order `auto` tries them: the first direct API that has a key, which is what answers fast enough. The programs of a
/// subscription (`plan`) are used when the user chooses them, never by surprise.
const MOTORS: &[Motor] = &[
    Motor { alias: "haiku", engine: "anthropic-api", model: "claude-haiku-5-5", effort: None, about: "el más rápido, muy barato" },
    // Without thinking it misses the row of a button and never notices (seen live).
    Motor { alias: "flash", engine: "deepseek", model: "deepseek-flash", effort: Some("low"), about: "rápido y el más barato" },
    Motor { alias: "terra", engine: "openai-api", model: "gpt-6.1-terra", effort: Some("low"), about: "el modelo de Skydive" },
    Motor { alias: "gemini", engine: "gemini", model: "gemini-helium", effort: None, about: "rápido" },
    Motor { alias: "sonnet", engine: "anthropic-api", model: "claude-sonnet-5-6", effort: Some("low"), about: "más capaz, más lento" },
    Motor { alias: "sol", engine: "openai-api", model: "gpt-6.2-sol", effort: Some("low"), about: "más capaz, más lento" },
    Motor { alias: "opus", engine: "anthropic-api", model: "claude-opus-5-6", effort: Some("low"), about: "el más capaz y el más lento" },
    Motor { alias: "neon", engine: "agy", model: "gemini-4-neon-high", effort: None, about: "tu plan de Antigravity, sin clave" },
    Motor { alias: "go", engine: "opencode", model: "opencode-go/deepseek-v4.1-flash", effort: None, about: "tu plan de OpenCode Go, sin clave; lento" },
];
/// What `/computer motor` takes, for its selector: the alias, the engine, the model and what is said of it.
pub(crate) fn motors() -> impl Iterator<Item = (&'static str, &'static str, &'static str, &'static str)> {
    MOTORS.iter().map(|m| (m.alias, m.engine, m.model, m.about))
}
/// Whether the engine is a program of a subscription and not a direct API.
fn plan(engine: &str) -> bool { matches!(engine, "agy" | "claude" | "openai" | "opencode") }
const AUTO: &str = "auto";
const NONE: &str = "no hay un modelo con visión listo: guarda una clave (/key) de Anthropic, DeepSeek, OpenAI o Gemini, usa tu plan con /computer motor neon (Antigravity) o go (OpenCode), o conecta un agente con /computer connect";

/// `model` of `engine` as a brain, when it can start: with its key, or with the program of its subscription installed.
pub(super) fn brain(assistant: &crate::assistant::Assistant, engine: &str, model: &str, effort: Option<&str>) -> Result<Arc<dyn Brain>, String> {
    let absent = || format!("«{engine}» no está disponible");
    let provider = assistant.wired_provider(engine).ok_or_else(absent)?;
    if let Some(runner) = provider.native_runner() {
        provider.readiness()?;
        return Ok(Arc::new(ApiBrain::new(runner, model, effort)));
    }
    let id = registry::get(engine).ok_or_else(absent)?.id;
    let provider = provider.with_model(model).filter(|p| p.takes_images()).ok_or_else(|| format!("«{engine}» no puede mirar la pantalla con {model}"))?;
    provider.readiness()?;
    Ok(Arc::new(PlanBrain::new(id, provider)))
}

/// The brain of an alias, for a live run.
#[cfg(test)]
pub(super) fn named(assistant: &crate::assistant::Assistant, alias: &str) -> Result<Arc<dyn Brain>, String> {
    let m = MOTORS.iter().find(|m| m.alias == alias).ok_or_else(|| format!("no existe {alias}"))?;
    brain(assistant, m.engine, m.model, m.effort)
}

impl Aether {
    fn motor_brain(&self, engine: &str, model: &str, effort: Option<&str>) -> Result<Arc<dyn Brain>, String> { brain(&self.assistant, engine, model, effort) }

    /// The chosen model, or the first of the list that is ready.
    pub(super) fn pilot_brain(&self) -> Result<Arc<dyn Brain>, String> {
        #[cfg(test)]
        if let Some(brain) = lock(&self.pilot.brain).clone() { return Ok(brain); }
        let saved = self.assistant.memory().and_then(|m| m.desktop_motor()).filter(|m| m != AUTO);
        match saved {
            Some(saved) => match MOTORS.iter().find(|m| m.alias == saved) {
                Some(m) => self.motor_brain(m.engine, m.model, m.effort),
                None => saved.split_once('/').ok_or_else(|| NONE.to_owned()).and_then(|(engine, model)| self.motor_brain(engine, model, None)),
            },
            None => MOTORS.iter().filter(|m| !plan(m.engine)).find_map(|m| self.motor_brain(m.engine, m.model, m.effort).ok()).ok_or_else(|| NONE.to_owned()),
        }
    }

    /// `/computer motor [alias|motor/modelo|auto]`.
    pub(super) fn pilot_motor(&self, choice: &str) -> String {
        let saved = self.assistant.memory().and_then(|m| m.desktop_motor()).unwrap_or_else(|| AUTO.into());
        if choice.is_empty() {
            let now = self.pilot_brain().map_or_else(|why| why, |b| b.name());
            let mut lines = vec![format!("Ahora: {now}{}", if saved == AUTO { " (automático)" } else { "" })];
            for m in MOTORS {
                let state = match self.motor_brain(m.engine, m.model, m.effort) { Ok(_) => "listo", Err(_) if plan(m.engine) => "no está", Err(_) => "sin clave" };
                lines.push(format!("{:<8}{:<33}{:<11}{}", m.alias, m.model, state, m.about));
            }
            lines.push("Cámbialo con /computer motor <alias>, <motor>/<modelo> o auto.".into());
            return lines.join("\n");
        }
        let (engine, model) = match (choice, MOTORS.iter().find(|m| m.alias == choice)) {
            (AUTO, _) => ("", ""),
            (_, Some(m)) => (m.engine, m.model),
            // A model of OpenCode Go names its own provider first.
            _ if choice.starts_with("opencode-go/") && crate::assistant::valid_model(choice) => ("opencode", choice),
            _ => match choice.split_once('/') {
                Some((engine, model)) if registry::get(engine).is_some() && crate::assistant::valid_model(model) => (engine, model),
                _ => return "No conozco ese modelo. Míralos con /computer motor.".into(),
            },
        };
        if choice != AUTO {
            if vision::sight(engine, model) == vision::Sight::No { return format!("{model} no ve imágenes: elige otro."); }
            if self.assistant.wired_provider(engine).is_none() { return format!("«{engine}» no está disponible aquí: elige otro, o conéctalo con /computer connect."); }
        }
        let Some(memory) = self.assistant.memory() else { return "La memoria local no está disponible.".into() };
        let saved = if choice.starts_with("opencode-go/") { format!("{engine}/{model}") } else { choice.to_owned() };
        if let Err(why) = memory.set_desktop_motor(&saved, crate::collector::now_ms()) { return format!("No pude guardarlo: {why}"); }
        let later = if self.pilot.live().is_some() { " Vale desde la próxima vez que abras el control." } else { "" };
        match self.pilot_brain() {
            Ok(brain) => format!("El escritorio usará {}.{later}", brain.name()),
            Err(why) => format!("Guardado, pero {why}."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motor_of_the_list_can_see_and_belongs_to_a_known_engine() {
        for m in MOTORS {
            assert!(registry::get(m.engine).is_some(), "{}", m.alias);
            assert_ne!(vision::sight(m.engine, m.model), vision::Sight::No, "{}", m.alias);
        }
    }
}
