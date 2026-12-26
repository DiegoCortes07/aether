//! What a list of pending steps may hold.
//!
//! The model lists what it leaves for later (`propose_tasks`, the «tasks» of the envelope) and the user reads it as the
//! plan of their request. Asked for one agent it wrote «Lanzar el agente» and «Avisar cuando termine» next to the very
//! call that launched it (2026-12-26): the first was already waiting for its answer, nobody has to do the second, and both
//! stayed on screen as work to do. Here those steps are told from what is really left.
//!
//! Only what is plain is dropped. A step with anything else in it stays: a line too many costs less than work that nobody
//! remembers.
use super::context::work_state::{fold, stems};
use super::{Call, LAUNCH_TOOLS};

/// What only joins a step to the one before it: «2. Luego lanzar…».
const OPENERS: &str = "paso step y e and luego despues ahora primero finalmente entonces then next now first finally";
const FUNCTION: &str = "a al ante de del el la los las lo un una unos unas su sus tu tus mi mis te se le les nos que cuando mientras hasta si ya en con para por como sobre y e o u antes despues luego the an of about to for when until while after before then back it its is are has have on in with your my you and or este esta esten estan ha han haya hayan";
/// Before a noun they say nothing by themselves: «hacer seguimiento», «quedar a la espera».
const LIGHT: &str = "hacer haz dar da realizar quedar mantener permanecer do keep stay";
/// After one of these comes another thing to do: «esperar la respuesta y crear la rama».
const JOINS: &str = "y e o u luego despues entonces para antes and or then to before so";

const WAIT: &str = "esperar espera espero esperando aguardar aguarda aguardo wait await waiting awaiting";
/// The user's part: the answer to a card, or a choice of the launch screen.
const ANSWER: &str = "confirmar confirma confirmacion aprobar aprueba aprobacion autorizar autoriza autorizacion elegir elige eleccion seleccionar selecciona seleccion escoger escoge confirm confirmation approve approval authorize authorise authorization choose select pick";
/// AETHER asks by itself before every action that needs it.
const ASK: &str = "pedir pide pido solicitar solicita solicito obtener recibir request get obtain ask receive";
const CONSENT: &str = "confirmacion autorizacion permiso aprobacion visto confirmation authorization permission approval";
const REPORT: &str = "avisar avisa aviso notificar notifica informar informa informado reportar reporta comunicar comunica notify inform tell report";
const WATCH: &str = "vigilar vigila supervisar supervisa supervision monitorear monitorea monitorizar monitoriza monitoreo seguir sigue seguimiento watch monitor supervise track follow";

const ENDING: &str = "cuando when terminar termine terminen termina terminan termino terminado acabar acabe acabado finalizar finalice finalizado concluir concluya completar complete completado done finish finishes finished fin final end listo lista ready";
const NEWS: &str = "resultado resultados result results avance avances progreso progress";
const AGENT: &str = "agente agent mision mission claude codex opencode agy gemini gentle antigravity";
const AGENTS: &str = "agentes agents misiones missions";
const PROGRAMS: &str = "claude codex opencode agy gemini gentle antigravity";
/// Of the wait, the launch and its end; next to one of the verbs above they name no other work.
const ABOUT: &str = "usuario usuarios user chat aqui encargo tarea tareas task tasks trabajo work lanzar lanzamiento iniciar inicio arrancar arranque despachar enviar envio launch start ejecucion curso run tarjeta card pantalla screen modelo model esfuerzo effort perfil profile motor engine respuesta answer reply bueno ok plan estado status";
/// How an agent is launched or a branch is handed over, which says nothing of what for.
const PLAIN: &str = "nuevo nueva new worktree worktrees rama ramas branch branches cambio cambios change changes commit commits aislado aislada aislados propio propia separado separada isolated own tarea task trabajo work encargo mision mission trabajando corriendo working running";
/// The step is about one more than the call: «lanzar el segundo agente».
const ANOTHER: &str = "otro otra otros otras another other others segundo segunda second tercer tercero tercera third siguiente next proximo proxima demas resto rest ultimo ultima last";

