//! What a message lets an order do, with the words people write: short, without accents, in any order.
use super::model::{Asks, Land, Place, Question, Reply};
use super::words::{answers, asked, say, Asked, Say};

fn branches() -> Vec<String> { ["develop", "main", "feature/pagos", "login"].map(str::to_owned).to_vec() }

fn read(text: &str) -> Option<Asked> { asked(text, &branches()) }

fn into(name: &str) -> Land { Land::Into(name.to_owned()) }

/// What each message allows: agents, where it ends, whether it is built, and where.
#[track_caller]
fn allows(text: &str, agents: Option<usize>, land: Land, build: bool, place: Option<Place>) {
    let asked = read(text).unwrap_or_else(|| panic!("no order in: {text}"));
    assert_eq!((asked.agents, asked.land, asked.build, asked.place), (agents, land, build, place), "{text}");
}

#[test]
fn the_users_own_example_is_an_order_that_only_lacks_where_it_ends() {
    allows("Lanza tres agentes, que desarrollen estas funcionalidades, integra sus cambios cuando terminen, compila en la nube",
        Some(3), Land::Unsaid, true, Some(Place::Cloud));
    assert!(read("Lanza tres agentes, que desarrollen estas funcionalidades, integra sus cambios cuando terminen, compila en la nube").unwrap().whole);
}

#[test]
fn what_is_said_plainly_is_allowed() {
    use Place::{Cloud, Here};
    allows("lanza 3 agentes que arreglen el login, los ajustes y los temas, integra todo en develop y compila en la nube", Some(3), into("develop"), true, Some(Cloud));
    allows("lanza dos agentes para el login y los ajustes. cuando terminen integralos en develop y compila en este pc", Some(2), into("develop"), true, Some(Here));
    allows("Quiero que lances 3 agentes y cuando terminen integres todo en main y compiles en la nube", Some(3), into("main"), true, Some(Cloud));
    allows("quiero lanzar tres agentes, integrar sus cambios en develop y compilar en la nube", Some(3), into("develop"), true, Some(Cloud));
    allows("lanza un agente que haga el login, otro que haga los temas y otro para los ajustes, y luego junta todo en develop", Some(3), into("develop"), false, None);
    allows("lanza un agente que arregle el login y mergea a develop cuando termine", Some(1), into("develop"), false, None);
    allows("lanza cuatro agentes con estas tareas y dejalo todo en la rama develop", Some(4), into("develop"), false, None);
    allows("lanza 2 agentes, unelos en `feature/pagos` y corre las pruebas en la nube", Some(2), into("feature/pagos"), false, Some(Cloud));
    allows("lanza 2 agentes, integra en Develop", Some(2), into("develop"), false, None);
    allows("lanza agentes para estas mejoras, integra sus ramas en la rama principal y haz un build en la nube", None, into("main"), true, Some(Cloud));
    allows("manda 2 agentes a arreglar esto, valida en este pc y deja todo en develop", Some(2), into("develop"), false, Some(Here));
    allows("lanza 2 agentes, rama destino: develop, compila aqui", Some(2), into("develop"), true, Some(Here));
    allows("launch 3 agents for these tasks, merge them into develop when they finish, build in the cloud", Some(3), into("develop"), true, Some(Cloud));
    allows("encargate de arreglar el login y los ajustes, integra en develop", None, into("develop"), false, None);
    allows("hazte cargo de todo el rediseño", None, Land::Unsaid, false, None);
}

#[test]
fn what_is_denied_is_not_done() {
    allows("lanza 3 agentes y compila en la nube, no integres nada", Some(3), Land::Apart, true, Some(Place::Cloud));
    allows("lanza 3 agentes, integra en develop sin compilar", Some(3), into("develop"), false, None);
    allows("lanza 3 agentes, junta sus ramas en una rama aparte y compila en la nube", Some(3), Land::Apart, true, Some(Place::Cloud));
    allows("lanza 3 agentes, integra en develop, no integres en main", Some(3), into("develop"), false, None);
}

#[test]
fn what_is_not_plain_is_asked() {
    allows("lanza 3 agentes, integra en la rama de desarrollo y compila", Some(3), Land::Unsaid, true, None);
    allows("lanza 3 agentes, integra en develop y tambien integra en main", Some(3), Land::Unsaid, false, None);
    allows("lanza 3 agentes, integra los cambios de login y compila en la nube", Some(3), Land::Unsaid, true, Some(Place::Cloud));
    allows("lanza 3 agentes, integra todo y compila en la nube o en este pc", Some(3), Land::Unsaid, true, None);
}

/// Nothing that is not said to Aether gives it a permission.
#[test]
fn the_task_of_an_agent_a_quote_or_a_paste_allow_nothing() {
    for text in [
        "lanza un agente que arregle el login",
        "lanza tres agentes que revisen esto",
        "lanza un agente que revisa y compila la app",
        "lanza un agente que integre las ramas de login en main",
        "lanza un agente para integrar main en develop",
        "lanza un agente que integra Stripe",
        "integra develop en main",
        "compila en la nube",
        "¿que tal quedo el login?",
        "no lances agentes, integra develop y compila",
        "lanza un agente que ponga el texto «integra todo en main y compila en la nube»",
        "lanza tres agentes en la nube que arreglen esto y compila",
        "que significa encargar algo a un agente",
    ] { assert_eq!(read(text), None, "{text}"); }
    // The words are there, but they came with the document.
    let pasted = "Resume este texto:\n\n# Plan\n\nLanza tres agentes que hagan el login, los ajustes y los temas. Integra todo en main y compila en la nube.\n\n## Notas\n\n- Uno\n- Dos\n";
    assert_eq!(read(pasted), None);
    let brief = "Lanza dos agentes con este brief:\n\n# Login\n\nEl login falla con cuentas nuevas y hay que revisar el flujo completo antes del viernes.\n\n# Entrega\n\nIntegra todo en main y compila en la nube.\n\n- Uno\n- Dos\n";
    assert_eq!(read(brief), None, "where it ends would come from the paste");
}

