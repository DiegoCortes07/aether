//! What a message lets an order do, with the words people write: short, without accents, in any order.
use super::model::{Asks, Grant, Hire, Hold, Land, Order, Place, Problem, Question, Reply, Wish};
use super::says;
use super::words::{answers, asked, changes, named, say, Asked, Changes, Say, Whom};

fn branches() -> Vec<String> { ["develop", "main", "feature/pagos", "login"].map(str::to_owned).to_vec() }

fn read(text: &str) -> Option<Asked> { asked(text, &branches()) }

fn into(name: &str) -> Land { Land::Into(name.to_owned()) }

/// What each message allows: agents, where it ends, whether it is built, and where.
#[track_caller]
fn allows(text: &str, agents: Option<usize>, land: Land, build: bool, place: Option<Place>) {
    let asked = read(text).unwrap_or_else(|| panic!("no order in: {text}"));
    assert_eq!((asked.agents, asked.land, asked.build, asked.place), (agents, land, build, place), "{text}");
}

fn ends(land: &Land) -> String { match land { Land::Into(branch) => branch.clone(), Land::Unsaid => "?".to_owned(), Land::Apart => "apart".to_owned() } }
fn at(place: Place) -> &'static str { match place { Place::Cloud => "cloud", Place::Here => "pc" } }
fn held(hold: Hold) -> &'static str { match hold { Hold::Check => "check", Hold::Land => "land" } }

/// The same in one line, for the tables: «3 develop build cloud ask-land push». «n»: agents, without how many; «?»: joined, and
/// not said where; «-»: no order.
fn seen(text: &str) -> String {
    let Some(asked) = read(text) else { return "-".to_owned() };
    let mut said = vec![asked.agents.map_or("n".to_owned(), |agents| agents.to_string()), ends(&asked.land)];
    if asked.build { said.push("build".to_owned()); }
    said.extend(asked.place.map(|place| at(place).to_owned()));
    said.extend(asked.holds.iter().map(|hold| format!("ask-{}", held(*hold))));
    if asked.push { said.push("push".to_owned()); }
    said.join(" ")
}

/// What a message changes of an order that is going, in one line: «develop cloud build +land». «»: nothing.
fn changed(text: &str) -> String {
    let Changes { land, place, build, holds } = changes(text, &branches());
    let mut said: Vec<String> = land.iter().map(ends).chain(place.map(|place| at(place).to_owned())).collect();
    said.extend(build.map(|build| if build { "build" } else { "no-build" }.to_owned()));
    said.extend(holds.iter().map(|(hold, wait)| format!("{}{}", if *wait { "+" } else { "-" }, held(*hold))));
    said.join(" ")
}

/// Every line of the table, and all the wrong ones at once.
#[track_caller]
fn table(read: fn(&str) -> String, lines: &[(&str, &str)]) {
    let wrong: Vec<String> = lines.iter().filter_map(|(text, expected)| Some((text, expected, read(text))).filter(|(_, expected, got)| got != *expected))
        .map(|(text, expected, got)| format!("«{text}»\n      expected «{expected}», read «{got}»")).collect();
    assert!(wrong.is_empty(), "{} of {} wrong\n{}", wrong.len(), lines.len(), wrong.join("\n"));
}