/// What a tool does as a step says it: the verb, and what it is done to when the verb alone says too little.
struct Act { tools: &'static str, verbs: &'static str, things: &'static str }

static ACTS: [Act; 7] = [
    Act {
        tools: "start_agent dispatch_mission resume_agent",
        verbs: "lanzar lanza lanzamiento relanzar iniciar inicia inicio arrancar arranca arranque despachar despacha despacho levantar levanta abrir abre crear crea creacion dejar deja poner pon enviar envia envio mandar manda encargar encarga asignar asigna delegar delega reanudar reanuda launch start spawn dispatch open create send assign delegate resume",
        things: AGENT,
    },
    Act {
        tools: "message_agent ask_mission_agent",
        verbs: "enviar envia envio mandar manda escribir escribe decir dile pedir pide avisar avisa comunicar comunica preguntar pregunta responder responde send tell ask message write reply",
        things: "mensaje message agente agent mision mission claude codex opencode agy gemini gentle antigravity",
    },
    Act {
        tools: "stop_agent",
        verbs: "detener deten parar cerrar cierra matar mata terminar termina frenar frena stop close kill end",
        things: "agente agent mision mission sesion session terminal claude codex opencode agy gemini gentle antigravity",
    },
    Act { tools: "create_project", verbs: "crear crea creacion preparar prepara create set", things: "proyecto project carpeta folder repositorio repo" },
    Act { tools: "add_root", verbs: "agregar agrega anadir anade registrar registra autorizar autoriza permitir permite add register allow", things: "carpeta folder raiz root ruta path" },
    Act { tools: "worktrees_integrate_apply integrate_agent_projects schedule_worktree_integration", verbs: "integrar integra integracion fusionar fusiona mergear mergea merge integrate", things: "" },
    Act { tools: "publish_branches push_initial", verbs: "publicar publica subir sube push publish", things: "" },
];

fn has(list: &str, word: &str) -> bool { list.split(' ').any(|w| w == word) }

/// Lowercase words, without accents or signs.
fn words(text: &str) -> Vec<String> {
    fold(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn is_number(word: &str) -> bool { word.chars().all(|c| c.is_ascii_digit()) }

/// The words of a step, without its number nor what joins it to the one before.
fn opened(step: &str) -> Vec<String> { words(step).into_iter().skip_while(|w| has(OPENERS, w) || is_number(w)).collect() }

/// «Avisarte» is «avisar», and «esperarlo», «esperar».
fn bare(word: &str) -> &str {
    ["selo", "sela", "telo", "tela", "los", "las", "les", "nos", "lo", "la", "le", "te", "me", "se"].iter()
        .find_map(|end| word.strip_suffix(end).filter(|base| base.len() > 3 && base.ends_with('r'))).unwrap_or(word)
}

fn stem(word: &str) -> String { word.chars().take(5).collect() }

/// A word that ends or answers something, and is no work of its own.
fn idle(word: &str) -> bool {
    let word = bare(word);
    [WAIT, ANSWER, ASK, CONSENT, REPORT, WATCH, ENDING, NEWS].iter().any(|list| has(list, word))
}

fn known(word: &str) -> bool { has(FUNCTION, word) || idle(word) || [ABOUT, AGENT, AGENTS].iter().any(|list| has(list, bare(word))) }

/// Everything a call says. `places`: with the folders and models it names, whose numbers are not the ones of a task.
fn said(call: &Call, places: bool) -> String {
    fn walk(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::String(text) => { out.push(' '); out.push_str(text); }
            serde_json::Value::Array(items) => for item in items { walk(item, out); },
            serde_json::Value::Object(fields) => for field in fields.values() { walk(field, out); },
            _ => {}
        }
    }
    let mut out = String::new();
    for (key, value) in call.args.as_object().into_iter().flatten() {
        if places || !has("folder repo path target targets model profile", key) { walk(value, &mut out); }
    }
    out
}

/// Whether a step is nobody's work: to wait, the user's own answer to a card or a choice of the launch screen, to tell how
/// something ended, or to watch over an agent, which AETHER already does.
pub(super) fn is_no_work(step: &str) -> bool {
    let words = opened(step);
    let next = |from: usize| (from..words.len()).find(|&i| !has(FUNCTION, &words[i])).unwrap_or(words.len());
    // «Te aviso», «hacer seguimiento», «quedar a la espera»: the word that says what it is comes after those.
    let first = next(0);
    let from = if words.get(first).is_some_and(|w| has(LIGHT, bare(w))) { next(first + 1) } else { first };
    let Some((head, rest)) = words[from..].split_first() else { return false };
    let head = bare(head);
    let says = |list: &str| rest.iter().any(|w| has(list, bare(w)));
    let nothing_else = rest.iter().all(|w| known(w));
    if has(WAIT, head) {
        // Whatever is waited for, unless something else comes with it.
        let more = step.trim_end_matches(|c: char| !c.is_alphanumeric()).contains([',', ';', ':', '.', '\n']) || says(JOINS);
        return nothing_else || !more;
    }
    if !nothing_else { return false; }
    // «Avisar al agente…» is a message to send, and how several agents are doing is something to look at.
    let to_an_agent = has("a al to the", rest.first().map_or("", String::as_str))
        && rest.iter().find(|w| !has(FUNCTION, w)).is_some_and(|w| has(AGENT, w) || has(AGENTS, w));
    let to_the_user = rest.iter().all(|w| has(FUNCTION, w) || has("usuario user", w));
    (has(ANSWER, head) && !says(ENDING) && !says(NEWS))
        || (has(ASK, head) && says(CONSENT))
        || (has(REPORT, head) && !to_an_agent && (to_the_user || says(ENDING) || (says(NEWS) && !says(AGENTS))))
        || (has(WATCH, head) && !has("con with", rest.first().map_or("", String::as_str))
            && (says(AGENT) || says(AGENTS) || says(NEWS) || says("ejecucion encargo trabajo work")))
}

/// Whether a step is `call` itself: the same act, on nothing that the call does not name.
pub(super) fn is_the_call(step: &str, call: &Call) -> bool {
    let Some(act) = ACTS.iter().find(|act| has(act.tools, &call.tool)) else { return false };
    let step = opened(step);
    if !step.first().is_some_and(|w| has(act.verbs, bare(w))) || step.iter().any(|w| has(ANOTHER, w)) { return false; }
    if !act.things.is_empty() && !step.iter().any(|w| has(act.things, w)) { return false; }
    let (brief, all) = (words(&said(call, false)), words(&said(call, true)));
    // Another program is another call. A launch that names none takes the usual one, so there the step is taken at its word.
    let program = fold(&call.text("program"));
    let own = |w: &String| program.contains(w.as_str()) || (program.is_empty() && (LAUNCH_TOOLS.contains(&call.tool.as_str()) || all.contains(w)));
    if step.iter().any(|w| has(PROGRAMS, w) && !own(w)) { return false; }
    // So is another number, unless it only counts what the call names: «integrar las 3 ramas».
    let counts = |w: &String| call.args.as_object().into_iter().flatten().any(|(_, v)| v.as_array().is_some_and(|items| items.len().to_string() == *w));
    if step.iter().any(|w| is_number(w) && !brief.contains(w) && !counts(w)) { return false; }
    let details: Vec<&String> = step.iter().skip(1).filter(|w| !(has(FUNCTION, w) || has(act.things, w) || has(PLAIN, w) || is_number(w) || idle(w))).collect();
    let shared = details.iter().filter(|w| all.iter().any(|said| stem(said) == stem(w))).count();
    shared * 4 >= details.len() * 3
}

/// Whether a step is a part of launching an agent that the call does by itself: its brief, its worktree or its screen.
pub(super) fn is_part_of(step: &str, call: &Call) -> bool {
    if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return false; }
    let words = opened(step);
    let Some((head, rest)) = words.split_first() else { return false };
    let head = bare(head);
    let made = |w: &String| has("encargo handoff brief instrucciones instructions", w) || (call.tool == "dispatch_mission" && has("worktree rama branch", w));
    // What a brief holds.
    let within = |w: &String| has("objetivo objetivos goal goals contexto context alcance scope criterios criteria restricciones constraints", w);
    let screen = |w: &String| has("pantalla screen selector", w);
    let part = (has("preparar prepara redactar redacta escribir escribe definir define armar arma configurar configura crear crea prepare write define set create", head) && rest.iter().any(made))
        || (has("abrir abre mostrar muestra open show", head) && rest.iter().any(screen));
    part && rest.iter().all(|w| known(w) || made(w) || within(w) || screen(w) || has(PLAIN, w))
}

/// A passage needs this many words of its own before a brief can tell that it holds it: a few in common prove nothing.
const PASSAGE_STEMS: usize = 8;

/// Whether the brief of a launched agent already says most of a long passage of the request: that work is the agent's now.
pub(super) fn is_given_to(passage: &str, call: &Call) -> bool {
    if !LAUNCH_TOOLS.contains(&call.tool.as_str()) { return false; }
    let (asked, given) = (stems(passage), stems(&said(call, false)));
    asked.len() >= PASSAGE_STEMS && asked.intersection(&given).count() * 10 >= asked.len() * 6
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(tool: &str, args: serde_json::Value) -> Call { Call { tool: tool.into(), args } }

    fn launch(task: &str) -> Call { call("start_agent", json!({"program": "claude", "folder": "C:/repos/app-web", "task": task})) }

    #[test]
    fn waiting_answering_a_card_reporting_and_watching_are_no_steps() {
        for step in [
            "Esperar a que el agente termine", "Esperar", "1. Esperar tu confirmación", "En espera de tu aprobación", "Esperar a que el agente termine y avisarte", "Espera a que acabe el build", "Quedar a la espera del agente",
            "Esperar tu confirmación para lanzar el agente", "Wait for the agent to finish", "Awaiting your approval",
            "Confirmar el lanzamiento", "Confirmar el lanzamiento en la tarjeta", "Aprobar el plan", "Autorizar el inicio del agente",
            "Elegir agente, modelo y esfuerzo", "Seleccionar el modelo", "Pedir confirmación al usuario", "Obtener tu aprobación",
            "Avisarte cuando termine", "Avisarte cuando esté listo", "Te aviso cuando haya terminado", "Avisar al usuario", "Mantenerte informado del avance", "Avisar al usuario cuando el agente termine", "Luego informar del resultado", "Reportar avances", "Notify the user when done",
            "Seguir el avance del agente", "Vigilar la misión", "Supervisar el progreso y avisar al terminar", "Hacer seguimiento del agente", "Dar seguimiento a los agentes",
        ] {
            assert!(is_no_work(step), "{step}");
        }
    }

    #[test]
    fn a_step_with_any_work_in_it_stays() {
        for step in [
            "", "Actualizar el README", "Revisar el resultado cuando termine", "Mostrar los resultados de la búsqueda",
            "Esperar tu respuesta y crear la rama de pruebas", "Esperar a que compile; corregir los errores", "Esperar a que termine el agente para integrar su rama",
            "Confirmar que las pruebas pasan", "Confirmar el resultado", "Elegir el modelo de datos", "Elegir la librería de fechas", "Autorizar la carpeta D:/web", "Aprobar el PR 12",
            "Pedir el estado al agente", "Pedir aprobación del PR a otra persona",
            "Avisar al agente de pruebas que pare", "Avisar al agente cuando termine", "Notificar por correo cuando termine", "Informar el resultado de las pruebas", "Informar del avance de los agentes",
            "Vigilar el CI", "Seguir con la tarea", "Seguir el trabajo de diseño", "Monitorear los registros de producción", "Hacer commit", "Lanzar el agente", "Lanzar el segundo agente",
        ] {
            assert!(!is_no_work(step), "{step}");
        }
    }

    #[test]
    fn a_step_that_is_the_call_being_made_is_known_by_its_act_and_by_what_it_names() {
        let call_made = launch("Mejora el aspecto visual del chat y muestra el progreso del turno");
        for step in [
            "Lanzar el agente", "1. Lanzar el agente", "Crear un agente nuevo en su worktree", "Lanzamiento del agente", "Iniciar Claude", "Launch the agent",
            "Lanzar un agente Claude para mejorar el aspecto visual del chat", "Lanzar el agente y avisar cuando termine", "Dejar un agente trabajando en app-web",
        ] {
            assert!(is_the_call(step, &call_made), "{step}");
        }
        for step in [
            "Lanzar otro agente", "Lanzar el segundo agente", "Lanzar un agente Codex", "Lanzar un agente para las pruebas del buscador", "Lanzar un agente en app-movil",
            "Lanzar los agentes", "Crear el proyecto", "Mejorar el aspecto visual del chat", "Revisar el agente", "Lanzar la campaña",
        ] {
            assert!(!is_the_call(step, &call_made), "{step}");
        }
        // The number of a task tells one from the next, and the one in a folder's name is not it.
        let first = call("start_agent", json!({"program": "claude", "folder": "C:/tmp/3/repo", "task": "paso 1"}));
        assert!(is_the_call("crea un agente Claude para paso 1", &first) && !is_the_call("crea un agente Claude para paso 3", &first));
        assert!(!is_the_call("Lanzar el agente", &call("git_status", json!({}))));
        let project = call("create_project", json!({"path": "C:/repos/tienda"}));
        assert!(is_the_call("Crear el proyecto tienda", &project) && !is_the_call("Crear el proyecto blog", &project) && !is_the_call("Crear la base de datos", &project));
        // A terminal's id names no program: the message for Codex may be the one still to send.
        let message = call("message_agent", json!({"target": "t-1", "text": "Pausa la migración de datos"}));
        assert!(is_the_call("Avisar al agente sobre la migración de datos", &message) && !is_the_call("Avisar a Codex sobre la migración de datos", &message));
        let merge = call("worktrees_integrate_apply", json!({"paths": ["C:/w/menu", "C:/w/login", "C:/w/pagos"]}));
        assert!(is_the_call("Integrar las 3 ramas", &merge) && !is_the_call("Integrar las 4 ramas", &merge) && !is_the_call("Integrar la pasarela de pagos nueva", &merge));
    }

    #[test]
    fn what_a_launch_prepares_by_itself_is_a_part_of_it() {
        let mission = call("dispatch_mission", json!({"repo": "C:/repos/app-web", "slug": "chat", "task": "Mejora el chat"}));
        for step in ["Preparar el encargo del agente", "Definir el encargo con objetivo, contexto y alcance", "Redactar el handoff", "Crear el worktree y la rama", "Abrir la pantalla de selección"] {
            assert!(is_part_of(step, &mission), "{step}");
        }
        for step in ["Preparar la demo", "Definir el alcance de la entrega", "Crear la rama de la documentación", "Escribir las instrucciones de uso", "Mostrar la pantalla de ajustes", "Actualizar el README"] {
            assert!(!is_part_of(step, &mission), "{step}");
        }
        assert!(!is_part_of("Crear el worktree y la rama", &launch("Mejora el chat")), "an agent in a folder gets no worktree");
        assert!(!is_part_of("Preparar el encargo", &call("git_status", json!({}))));
    }

    #[test]
    fn a_long_passage_that_the_brief_repeats_is_the_agents_work() {
        let brief = "Mejorar la experiencia visual del chat. Mientras trabaja no debe mostrar solo una animación y un contador de tiempo: debe mostrar en tiempo real el proceso, de forma profesional, cuando el usuario pide buscar información, enviar un agente o usar el navegador.";
        let passage = "quiero mejorar el aspecto visual del chat mientras trabaja, porque solo muestra la animacion y el contador del tiempo; quiero que muestre informacion profesional del proceso cuando el usuario le pida enviar un agente o buscar informacion";
        assert!(is_given_to(passage, &launch(brief)));
        assert!(!is_given_to(passage, &launch("Corrige el inicio de sesión de la tienda y agrega una prueba de regresión.")));
        assert!(!is_given_to("actualiza la documentación del chat", &launch(brief)), "a short step is never taken for the agent's");
        assert!(!is_given_to(passage, &call("message_agent", json!({"target": "t-1", "text": brief}))));
    }
}