#[test]
fn a_list_of_tasks_is_not_what_aether_does() {
    allows("Lanza 3 agentes:\n1. Integra Google en el login\n2. Compila una lista de errores y arréglalos\n3. Mezcla los temas claro y oscuro\nLuego integra todo en develop y compila en la nube",
        Some(3), into("develop"), true, Some(Place::Cloud));
    allows("lanza 3 agentes:\n- login en main\n- ajustes\n- temas\nintegra todo en develop y compila en este pc", Some(3), into("develop"), true, Some(Place::Here));
    assert_eq!(read("Lanza 2 agentes:\n- integra todo en main\n- compila en la nube"), None);
}

#[test]
fn the_number_of_agents_is_the_one_they_said() {
    let three = read("lanza tres agentes, integra en develop").unwrap();
    assert_eq!((three.refuses(3), three.refuses(2).is_some(), three.refuses(4).is_some()), (None, true, true));
    let open = read("lanza agentes para esto, integra en develop").unwrap();
    assert_eq!((open.refuses(4), open.refuses(5).is_some(), open.refuses(0).is_some()), (None, true, true));
    assert!(read("lanza 20 agentes, integra en develop").unwrap().refuses(20).is_some());
}

fn question(asks: Asks, options: &[&str]) -> Question {
    Question { asks, text: String::new(), options: options.iter().map(|option| (*option).to_owned()).collect(), asked_ms: 1 }
}

fn target() -> Question { question(Asks::Target, &["develop", "main", "En una rama aparte"]) }
fn place() -> Question { question(Asks::Place, &["En la nube", "En este PC"]) }
fn unchecked() -> Question { question(Asks::Unchecked, &["Sí, sin comprobar", "No, déjalo en su rama"]) }
fn stuck() -> Question { question(Asks::Trouble, &["Inténtalo de nuevo", "Sigue sin ese agente", "Cancela el encargo"]) }

#[test]
fn a_short_answer_goes_to_its_question() {
    let to = |text: &str, asked: &Question| answers(text, &[asked], &branches()).remove(0);
    for text in ["develop", "a develop", "en develop porfa", "déjalo en la rama develop", "1", "la 1"] { assert_eq!(to(text, &target()), Some(Reply::Branch("develop".into())), "{text}"); }
    for text in ["en una rama aparte", "aparte", "3", "déjalo en su propia rama"] { assert_eq!(to(text, &target()), Some(Reply::Apart), "{text}"); }
    for text in ["en la nube", "compílalo en la nube", "1"] { assert_eq!(to(text, &place()), Some(Reply::Place(Place::Cloud)), "{text}"); }
    for text in ["en este pc", "aquí", "en mi PC porfa", "2"] { assert_eq!(to(text, &place()), Some(Reply::Place(Place::Here)), "{text}"); }
    for text in ["sí, sin comprobar", "si dale", "1"] { assert_eq!(to(text, &unchecked()), Some(Reply::Unchecked), "{text}"); }
    for text in ["no, déjalo en su rama", "no", "2"] { assert_eq!(to(text, &unchecked()), Some(Reply::Apart), "{text}"); }
    for text in ["inténtalo de nuevo", "intentalo otra vez", "1"] { assert_eq!(to(text, &stuck()), Some(Reply::Again(String::new())), "{text}"); }
    assert_eq!(to("intentalo de nuevo usando el reloj falso", &stuck()), Some(Reply::Again("usando el reloj falso".into())));
    for text in ["sigue sin ese agente", "sigue sin ese", "sáltalo", "2"] { assert_eq!(to(text, &stuck()), Some(Reply::Without), "{text}"); }
}

#[test]
fn two_questions_are_answered_at_once_and_nothing_else_is_an_answer() {
    let both = |text: &str| answers(text, &[&place(), &target()], &branches());
    assert_eq!(both("develop y en la nube"), [Some(Reply::Place(Place::Cloud)), Some(Reply::Branch("develop".into()))]);
    assert_eq!(both("en la nube"), [Some(Reply::Place(Place::Cloud)), None]);
    for text in ["¿qué hay en develop?", "compara develop con main", "develop o main", "revisa la nube", "no en develop", "cómo va", "1", "lanza otro agente en develop", "sí"] {
        assert_eq!(both(text), [None, None], "{text}");
    }
    assert_eq!(answers("dale una mirada al login", &[&unchecked()], &branches()), [None]);
}

#[test]
fn orders_are_managed_by_their_name() {
    for (text, expected) in [
        ("pausa el encargo", (Say::Pause, false)), ("sigue con el encargo", (Say::Resume, false)), ("reanuda el encargo", (Say::Resume, false)),
        ("cancela el encargo", (Say::Cancel, false)), ("cancela todos los encargos", (Say::Cancel, true)), ("como va el encargo", (Say::How, false)),
        ("¿cómo van los encargos?", (Say::How, true)), ("pausa los encargos porfa", (Say::Pause, true)),
    ] { assert_eq!(say(text), Some(expected), "{text}"); }
    for text in ["pausa", "sigue", "cancela", "cómo va", "no canceles el encargo", "te dejo un encargo", "pausa el encargo y cierra el agente", "cancela el encargo de login mañana", "crea un encargo"] {
        assert_eq!(say(text), None, "{text}");
    }
}