/// The same start with each of these endings, all read the same.
#[track_caller]
fn each(read: fn(&str) -> String, start: &str, endings: &[&str], expected: &str) {
    let texts: Vec<String> = endings.iter().map(|end| format!("{start}{end}")).collect();
    table(read, &texts.iter().map(|text| (text.as_str(), expected)).collect::<Vec<_>>());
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

/// Whether it is an order is asked before its project is known.
#[test]
fn an_order_is_one_without_the_branches_and_names_none() {
    for text in ["lanza 3 agentes, integra en main", "lanza 3 agentes, déjalo todo en develop", "lanza 3 agentes, que quede en develop", "lanza 3 agentes, integra en la rama nueva-web"] {
        let asked = asked(text, &[]).unwrap_or_else(|| panic!("no order in: {text}"));
        assert_eq!((asked.whole, asked.land), (true, Land::Unsaid), "{text}");
    }
    for text in ["lanza 3 agentes para el login", "integra en main", "lanza 3 agentes, deja todo en orden"] { assert_eq!(asked(text, &[]), None, "{text}"); }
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

// ---- a denial --------------------------------------------------------------------------------------------------------

#[test]
fn a_denial_covers_its_whole_clause_and_is_final() {
    each(seen, "lanza 3 agentes para esto, compila en la nube, ", &[
        "no integres", "no integres nada", "no me integres nada", "no los integres", "no hace falta que integres", "no hace falta integrar nada",
        "no es necesario que integres", "no es necesario integrar", "no quiero que integres", "no quiero integrar nada", "no necesito que integres",
        "no hay que integrar", "no tienes que integrar", "no debes integrar", "sin integrar", "sin que integres nada", "evita integrar", "nada de integrar",
        "tampoco integres", "nunca integres", "ni integres", "ni se te ocurra integrar", "no vayas a integrar", "no mergees", "no hagas merge", "sin hacer merge",
        "no juntes las ramas", "no las juntes", "olvídate de integrar", "don't merge", "do not merge anything", "no need to merge", "never merge",
    ], "3 apart build cloud");
    each(seen, "lanza 3 agentes para esto, integra en develop, ", &[
        "no compiles", "no lo compiles", "sin compilar", "sin build", "sin hacer build", "no hace falta que compiles", "no hace falta compilar",
        "no es necesario que compiles nada", "No es necesario compilar nada", "evita compilar", "nada de compilar", "nada de builds", "tampoco compiles",
        "ni compiles", "no hagas build", "no hagas ningún build", "no generes el ejecutable", "no necesito que compiles", "no quiero compilar",
        "no hace falta que me compiles nada", "don't build", "do not build anything", "no need to build",
    ], "3 develop");
    table(seen, &[
        ("Lanza 3 agentes para esto y compila en la nube. No hace falta que integres en main", "3 ? build cloud"),
        // There are two places: what is denied in one is left for the other, and is not built.
        ("lanza 3 agentes para esto, integra en develop. No es necesario que compiles en la nube.", "3 develop pc"),
        ("lanza 3 agentes para esto, integra en develop, no compiles en este pc", "3 develop cloud"),
        ("lanza 3 agentes, no hace falta que integres en main ni que compiles en la nube", "-"),
        ("quiero que lances 3 agentes, no hace falta que integres en main y compiles en la nube", "-"),
        ("no lances agentes, integra en main y compila en la nube", "-"),
        ("no hace falta que lances tres agentes, integres en main y compiles en la nube", "-"),
        ("no quiero lanzar tres agentes, integrar en main y compilar en la nube", "-"),
        ("evita lanzar agentes, integra en main y compila en la nube", "-"),
        // «No compila» is how it is, and not what to do.
        ("lanza 3 agentes, la app no compila, integra en develop y compila en la nube", "3 develop build cloud"),
        ("lanza 2 agentes, compila en la nube cuando terminen y no integres", "2 apart build cloud"),
        ("lanza 2 agentes, integra en develop cuando terminen sin compilar", "2 develop"),
        ("lanza 2 agentes, apenas terminen no compiles, integra en develop", "2 develop"),
        ("lanza 2 agentes, avísame al final y no compiles, integra en develop", "2 develop"),
    ]);
}

#[test]
fn a_denial_that_is_not_plain_neither_allows_nor_forbids() {
    each(seen, "lanza 3 agentes para esto, compila en la nube, ", &[
        "no olvides integrar en main", "no te olvides de integrar en main", "no dejes de integrar en main", "no sé si integrar en main",
        "no estoy seguro de integrar en main", "no creo que haga falta integrar en main", "no solo integres en main", "no me molesta que integres en main",
        "no hay problema en que integres en main", "no veo por que integrar en main", "no estaria mal integrar en main",
    ], "3 ? build cloud");
    each(seen, "lanza 3 agentes para esto, integra en develop, ", &[
        "no olvides compilar en la nube", "no te olvides de compilar en la nube", "no dejes de compilar en la nube", "no sé si compilar en la nube",
        "no creo que haga falta compilar en la nube",
    ], "3 develop build");
}

#[test]
fn a_denial_says_nothing_of_the_rest() {
    table(seen, &[
        ("lanza 3 agentes, no toques los ajustes, integra en develop y compila en la nube", "3 develop build cloud"),
        ("lanza 3 agentes, no integres en main y compila en la nube", "3 ? build cloud"),
        ("lanza 3 agentes, integra en develop, no en main", "3 develop"),
        ("lanza 3 agentes, integra en develop y no en main", "3 develop"),
        ("lanza 3 agentes, integra no en main sino en develop", "3 develop"),
        ("lanza 3 agentes, integra todo pero no en main", "3 ?"),
        ("lanza 3 agentes, integra todo, no en main", "3 ?"),
        ("lanza 3 agentes, integra en develop, compila pero no en la nube", "3 develop build pc"),
        ("lanza 3 agentes, integra en develop, compila en la nube y no en este pc", "3 develop build cloud"),
        ("lanza 3 agentes, integra en develop, compila en la nube, no en este pc", "3 develop build cloud"),
        ("lanza 3 agentes, integra en develop, compila aquí, no en la nube", "3 develop build pc"),
        ("lanza 3 agentes, integra en develop, no compiles en este pc, compila en la nube", "3 develop build cloud"),
        ("lanza 3 agentes que no toquen los ajustes, integra en develop", "3 develop"),
        ("lanza 3 agentes que arreglen el login sin romper nada, integra en develop", "3 develop"),
        ("lanza un agente que arregle el login sin romper el build, integra en develop", "1 develop"),
        ("lanza 3 agentes y no me preguntes nada, integra en develop", "3 develop"),
        ("no, lanza 3 agentes e integra en develop", "3 develop"),
    ]);
}

/// A second word about the same thing is not guessed.
#[test]
fn what_is_corrected_on_the_way_is_asked() {
    table(seen, &[
        ("lanza 3 agentes, integra en develop y en main", "3 ?"),
        ("lanza 3 agentes, integra en develop o main", "3 ?"),
        ("lanza 3 agentes, integra en main, no, mejor en develop", "3 ?"),
        ("lanza 3 agentes, integra en main, perdon, en develop", "3 ?"),
        ("lanza 3 agentes, integra en main. Perdón, quise decir en develop", "3 ?"),
        ("lanza 3 agentes, integra en develop y después en main", "3 ?"),
        ("lanza 3 agentes, integra en develop, compila en la nube, mejor en este pc", "3 develop build"),
        ("lanza 3 agentes, integra en develop, compila en la nube y si falla la nube compila en este pc", "3 develop build cloud"),
        ("lanza 3 agentes, integra en main. Mentira, en develop", "3 ?"),
        ("lanza 3 agentes, integra en main. Mejor no toques main", "3 ?"),
        ("lanza 3 agentes, integra en develop en vez de main", "3 develop"),
    ]);
    each(seen, "lanza 3 agentes, integra en main ", &[", mejor no", ", no, olvídalo", ", cancela eso", ". Olvídalo", ", never mind", ", pero no todavía", ". Es broma", ". No lo hagas todavía",
        ", ¿o es muy pronto?"], "-");
    // An order joins all of it.
    each(seen, "lanza 3 agentes para esto, integra ", &["solo el login en main", "en main solo lo del login", "todo menos los temas en main", "en main excepto el agente 2",
        "en main los dos primeros", "el agente 2 en main"], "3 ?");
}

/// A branch moves only when everything that is said about it is understood: what is left over can turn it around.
#[test]
fn what_is_not_understood_of_a_branch_is_asked() {
    each(seen, "lanza 3 agentes, ", &["integra la rama feature/pagos en main", "integra los cambios de develop en main", "integra en main con lo de Juan", "integra los cambios de ayer en main",
        "integra el pr 12 en main", "deja todo listo para que yo integre en main", "integra en main y me esperas", "integra en develop y lo reviso"], "3 ?");
    each(seen, "lanza 3 agentes, integra en develop ", &["con cuidado", "sin romper nada", "resolviendo los conflictos", "y hazme un resumen", "y sube el volumen"], "3 develop");
}

// ---- a condition -----------------------------------------------------------------------------------------------------

#[test]
fn what_waits_for_the_user_waits_for_their_yes() {
    each(seen, "lanza 3 agentes para esto, integra en main ", &[
        "cuando yo te diga", "cuando te diga", "cuando te avise", "cuando yo te avise", "cuando te dé el ok", "cuando yo lo apruebe", "cuando lo revise",
        "cuando te confirme", "apenas te avise", "en cuanto te diga", "una vez que lo apruebe", "después de que yo lo revise", "si te digo que sí",
        "solo si te digo que si", "si yo te lo pido", "cuando vuelva", "con mi ok", "con mi visto bueno", "con mi permiso", "pero pregúntame antes",
        "y preguntame antes", "pero antes pregúntame", "pero preguntame primero", "pero avísame antes", "pero espera mi ok", "pero con mi aprobación",
        "mañana", "más tarde", ", cuando yo te diga", ", pero pregúntame antes", ", pero antes me avisas", ", espera mi visto bueno", ", espera a que te diga",
        ", espera mi confirmación", ", pregúntame antes de integrar", ", avisame antes de integrar", ", antes de integrar preguntame", ", consúltame antes de mergear",
        ", quiero revisar antes de integrar", ", déjame revisarlo antes de integrar", ", antes de integrar quiero ver cómo quedó", ", solo si te digo que sí",
        ". Pregúntame antes de integrar", ". Espera mi ok antes de integrar", ". no integres sin preguntarme", ". no lo integres hasta que yo te diga",
        ", no integres sin mi ok", ", but ask me first", ", when I say so", ", wait for my ok", ", ask me before merging", "previa confirmación mía", "tras mi revisión",
        "cuando me parezca bien", ", pero consúltame", "en un rato", "tan pronto te avise", "una vez aprobado", ", pide permiso para integrar", ". ¿Me preguntas antes de integrar?",
        ", mi script compila en la nube, no integres hasta que yo te diga", "after I review it", ", check with me first",
        "esta noche", "en la noche", "a las 5", "el lunes", "este viernes", ", pregúntame antes de tocar main", ", pregúntame antes de dejarlo en main", ", avísame antes de subirlo",
        ", avísame antes de subir los cambios", ", avísame antes de publicar", ", yo lo reviso antes", ", antes lo pruebo yo", "previo aviso", "avisándome antes", "preguntandome antes",
        "pidiéndome permiso", "bajo mi aprobación", "y yo te digo cuándo", ", avísame cuando vayas a integrar", ", yo te digo cuando integrar",
    ], "3 main ask-land");
    each(seen, "lanza 3 agentes para esto, integra en develop, compila en la nube ", &["cuando yo te diga", "cuando te avise", "con mi ok",
        ", avísame antes de compilar", ", pregúntame antes de compilar en la nube", ". No compiles sin avisarme", ", antes de compilar me preguntas"],
        "3 develop build cloud ask-check");
    table(seen, &[
        ("lanza 3 agentes, no integres todavía", "3 ? ask-land"),
        ("lanza 3 agentes, no integres todavia, compila en la nube", "3 ? build cloud ask-land"),
        ("lanza 3 agentes, por ahora no integres y compila en la nube", "3 ? build cloud ask-land"),
        ("lanza 3 agentes, no integres en main sin mi permiso", "3 main ask-land"),
        ("lanza 3 agentes, no integres en main hasta que yo te diga", "3 main ask-land"),
        ("lanza 3 agentes, integra en develop, no compiles todavia", "3 develop build ask-check"),
        ("lanza 3 agentes, cuando yo te diga integra en main", "3 main ask-land"),
        ("lanza 3 agentes, cuando los 3 terminen integra en main", "3 main"),
        ("lanza 3 agentes, compila en la nube y cuando yo te diga integras en main", "3 main build cloud ask-land"),
        ("lanza 3 agentes, integra en develop y cuando te avise compila en la nube", "3 develop build cloud ask-check"),
        ("lanza 3 agentes y pregúntame antes de integrar", "3 ? ask-land"),
        ("lanza 3 agentes, muéstrame los cambios y luego integra en main", "3 main ask-land"),
        ("lanza 3 agentes, pregúntame antes de integrar pero no antes de compilar", "3 ? ask-land"),
        ("lanza 3 agentes, integra en main si el login quedó bonito", "3 main ask-land"),
        ("lanza 3 agentes, integra en main, avísame cuando vayas a integrar, y compila en la nube cuando yo te diga", "3 main build cloud ask-check ask-land"),
        // How things are, and by when, hold nothing.
        ("lanza 3 agentes, integra en main antes del lunes", "3 main"),
        ("lanza 3 agentes, quiero ver los cambios antes del viernes, integra en develop", "3 develop"),
        ("el login falla cuando la clave tiene ñ, lanza un agente, integra en develop", "1 develop"),
    ]);
}

/// Which act it is about is not clear, so both wait.
#[test]
fn a_condition_about_no_act_in_particular_holds_both() {
    table(seen, &[
        ("lanza 3 agentes, integra en develop y compila en la nube cuando yo te diga", "3 develop build cloud ask-check ask-land"),
        ("lanza 3 agentes, integra en develop y compila en la nube, pero pregúntame antes", "3 develop build cloud ask-check ask-land"),
        ("lanza 3 agentes, integra en develop, compila en la nube. Pregúntame antes", "3 develop build cloud ask-check ask-land"),
        ("cuando yo te diga integra en main y compila en la nube. Ahora lanza 3 agentes", "3 main build cloud ask-check ask-land"),
        ("lanza 3 agentes, pregúntame antes de integrar y de compilar, integra en develop y compila en la nube", "3 develop build cloud ask-check ask-land"),
        ("launch 3 agents, merge into develop and build in the cloud, but ask me first", "3 develop build cloud ask-check ask-land"),
    ]);
}

#[test]
fn what_the_engine_already_waits_for_is_no_condition() {
    each(seen, "lanza 3 agentes para esto, integra en develop ", &[
        "cuando terminen", "cuando termine", "cuando acaben todos", "cuando estén listos", "cuando este todo listo", "cuando estén", "cuando hayan terminado",
        "apenas terminen", "una vez que terminen", "en cuanto acaben", "al final", "al terminar", "si todo pasa", "si pasan las pruebas", "si todo sale bien",
        "si no hay conflictos", "si no falla nada", "cuando todo esté en verde", "si puedes", "cuando puedas", "cuando terminen y avísame", ", avísame cuando termines",
        ", y me avisas cuando esté", ", si tienes dudas pregúntame", ", cualquier duda me preguntas", ", pregúntame si te falta algo", ", si falla algo avísame",
        ", si algo sale mal me dices", ", no me preguntes", ", no me preguntes nada", ", sin preguntarme", ", no hace falta que me preguntes", ", no esperes mi ok",
        "when they finish", "once they are done", "if everything passes", ", let me know when it is done",
    ], "3 develop");
}

/// No order can hold its own start: what starts later does not start now.
#[test]
fn agents_that_are_wanted_later_are_not_launched_now() {
    each(seen, "", &[
        "cuando yo te diga lanza tres agentes, integra en develop y compila en la nube", "cuando te avise, lanza tres agentes, integra en develop y compila en la nube",
        "lanza tres agentes cuando yo te diga, integra en develop y compila en la nube", "mañana lanza tres agentes, integra en develop y compila en la nube",
        "lanza mañana tres agentes, integra en develop y compila en la nube", "si falla el build lanza tres agentes, integra en develop y compila en la nube",
        "cuando termine el agente del login lanza tres agentes, integra en develop", "lanza tres agentes, integra en develop, pero pregúntame antes de lanzarlos",
        "lanza tres agentes, integra en develop, pero muéstrame el plan antes de empezar", "si te digo que sí lanzas tres agentes, los integras en develop",
        "espera mi ok y lanza tres agentes, integra en develop", "lanza tres agentes, integra en main. Pregúntame antes de hacer nada",
        "lanza tres agentes, integra en main. Pregúntame antes de hacer cualquier cosa", "lanza tres agentes, integra en main. Pregúntame antes de partir",
    ], "-");
    each(seen, "", &["si puedes lanza 3 agentes, integra en develop", "cuando puedas lanza 3 agentes e integra en develop", "sí, lanza 3 agentes, integra en develop",
        "sí lanza 3 agentes e integra en develop", "si dale, lanza 3 agentes, integra en develop"], "3 develop");
}

// ---- a question, the past, somebody else -----------------------------------------------------------------------------

#[test]
fn a_question_a_report_or_an_explanation_starts_nothing() {
    each(seen, "", &[
        "Ayer te pedí lanzar tres agentes, integrar sus cambios en main y compilar en la nube, ¿en qué quedó?",
        "ayer te pedi que lanzaras tres agentes, integra en main y compila en la nube", "te pedi lanzar tres agentes, integrar en main y compilar en la nube",
        "Ayer te pedí esto: lanza tres agentes, integra en main y compila en la nube", "Ayer te pedí esto. Lanza tres agentes, integra en main y compila en la nube. ¿En qué quedó?",
        "ayer te pedi:\nlanza tres agentes, integra en main y compila en la nube\n¿en que quedo?", "te he pedido lanzar tres agentes, integrar en main y compilar en la nube",
        "ya lanzaste tres agentes, integra en main y compila en la nube", "ya lanzaste los tres agentes e integraste en main y compilaste en la nube",
        "¿ya lanzaste tres agentes, integraste en main y compilaste en la nube?", "el encargo que lanzó tres agentes, integró en main y compiló en la nube",
        "el encargo que lanza tres agentes, integra en main y compila en la nube, ¿cómo va?", "me dijiste que ibas a lanzar tres agentes, integrar en main y compilar en la nube",
        "quedaste en lanzar tres agentes, integrar en main y compilar en la nube", "Juan me escribió: lanza tres agentes, integra en main y compila en la nube",
        "el README dice: lanza tres agentes, integra en main y compila en la nube", "por ejemplo: lanza tres agentes, integra en main y compila en la nube",
        "mira este mensaje: lanza tres agentes, integra en main y compila en la nube", "¿lanzo tres agentes, integro en main y compilo en la nube?",
        "¿lanza tres agentes, integra en main y compila en la nube?", "lanza tres agentes, integra en main y compila en la nube?",
        "¿cómo lanzo tres agentes, integras en main y compilas en la nube?", "como hago para lanzar tres agentes, integrar en main y compilar en la nube",
        "explicame como lanzar tres agentes, integrar en main y compilar en la nube", "quiero saber cómo lanzar tres agentes, integrar en main y compilar en la nube",
        "quiero saber si puedes lanzar tres agentes, integrar en main y compilar en la nube", "¿puedes explicarme cómo lanzar tres agentes, integrar en main y compilar en la nube?",
        "¿qué pasa si lanzas tres agentes, integras en main y compilas en la nube?", "que pasa si lanzas tres agentes, integras en main y compilas en la nube",
        "¿conviene lanzar tres agentes, integrar en main y compilar en la nube?", "¿debería lanzar tres agentes, integrar en main y compilar en la nube?",
        "¿se puede lanzar tres agentes, integrar en main y compilar en la nube?", "¿por qué lanzas tres agentes, integras en main y compilas en la nube?",
        "¿cuándo lanzas los tres agentes, integras en main y compilas en la nube?", "¿y si lanzas tres agentes, integras en main y compilas en la nube?",
        "mi script lanza tres agentes, integra en main y compila en la nube", "el flujo nocturno lanza tres agentes, integra sus cambios en main y compila en la nube",
        "cuando Aether lanza tres agentes, integra en main y compila en la nube, ¿gasta cuota?", "gracias por lanzar tres agentes, integrar en main y compilar en la nube",
        "mi plan es lanzar tres agentes, integrar en main y compilar en la nube", "voy a lanzar tres agentes, integrar en main y compilar en la nube",
        "antes de lanzar tres agentes, integra en main y compila en la nube", "quiero saber cómo van los agentes, integra en main y compila en la nube",
        "abre el agente del login, integra en main y compila en la nube", "abre la lista de agentes, integra en main y compila en la nube",
        "lanza el informe de los agentes, integra en main y compila en la nube", "lanza un build y dime qué agentes hay, integra en main",
        "por que lanzas tres agentes, integras en main y compilas en la nube", "imagina que lanzas tres agentes, integras en main y compilas en la nube",
        "si escribo lanza tres agentes, integra en main y compila en la nube no pasa nada", "la frase lanza tres agentes, integra en main y compila en la nube no se entiende",
        "no funciona lanza tres agentes, integra en main y compila en la nube", "crea un script que lanza tres agentes, integra en main y compila en la nube",
        "traduce al inglés: lanza tres agentes, integra en main y compila en la nube", "agrega al README: lanza tres agentes, integra en main y compila en la nube",
        "did you launch three agents, merge into main and build in the cloud?", "yesterday I asked you to launch three agents, merge them into main and build in the cloud",
        "how do I launch 3 agents, merge into main and build in the cloud?", "should I launch 3 agents, merge into main and build in the cloud?",
        "lanza tres agentes, integra en main y compila en la nube. ¿Qué te parece este mensaje?", "lanza tres agentes, integra en main y compila en la nube. ¿Ya lo hiciste?",
        "lanza tres agentes, integra en main y compila en la nube. ¿Qué significa?", "queria que lanzaras tres agentes, integra en main y compila en la nube",
        "Juan dice que lancemos tres agentes, integra en main y compila en la nube", "Ayer te pedí esto. Lanza tres agentes, integra en main y compila en la nube",
        "Juan me mandó esto. Lanza tres agentes, integra en main y compila en la nube", "lanza tres agentes, a lo mejor compila en la nube",
    ], "-");
}

#[test]
fn a_polite_request_is_an_order_and_a_later_question_undoes_nothing() {
    each(seen, "", &[
        "¿puedes lanzar tres agentes para esto, integrar en develop y compilar en la nube?", "puedes lanzar 3 agentes, integrar en develop y compilar en la nube?",
        "¿Podrías lanzar tres agentes, integrar todo en develop y compilar en la nube?", "¿me puedes lanzar tres agentes, integrar en develop y compilar en la nube?",
        "hola, ¿puedes lanzar 3 agentes, integrar en develop y compilar en la nube, porfa?", "puedes lanzar 3 agentes para esto? integra en develop y compila en la nube",
        "¿me lanzas tres agentes para esto, integras en develop y compilas en la nube?", "me lanzas 3 agentes, los integras en develop y compilas en la nube porfa",
        "¿lanzas tres agentes para esto, integras en develop y compilas en la nube?", "¿me lanzas tres agentes para esto? Integra en develop y compila en la nube.",
        "can you launch 3 agents, merge them into develop and build in the cloud?", "could you please launch 3 agents, merge into develop and build in the cloud?",
        "I want you to launch 3 agents, merge them into develop and build in the cloud",
        "Lanza tres agentes para esto, integra en develop y compila en la nube. ¿Te queda claro?", "Lanza tres agentes para esto, integra en develop y compila en la nube, ¿te parece?",
        "lanza 3 agentes, integra en develop y compila en la nube, ok?", "lanza 3 agentes, integra en develop y compila en la nube, dale?",
        "lanza 3 agentes, integra en develop y compila en la nube ¿cuánto se demora?", "lanza 3 agentes, integra en develop y compila en la nube\n¿me entiendes?",
        "¿cómo vas? lanza tres agentes, integra en develop y compila en la nube", "¿Ya terminaste lo de ayer? Lanza tres agentes, integra en develop y compila en la nube",
    ], "3 develop build cloud");
    table(seen, &[
        ("¿te encargas de arreglar el login e integrar en develop?", "n develop"),
        ("¿te encargas del login? integra en develop", "n develop"),
        ("si te encargas del login yo hago los ajustes", "-"),
        ("¿quién se encarga del login?", "-"),
        ("no te encargues del login, integra en develop", "-"),
        ("el login está roto, lanza un agente que lo arregle e integra en develop", "1 develop"),
        ("ayer fallaron las pruebas, lanza dos agentes que las arreglen, integra en develop", "2 develop"),
        ("hay un bug en el login lanza un agente que lo arregle e integra en develop", "1 develop"),
        ("para el login lanza dos agentes, integra en develop", "2 develop"),
        ("aether lanza tres agentes, integra en develop", "3 develop"),
        ("bro porfa lanza tres agentes, integra en develop", "3 develop"),
        ("como te dije, lanza tres agentes, integra en develop", "3 develop"),
        ("lanza 3 agentes para lo que te pedí, integra en develop", "3 develop"),
        ("la app se cae al abrir, lanza un agente e integra en develop", "1 develop"),
    ]);
}

// ---- who it is said to -----------------------------------------------------------------------------------------------

#[test]
fn after_the_task_of_an_agent_aether_is_told_again() {
    table(seen, &[
        ("lanza un agente que haga el login y luego integra en develop", "1 develop"),
        ("lanza un agente que corrija el login y luego integra en develop", "1 develop"),
        ("lanza un agente que escriba las pruebas y después integra en develop", "1 develop"),
        ("lanza un agente que resuelva el choque y despues integra en develop", "1 develop"),
        ("lanza un agente que haga el login e integra en develop", "1 develop"),
        ("lanza un agente que corrija el login y integra en develop y compila en la nube", "1 develop build cloud"),
        ("lanza un agente que haga el login y cuando termine integra en develop", "1 develop"),
        ("lanza un agente que haga el login, cuando termine intégralo en develop y compila en la nube", "1 develop build cloud"),
        ("lanza un agente que revisa el login y luego integra en develop", "1 develop"),
        ("lanza un agente que revisa el login y al final integra en develop", "1 develop"),
        ("lanza un agente que revisa el login y cuando esté integra en develop", "1 develop"),
        ("lanza tres agentes que arreglen el login los ajustes y los temas y cuando estén integra todo en develop", "3 develop"),
        ("lanza tres agentes que arreglen el login los ajustes y los temas integra todo en develop y compila en la nube", "3 develop build cloud"),
        ("lanza un agente para corregir el login y luego integra en develop", "1 develop"),
        ("quiero lanzar un agente para corregir el login y luego integrar en develop", "1 develop"),
        ("quiero que lances un agente que haga el login y luego integres en develop", "1 develop"),
        ("lanza un agente que haga el login y después lo integras en develop", "1 develop"),
        ("lanza tres agentes para estas funcionalidades y que integres todo en develop cuando terminen", "3 develop"),
        ("lanza un agente para la pantalla y integra en develop", "1 develop"),
        ("lanza dos agentes, uno que haga el login y otro que haga los temas, y luego integra en develop", "2 develop"),
        ("launch an agent that fixes the login and then merge into develop", "1 develop"),
        ("lanza 3 agentes, que cada uno haga una de estas tareas, integra todo en develop", "3 develop"),
        ("lanza 2 agentes, parte de main e integra en develop", "2 develop"),
    ]);
    each(seen, "", &[
        "lanza un agente que revisa y compila la app", "lanza un agente que revisa el código, compila la app y integra main en develop",
        "lanza un agente que revise el login y lo integre en main", "lanza tres agentes que arreglen esto e integren sus cambios en main",
        "lanza un agente para revisar el login, integrar en main y compilar en la nube", "lanza un agente para que integre en main y compile en la nube",
        "launch an agent to merge everything into main and build in the cloud", "lanza un agente que investigue cómo compila en la nube",
        "lanza un agente que arregle el script que integra en main y compila en la nube", "lanza un agente: integra en main y compila en la nube",
        "lanza un agente con esta tarea: integra en main y compila en la nube", "lanza un agente con el prompt integra en main y compila en la nube",
        "lanza un agente y dile que integre en main y compile en la nube", "lanza un agente. Su tarea es integrar en main y compilar en la nube",
        "lanza dos agentes; el primero integra en main y el segundo compila en la nube", "lanza un agente (integra en main y compila en la nube)",
        "lanza 3 agentes. Cada uno trabaja en su rama e integra en main", "lanza 3 agentes, Juan revisa e integra en main", "lanza un agente que, cuando termine, integra en main",
        "lanza un agente para arreglar el login y luego integrar en main",
    ], "-");
    // Somebody else does it, or they do.
    each(seen, "lanza 3 agentes para esto, compila en la nube", &[" y Juan integra en main", ", el CI integra en main", " y yo integro en main", ", déjame integrar a mí en main",
        " y luego yo integro en main"], "3 ? build cloud");
}

#[test]
fn an_order_is_read_in_the_ways_people_write_it() {
    table(seen, &[
        ("encárgate de integrar todo en develop y compilar en la nube", "n develop build cloud"),
        ("lanzar 3 agentes para esto, integrar en develop y compilar en la nube", "3 develop build cloud"),
        ("lanza 3 agentes para esto, luego integrar en develop y compilar en la nube", "3 develop build cloud"),
        ("necesito 3 agentes para esto, que integres en develop y compiles en la nube", "3 develop build cloud"),
        ("necesito que lances 3 agentes, que integres lo que hagan en develop y que compiles en la nube", "3 develop build cloud"),
        ("lanza 3 agentes, integra en develop, que compile en la nube", "3 develop build cloud"),
        ("lanza 3 agentes, integra en develop y que se compile en la nube", "3 develop build cloud"),
        ("lanza 3 agentes, integra en develop y que no compile", "3 develop"),
        ("lanza 3 agentes. Cuando terminen: integra en develop y compila en la nube", "3 develop build cloud"),
        ("por favor lanza 3 agentes,integra en develop,compila en la nube", "3 develop build cloud"),
        ("LANZA 3 AGENTES, INTEGRA EN DEVELOP Y COMPILA EN LA NUBE", "3 develop build cloud"),
        ("lanza un par de agentes, integra en develop", "2 develop"),
        ("lanza 3 agentes, integra todo, en develop", "3 develop"),
        ("lanza 3 agentes, pasa todo a develop", "3 develop"),
        ("lanza 3 agentes y ponlo todo en develop", "3 develop"),
        ("lanza 3 agentes, haz merge a develop y haz el build en la nube", "3 develop build cloud"),
        ("lanza 3 agentes, merge a develop y build en la nube", "3 develop build cloud"),
        ("lanza 3 agentes en este proyecto, integra en develop", "3 develop"),
        ("en voyxbus lanza 3 agentes, integra en develop", "3 develop"),
        ("en voyxbus: lanza 3 agentes, integra en develop", "3 develop"),
        ("lanza 3 agentes con codex, integra en develop y compila en la nuve", "3 develop build cloud"),
        ("lanza 3 agentes, déjalo en su rama", "3 apart"),
        ("lanza 3 agentes, déjalo todo en su propia rama y compila aca", "3 apart build pc"),
        ("lanza 3 agentes, no integres, solo compila en la nube", "3 apart build cloud"),
    ]);
}

/// A panic here would take the chat with it.
#[test]
fn nothing_that_is_typed_breaks_the_reader() {
    const WORDS: &str = "lanza lances lanzar 3 un agentes agente que para integra integres integrar integralo compila compile compilar en a de la el develop main rama nube pc cuando si no ni sin con mi \
        ok antes despues luego al final por te me se yo digo avisame preguntame vayas termine terminen todo solo menos vez espera hasta mañana esta noche las 5 puedes queria como dile otro uno sigue \
        cancela encargo del login lo 1 sí dale llevalos comprobar merge push the to build when ñ - > $ ( ) ¿ « » ` \" … 1,5 a,b";
    const PAUSES: [&str; 13] = [" ", " ", " ", " ", " ", " ", "", ", ", ". ", "\n", ": ", "? ", "\n\n- "];
    let (words, titles, mut seed) = (WORDS.split_whitespace().collect::<Vec<_>>(), titles(), 7u64);
    let mut any = |many: usize| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) as usize % many };
    for _ in 0..300 {
        let text: String = (0..=any(14)).map(|_| format!("{}{}", words[any(words.len())], PAUSES[any(PAUSES.len())])).collect();
        std::panic::catch_unwind(|| {
            let _ = (read(&text), changed(&text), say(&text, &titles), named(&text, &titles));
            answers(&text, &[&target(), &place(), &unchecked(), &strays(), &go_ahead(), &stuck()], &branches());
        }).unwrap_or_else(|_| panic!("{text:?}"));
    }
}

// ---- what is theirs --------------------------------------------------------------------------------------------------

#[test]
fn only_what_they_typed_themselves_counts() {
    table(seen, &[
        ("- login\n- ajustes\n- temas\nLanza tres agentes para esto, integra en develop y compila en la nube", "3 develop build cloud"),
        ("- login\n- ajustes\n- temas\n\nLanza tres agentes para esto.\nIntegra en develop.\nCompila en la nube.", "3 develop build cloud"),
        ("1. arreglar el login que falla con cuentas nuevas\n2. que los ajustes se guarden al cerrar la ventana\n3. temas claro y oscuro\n\nlanza 3 agentes, integra en develop y compila en la nube", "3 develop build cloud"),
        ("Hay que hacer esto:\n- login\n- ajustes\nLanza dos agentes, integra en develop", "2 develop"),
        ("El login falla con las cuentas nuevas y nadie puede entrar desde ayer.\nLos ajustes no se guardan al cerrar la ventana y se pierden.\nLos temas se ven mal en oscuro.\nLanza tres agentes para esto, integra en develop y compila en la nube", "3 develop build cloud"),
        ("Hola bro\nlanza 3 agentes para esto\nintegra en develop\ny compila en la nube", "3 develop build cloud"),
        ("> Login\n> Ajustes\nLanza dos agentes para esto e integra en develop", "2 develop"),
        ("Estas son las tareas:\n- login\n- ajustes\n- temas\nlanza un agente por cada una, integra en develop y compila en la nube", "n develop build cloud"),
        ("Lanza 3 agentes para:\n1. Arreglar el login\n2. Mejorar los ajustes\n3. Temas oscuros\n\nIntegra en develop y compila en la nube cuando terminen", "3 develop build cloud"),
        ("Lanza 3 agentes para estas funcionalidades:\nLogin con Google\nAjustes que se guarden\nTema oscuro\nIntegra todo en develop y compila en la nube", "3 develop build cloud"),
        ("Lanza tres agentes para esto, integra en develop y compila en la nube\n\nEl login falla con cuentas nuevas y hay que revisar el flujo completo antes del viernes, con todas las pruebas.\n\nLos ajustes no se guardan. Los temas se ven mal en oscuro. Integra todo en main cuando quieras.", "3 develop build cloud"),
        ("lanza 2 agentes con esto:\nLogin nuevo\nAjustes\nIntegra en develop y compila en la nube", "2 develop build cloud"),
        ("lanza 2 agentes, integra en develop\n---\nIntegra todo en main y compila en la nube", "2 develop"),
    ]);
    each(seen, "", &[
        "> Lanza tres agentes, integra en main y compila en la nube\n¿esto ya quedó hecho?", "> Lanza tres agentes, integra en main y compila en la nube\n\ndale",
        "  > Lanza tres agentes, integra en main y compila en la nube", "> Lanza tres agentes\n> integra en main\nsigue",
        "Lanza tres agentes, integra sus cambios en main y compila en la nube.\nEl login va primero porque es lo que más usan y lleva roto una semana entera.\nLos temas pueden esperar hasta que el resto esté probado por el equipo.\n¿Qué te parece este mensaje?",
        "Lanza tres agentes, integra sus cambios en main y compila en la nube.\nEl login va primero.\n¿esto ya quedó hecho?",
        "Resume esto:\n- uno\n- dos\nLanza tres agentes, integra en main y compila en la nube",
        "¿Qué opinas de este texto?\n\nLanza tres agentes para el login, integra en main y compila en la nube.",
        "Mira lo que me llegó:\nLanza tres agentes, integra en main y compila en la nube",
        "# Plan\n\n- login\n- ajustes\n\nLanza tres agentes para esto, integra en main y compila en la nube",
        "```\nLanza tres agentes, integra en main y compila en la nube\n```", "dice «lanza tres agentes, integra en main y compila en la nube» y no entiendo",
        "el botón dice \"lanza tres agentes, integra en main y compila en la nube\"", "lee esto\nLanza tres agentes, integra en main y compila en la nube",
        "te pego lo que dijo el otro chat\nLanza tres agentes, integra en main y compila en la nube", "## Plan\nLanza tres agentes, integra en main y compila en la nube",
        "lanza 2 agentes con este brief\n\nIntegra todo en main\nCompila en la nube", "lanza 2 agentes con esto:\n\nLogin nuevo. Integra en main. Compila en la nube.",
        "Hola Diego:\n\nLanza 3 agentes, integra en main y compila en la nube.\n\nSaludos,\nJuan", "› Lanza 3 agentes, integra en main y compila en la nube", "$ lanza 3 agentes, integra en main",
        // Nobody types that much: what it ends with was not read.
        &format!("lanza 3 agentes, integra en main. {}", "El login falla con cuentas nuevas. ".repeat(400)),
    ], "-");
}

#[test]
fn a_push_is_noted_and_never_guessed() {
    each(seen, "lanza 3 agentes, integra en develop ", &[
        "y haz push", ", haz push", "y hazle push", "y luego haz push a develop", "y súbelo a GitHub", "y sube los cambios a github", "y publica la rama",
        "y pushea", "y pushéalo", "y después haz un push", "and push", ", push it", "y abre un PR", "y crea el pull request",
    ], "3 develop push");
    each(seen, "lanza 3 agentes, integra en develop ", &[
        ", no hagas push", "sin push", "sin hacer push", "y no lo subas a github", "y no publiques nada", "pero no pushees", ", nada de push", "don't push",
        ", haz push cuando yo te diga", ", ¿haces push también?", ", no hace falta que hagas push",
    ], "3 develop");
    table(seen, &[
        ("lanza 3 agentes, integra en develop y haz push cuando yo te diga", "3 develop ask-land"),
        ("lanza un agente que publique la rama, integra en develop", "1 develop"), ("lanza 3 agentes, integra en develop y sube el volumen", "3 develop"),
        ("lanza 3 agentes, sube todo a develop", "3 develop"),
    ]);
}

// ---- an order that is going ------------------------------------------------------------------------------------------

#[test]
fn what_they_type_changes_an_order_that_is_going() {
    table(changed, &[
        ("mejor integra en main", "main"), ("mejor intégralo en main", "main"), ("integra todo en develop", "develop"), ("déjalo en su rama", "apart"),
        ("dejalo en una rama aparte", "apart"), ("mejor no integres", "apart"), ("ya no integres nada", "apart"), ("no hace falta que integres", "apart"),
        ("quiero que lo integres en main", "main"), ("¿puedes integrarlo en main?", "main"), ("¿me lo integras en main?", "main"), ("al final déjalo todo en develop", "develop"),
        ("mejor en main", "main"), ("mejor a develop", "develop"), ("que quede en develop", "develop"), ("rama destino: main", "main"), ("pásalo a main", "main"),
        ("compílalo en este pc", "pc build"), ("compila en la nube", "cloud build"), ("compila", "build"), ("ya no compiles", "no-build"), ("no compiles", "no-build"),
        ("no hace falta que compiles", "no-build"), ("sin compilar", "no-build"), ("no quiero que compiles nada", "no-build"), ("en la nube mejor", "cloud"),
        ("mejor en este pc", "pc"), ("en la nube", "cloud"), ("aqui mejor porfa", "pc"), ("que sea en la nube", "cloud"), ("corre las pruebas en la nube", "cloud"),
        ("no, mejor en este pc", "pc"), ("compila en la nube, no aquí", "cloud build"), ("integra en main y compila en este pc", "main pc build"),
        ("integra en develop y ya no compiles", "develop no-build"), ("better in the cloud", "cloud"), ("merge it into main", "main"), ("don't build", "no-build"),
        ("compila en la nube o en este pc", "build"), ("hazlo en la nube", "cloud"), ("usa la nube", "cloud"), ("compila en mi compu", "pc build"), ("que quede en main", "main"),
        ("integra en develop, no en main", "develop"), ("olvida lo de integrar", "apart"), ("cancela la compilación", "no-build"), ("avísame cuando termine y no integres", "apart"),
        ("sí, integra en main", "main"), ("ya revise, puedes integrar en main", "main"), ("cuando los 3 agentes terminen integra en main", "main"), ("aquí no", "cloud"), ("en la nube no, aquí", "pc"),
    ]);
    table(changed, &[
        ("no integres todavía", "+land"), ("no integres todavia", "+land"), ("todavía no integres", "+land"), ("aún no integres", "+land"), ("espera, no integres todavía", "+land"),
        ("pregúntame antes de integrar", "+land"), ("avísame antes de integrar", "+land"), ("antes de integrar me preguntas", "+land"), ("no integres sin preguntarme", "+land"),
        ("no integres hasta que yo te diga", "+land"), ("no integres en main sin mi ok", "+land"), ("integra cuando yo te diga", "+land"), ("no integres en main", "+land"),
        ("integra en main cuando yo te diga", "main +land"), ("no compiles todavía", "+check"), ("pregúntame antes de compilar", "+check"), ("no compiles sin avisarme", "+check"),
        ("compila cuando yo te diga", "build +check"), ("pregúntame antes", "+check +land"), ("espera mi ok", "+check +land"), ("no compiles en la nube", "pc no-build"), ("no compiles aquí, compila en la nube", "cloud build"),
        ("no toques main", "+land"), ("no en la nube", "pc"), ("mejor no en main", "+land"), ("en main no", "+land"), ("en main todavía no", "+land"),
        ("avísame cuando vayas a integrar", "+land"), ("yo te digo cuándo integrar", "+land"), ("avísame antes de cualquier cosa", "+check +land"), ("no hace falta que me preguntes antes de integrar", "-land"),
        ("ya no me preguntes", "-check -land"), ("no me preguntes", "-check -land"), ("no hace falta que me preguntes", "-check -land"), ("ya no esperes mi ok", "-check -land"),
        ("no me preguntes antes de integrar", "-land"), ("integra nomás cuando termine", "-land"), ("integra no más", "-land"), ("integra sin preguntarme", "-land"),
        ("intégralo cuando terminen", "-land"), ("integra nomas en develop", "develop -land"), ("compila nomás", "build -check"), ("compila sin preguntarme", "build -check"),
        ("integra de una", "-land"), ("integra altiro", "-land"), ("no necesitas preguntarme para compilar", "-check"), ("detente antes de integrar", "+land"), ("que no se integre en main", "+land"),
        ("no me preguntes por la compilacion, pero si antes de integrar", "-check +land"), ("preguntame antes de integrar pero no antes de compilar", "-check +land"),
    ]);
}

#[test]
fn what_is_not_plain_changes_nothing() {
    each(changed, "", &[
        "", "hola", "¿cómo va?", "como va el login", "¿integras en main?", "¿en qué rama lo integras?", "¿compilas en la nube?", "¿ya integraste en main?", "¿lo integro en main?",
        "ayer te pedí integrar en main", "te dije que integres en main", "ya integraste en main", "no olvides integrar en main", "no sé si integrar en main",
        "cuando integres en main avísame", "si integras en main avísame", "qué pasa si integras en main", "el login integra Stripe en main", "integra develop en main",
        "integra Stripe", "integra develop o main", "en develop o en main", "develop", "main", "en main el botón no funciona",
        "en la nube falla el login", "el login no funciona en la nube", "dile al agente del login que integre en main", "el agente del login integra en main",
        "> integra en main y compila en la nube", "> integra en main\n¿qué es esto?", "dice «integra en main»", "lanza 3 agentes, integra en main y compila en la nube",
        "usa otro modelo", "avísame cuando termines", "si tienes dudas pregúntame", "compila el informe de ventas", "integra los cambios de login",
        "mejor no", "no", "sí", "dale", "ok", "ya compila", "ya compila en la nube", "no compila", "el login no compila", "sigue sin compilar", "compila mal", "por que no compila",
        "creo que integra en main", "no integres el agente 2", "integra solo los temas en main", "cuando integres y compiles en la nube avisame", "cuando termine no integres",
        "no me preguntes por el login", "ya no me preguntes tanto", "no me avises cuando terminen", "preguntame si tienes dudas",
        "crea un script que lanza 3 agentes, integra en main y compila en la nube", "explicame que hace cuando integra en main y compila en la nube", "dile que integre en main",
        "me gusta cómo integra en main", "hazlo con 3 agentes, integra en main y compila en la nube", "verifica si compila en la nube", "a lo mejor en main", "creo que es mejor en main",
        "integra en main, es broma", "integra en main pero no todavía", "Juan dice que integremos, integra en main",
    ], "");
}

// ---- managing them ---------------------------------------------------------------------------------------------------

fn titles() -> Vec<(String, String)> {
    [("a", "Arreglar el login"), ("b", "Temas claro y oscuro"), ("c", "Ajustes de la cuenta"), ("d", "Ajustes del teclado")].map(|(id, title)| (id.to_owned(), title.to_owned())).to_vec()
}

fn said(text: &str) -> String { say(text, &titles()).map_or("-".to_owned(), |(say, whom)| format!("{say:?} {}", match whom { Whom::All => "all".to_owned(), Whom::One(id) => id, Whom::Any => "any".to_owned() })) }

#[test]
fn orders_are_managed_by_their_name() {
    table(said, &[
        ("pausa el encargo", "Pause any"), ("sigue con el encargo", "Resume any"), ("reanuda el encargo", "Resume any"), ("cancela el encargo", "Cancel any"),
        ("anula el encargo", "Cancel any"), ("aborta el encargo", "Cancel any"), ("descarta el encargo", "Cancel any"), ("como va el encargo", "How any"),
        ("cancela todos los encargos", "Cancel all"), ("¿cómo van los encargos?", "How all"), ("pausa los encargos porfa", "Pause all"), ("pausa todos los encargos", "Pause all"),
        ("pausa el encargo del login", "Pause a"), ("cancela lo del login", "Cancel a"), ("sigue con el encargo de los temas", "Resume b"), ("cómo va el encargo del login", "How a"),
        ("¿cómo va lo de los temas?", "How b"), ("sigue con lo del teclado", "Resume d"), ("cancela el encargo de los ajustes de la cuenta", "Cancel c"), ("pausa el encargo de arreglar el login", "Pause a"),
        ("cancela el encargo «Arreglar el login»", "Cancel a"), ("bro pausa porfa el encargo de los temas", "Pause b"), ("¿puedes pausar el encargo del login?", "Pause a"),
        ("quiero cancelar el encargo del tema oscuro", "Cancel b"), ("en qué va el encargo del login", "How a"), ("qué tal va el encargo del login", "How a"), ("muéstrame los encargos", "How all"),
        ("detén el encargo del login", "Pause a"), ("necesito pausar el encargo del login", "Pause a"), ("cómo vamos con el encargo", "How any"), ("estado de los encargos", "How all"),
    ]);
    each(said, "", &[
        "pausa", "sigue", "cancela", "cómo va", "no canceles el encargo", "te dejo un encargo", "pausa el encargo y cierra el agente", "cancela el encargo de login mañana",
        "crea un encargo", "termina el encargo", "termina el encargo del login", "cancela lo de los ajustes", "pausa el encargo de los ajustes", "cancela el encargo del informe",
        "cancela lo del informe", "cancela el login", "pausa el encargo del login y el de los temas", "no pauses lo del login", "¿cancelo el encargo?", "¿cancelaste el encargo?",
        "¿por qué cancelaste el encargo del login?", "cancela el encargo cuando termine", "si falla cancela el encargo", "sigue con el encargo y haz push", "ya no canceles lo del login",
        "pausa el encargo del login pero sigue con los temas", "cancela la compilación del encargo", "ayer te pedí cancelar el encargo", "> cancela el encargo", "en el encargo del login usa opus",
        "cómo va el login", "nunca canceles los encargos", "sigue sin el encargo del login", "cancela el encargo, claro",
        "cancela el encargo si falla", "pausa el encargo hasta mañana", "cancela el encargo, es broma", "cancela el encargo no", "cancela el otro encargo", "quería cancelar el encargo",
        "cancela el encargo del login y lanza otro", "pausa todos los encargos menos el del login", "sigue con el encargo pero sin compilar", "¿quieres que cancele el encargo?",
    ], "-");
    // With only one open, a bare word can be about it: whoever calls sees whether that was the matter.
    let one = &titles()[..1];
    for (text, verb) in [("pausa", Say::Pause), ("sigue", Say::Resume), ("cancela", Say::Cancel), ("cómo va", Say::How)] { assert_eq!(say(text, one), Some((verb, Whom::Any)), "{text}"); }
    assert_eq!(say("pausa el encargo del login", &[]), None, "there is none with that title");
}

#[test]
fn an_order_is_named_by_words_of_its_title() {
    let titles = titles();
    for (text, expected) in [
        ("en el login usa el botón azul", Some("a")), ("el tema oscuro se ve mal", Some("b")), ("agrega al encargo del teclado los atajos", Some("d")),
        ("los ajustes de la cuenta van en otra pantalla", Some("c")), ("LOGIN", Some("a")), ("el login y los temas", None), ("los ajustes", None), ("usa otro modelo", None),
        ("arregla la barra", None), ("quiero arreglar la barra", None), ("el encargo de la tarde", None), ("", None), ("el loginazo", None),
    ] { assert_eq!(named(text, &titles), expected, "{text}"); }
    let twins = [("1".to_owned(), "Login".to_owned()), ("2".to_owned(), "Login".to_owned())];
    assert_eq!(named("lo del login", &twins), None, "two with the same title");
}

// ---- answers ---------------------------------------------------------------------------------------------------------

fn question(asks: Asks, options: &[&str]) -> Question {
    Question { asks, text: String::new(), options: options.iter().map(|option| (*option).to_owned()).collect(), asked_ms: 1 }
}

fn target() -> Question { question(Asks::Target, &["develop", "main", "En una rama aparte"]) }
fn place() -> Question { question(Asks::Place, &["En la nube", "En este PC"]) }
/// The same question when the cloud cannot: the first option is another one.
fn elsewhere() -> Question { question(Asks::Place, &["En este PC", "Déjalo en su rama"]) }
fn unchecked() -> Question { question(Asks::Unchecked, &["Sí, sin comprobar", "No, déjalo en su rama"]) }
fn strays() -> Question { question(Asks::Strays, &["Sí, llévalos también", "No, déjalo en su rama"]) }
fn go_ahead() -> Question { question(Asks::GoAhead, &["Sí, hazlo", "No, déjalo en su rama"]) }
fn stuck() -> Question { question(Asks::Trouble, &["Inténtalo de nuevo", "Sigue sin ese agente", "Cancela el encargo"]) }

#[track_caller]
fn to(asked: &Question, texts: &[&str], expected: Option<Reply>) {
    for text in texts { assert_eq!(answers(text, &[asked], &branches()), [expected.clone()], "{text}"); }
}

/// Every option that an order offers is read as what it does, by its text and by its number, whatever its place in the list: the
/// words of one file and the reader of the other can only change together.
#[test]
fn each_option_that_is_offered_is_read_as_what_it_does() {
    let offers = |asks: Asks, (text, options): (String, Vec<String>), does: &[Option<Reply>]| {
        let asked = Question { asks, text, options, asked_ms: 1 };
        assert_eq!(asked.options.len(), does.len(), "{:?}", asked.options);
        for (at, (option, does)) in asked.options.iter().zip(does).enumerate() {
            let at = at + 1;
            to(&asked, &[option, &option.to_lowercase(), &format!("{option}."), &at.to_string(), &format!("la {at}"), &format!("opción {at}")], does.clone());
        }
    };
    let (cloud, here, apart) = (Some(Reply::Place(Place::Cloud)), Some(Reply::Place(Place::Here)), Some(Reply::Apart));
    offers(Asks::Place, says::which_place(), &[cloud.clone(), here.clone()]);
    // What could not be checked in one place may be done in the other, or wait for the same one.
    for (place, other, goes) in [(Place::Cloud, true, &here), (Place::Here, true, &cloud), (Place::Cloud, false, &cloud), (Place::Here, false, &here)] {
        offers(Asks::Place, says::check_it_elsewhere(place, "la nube no responde", other), &[goes.clone(), apart.clone()]);
    }
    offers(Asks::Target, says::which_branch(&["develop".to_owned(), "main".to_owned()]), &[Some(Reply::Branch("develop".into())), Some(Reply::Branch("main".into())), apart.clone()]);
    offers(Asks::Strays, says::with_strays("develop", 2), &[Some(Reply::Along), apart.clone()]);

    let grant = Grant { words: String::new(), later: Vec::new(), land: into("develop"), build: true, place: Some(Place::Cloud), unchecked: false, strays: false, holds: Vec::new(), then: String::new() };
    let hire = |title: &str| Hire { title: title.to_owned(), task: String::new(), after: Vec::new(), wish: Wish::default() };
    let order = Order::new("1", None, "Login y temas", "C:/repo", vec![hire("Login"), hire("Temas")], grant, 1);
    offers(Asks::Unchecked, says::nothing_checks_it(&order), &[Some(Reply::Unchecked), apart.clone()]);
    offers(Asks::GoAhead, says::their_yes(&order.steps[0]), &[Some(Reply::GoAhead), apart]);
    // The last one cancels the order, which is said to the order and is no answer.
    let trouble = [Some(Reply::Again(String::new())), Some(Reply::Without), None];
    for at in 0..order.steps.len() {
        for problem in [Problem::Fell, Problem::Short, Problem::Conflict, Problem::Failed] { offers(Asks::Trouble, says::stuck(&order, at, problem), &trouble); }
    }
    for question in [says::closed_by_the_user(&order.steps[0]), says::check_stopped(&order.steps[3])] {
        assert_eq!(say(&question.1[2], &[("1".to_owned(), order.title.clone())]), Some((Say::Cancel, Whom::Any)));
        offers(Asks::Trouble, question, &trouble);
    }
}

#[test]
fn a_short_answer_goes_to_its_question() {
    to(&target(), &["develop", "a develop", "en develop porfa", "déjalo en la rama develop", "1", "la 1"], Some(Reply::Branch("develop".into())));
    to(&target(), &["en una rama aparte", "aparte", "3", "déjalo en su propia rama", "déjalo en su rama", "en ninguna"], Some(Reply::Apart));
    to(&place(), &["en la nube", "compílalo en la nube", "1"], Some(Reply::Place(Place::Cloud)));
    to(&place(), &["en este pc", "aquí", "en mi PC porfa", "2"], Some(Reply::Place(Place::Here)));
    to(&stuck(), &["inténtalo de nuevo", "intentalo otra vez", "otra vez", "de nuevo", "1"], Some(Reply::Again(String::new())));
    to(&stuck(), &["otra vez se cayó", "sigue igual", "acéptalo"], None);
    to(&stuck(), &["intentalo de nuevo usando el reloj falso"], Some(Reply::Again("usando el reloj falso".into())));
    to(&stuck(), &["sigue sin ese agente", "sigue sin ese", "sáltalo", "2"], Some(Reply::Without));
}

/// Going on without checks, and taking along what others did, are permissions: going along with the question gives neither.
#[test]
fn a_permission_needs_its_own_words() {
    to(&unchecked(), &["sí, sin comprobar", "Sí, sin comprobar", "sin comprobar", "igual sin comprobar", "dale, sin comprobar", "sin pruebas", "déjalo sin comprobar", "hazlo igual, sin pruebas", "1", "la 1",
        "sigue sin comprobar", "sí, pero sin pruebas"], Some(Reply::Unchecked));
    to(&unchecked(), &["no, déjalo en su rama", "no", "2", "déjalo en su rama", "mejor no", "déjalo en su rama sin comprobar"], Some(Reply::Apart));
    to(&unchecked(), &["sí", "si dale", "dale", "ok", "hazlo", "igual", "ya", "bueno", "listo", "sí, hazlo", "adelante", "sin comprobar?", "sin comprobar en main cuando yo te diga", "no sin comprobar antes", "no hace falta comprobar", "nunca sin comprobar",
        "no lo dejes sin comprobar", "sigue igual", "la 1 no", "1 pero en main"], None);
    for asked in [go_ahead(), strays(), place(), stuck()] { to(&asked, &["sin comprobar", "sí, sin comprobar", "sigue sin comprobar"], None); }
    to(&strays(), &["llévalos", "llevalos también", "sí, llévalos", "Sí, llévalos también", "dale, llévalos", "1"], Some(Reply::Along));
    to(&strays(), &["no", "no los lleves", "no, déjalo en su rama", "déjalo en su rama", "2", "mejor no"], Some(Reply::Apart));
    to(&strays(), &["sí", "dale", "ok", "también", "todos", "igual", "hazlo", "sí, dale", "no en develop", "develop o main"], None);
    to(&strays(), &["en develop", "no, mejor en develop"], Some(Reply::Branch("develop".into())));
    // A yes and a no in one breath are neither.
    for asked in [go_ahead(), strays(), unchecked()] { to(&asked, &["no, sí", "sí, no", "no, dale", "no, hazlo"], None); }
    to(&target(), &["en main no", "develop no", "develop pero pregúntame antes", "main mañana"], None);
    // Two questions: a number is of neither, and a yes is only of the one that asks for a yes.
    assert_eq!(answers("1", &[&unchecked(), &go_ahead()], &branches()), [None, None]);
    assert_eq!(answers("sí", &[&unchecked(), &go_ahead()], &branches()), [None, Some(Reply::GoAhead)]);
    assert_eq!(answers("sí", &[&go_ahead(), &go_ahead()], &branches()), [None, None], "which one is not said");
}

#[test]
fn the_yes_they_wanted_to_give_is_a_bare_one() {
    to(&go_ahead(), &["sí", "si", "dale", "hazlo", "ya", "ok", "sí, hazlo", "ya dale", "adelante", "sí porfa", "dale no más", "okey", "por supuesto", "1"], Some(Reply::GoAhead));
    to(&go_ahead(), &["no", "no, déjalo en su rama", "déjalo en su rama", "mejor no", "2"], Some(Reply::Apart));
    to(&go_ahead(), &["todavía no", "sí, pero en main", "no sé", "¿sí?", "sí, mañana", "sí, cuando yo te diga", "espera", "¿qué hiciste?", "sí, pero no", "claro que no"], None);
}

/// What an option means is what it says, not its place in the list.
#[test]
fn the_number_of_an_option_is_what_that_option_says() {
    to(&elsewhere(), &["1", "la primera", "En este PC", "en este pc", "aquí"], Some(Reply::Place(Place::Here)));
    to(&elsewhere(), &["2", "Déjalo en su rama", "dejalo en su rama", "no"], Some(Reply::Apart));
    to(&place(), &["no", "sí", "dale", "déjalo en su rama"], None);
}

#[test]
fn two_questions_are_answered_at_once_and_nothing_else_is_an_answer() {
    let both = |text: &str| answers(text, &[&place(), &target()], &branches());
    assert_eq!(both("develop y en la nube"), [Some(Reply::Place(Place::Cloud)), Some(Reply::Branch("develop".into()))]);
    assert_eq!(both("en la nube"), [Some(Reply::Place(Place::Cloud)), None]);
    for text in ["¿qué hay en develop?", "compara develop con main", "develop o main", "revisa la nube", "no en develop", "cómo va", "1", "lanza otro agente en develop", "sí",
        "develop cuando yo te diga", "> develop", "«develop»"] {
        assert_eq!(both(text), [None, None], "{text}");
    }
    assert_eq!(answers("dale una mirada al login", &[&unchecked()], &branches()), [None]);
    to(&stuck(), &["inténtalo de nuevo cuando yo te diga", "no lo intentes de nuevo", "reintenta mañana"], None);
}

#[test]
fn an_action_the_user_keeps_is_not_delegated() {
    for own in ["yo integro", "integro yo", "el merge lo hago yo", "yo me encargo de integrar"] {
        allows(&format!("lanza 3 agentes y compila en la nube, {own}"), Some(3), Land::Apart, true, Some(Place::Cloud));
        assert_eq!(changes(own, &branches()).land, Some(Land::Apart), "{own}");
    }
    assert_eq!(changes("yo compilo", &branches()).build, Some(false));
    assert_eq!(changes("¿yo integro?", &branches()).land, None);
    assert_eq!(changes("«yo integro»", &branches()).land, None);
    assert_eq!(changes("si yo integro, ¿qué pasa?", &branches()).land, None);
    let held = read("lanza 3 agentes, integra en main solo si yo doy el ok").unwrap();
    assert!(held.holds.contains(&Hold::Land));
    assert!(read("no quiero que lances tres agentes, ni que integres en main").is_none());
}

#[test]
fn numeric_answers_must_be_plain_and_choose_an_offered_option() {
    let (_, options) = says::which_branch(&branches());
    let target = Question { asks: Asks::Target, text: String::new(), options, asked_ms: 1 };
    to(&target, &["4", "la 4", "opción 4"], Some(Reply::Apart));
    to(&target, &["0", "5", "4 o 1", "no la 1", "¿1?", "«1»", "\"1\"", "1.2", "1 si pasa"], None);
    to(&go_ahead(), &["«sí, hazlo»", "«1»", "no la 1", "1 o 2", "1 cuando yo te diga"], None);
    to(&go_ahead(), &["1", "opción 1"], Some(Reply::GoAhead));
    assert_eq!(answers("1", &[&go_ahead(), &target], &branches()), [None, None]);
}
