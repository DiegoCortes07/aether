//! What the words of a request ask of agents, and how the calls of the model attend it.
use super::*;
use serde_json::json;

fn call(tool: &str, args: serde_json::Value) -> Call { Call { tool: tool.into(), args } }

/// The reading of a request in a line: «launch 3 (a, b, c)», «any open», «one stop»; `-` when it asks nothing of agents.
fn read(request: &str) -> String {
    let family = |family: Option<Family>| match family { Some(Family::Launch) => "launch", Some(Family::Message) => "message", Some(Family::End) => "end", None => "any" };
    let asks: Vec<String> = asks(request).into_iter().map(|(_, asked)| match asked {
        Asked::One(of) => format!("one {}", family(of)),
        Asked::Several(s) => {
            let count = s.count.map_or("open".to_owned(), |n| n.to_string());
            let names = if s.names.is_empty() { String::new() } else { format!(" ({})", s.names.join(", ")) };
            format!("{}{} {count}{names}", if s.loose { "loose " } else { "" }, family(s.family))
        }
    }).collect();
    if asks.is_empty() { "-".into() } else { asks.join(" + ") }
}

#[track_caller]
fn expect(table: &[(&str, &str)]) {
    let wrong: Vec<String> = table.iter().filter(|(request, expected)| read(request) != *expected)
        .map(|(request, expected)| format!("{request}\n    read {} instead of {expected}", read(request))).collect();
    assert!(wrong.is_empty(), "{} of {} read wrong:\n{}", wrong.len(), table.len(), wrong.join("\n"));
}

/// The requests of 2026-12-22 that ended after the first agent.
#[test]
fn the_requests_that_were_left_half_done_ask_for_several_agents() {
    expect(&[
        ("deja nuevos agentes dentro de los proyectos del hackaton, para que vean que que otras cosas podemos implementar, mejoras que hagan UNICA las 3 soluciones", "any open"),
        ("dale, deja agentes para cada proyecto con lo que mencionaste, yo dejo a velero que es un agente de computer use", "any open"),
        ("Reparte entre los agentes de nube4-bot, nube4-panel-web y nube4-notas: revisar el informe", "any 3 (nube4-bot, nube4-panel-web, nube4-notas)"),
        ("mata todos los agentes", "end open"),
        ("y los otros agentes?", "any open"),
        ("elimina todos los agentes", "end open"),
        ("oculta los agentes terminados", "end open"),
        ("mata todas las sesiones antiguas de agentes", "end open"),
        ("mata los agentes de la base de datos", "end open"),
        ("cierra las sesiones de nube4-bot y nube4-notas", "end 2 (nube4-bot, nube4-notas)"),
        ("los que se quedaron sin espacio, diles que continúen", "message open"),
        ("quiero dejar 2 agentes trabajando en aether, el primero debe implementar el informe", "any 2"),
    ]);
}

#[test]
fn a_number_a_place_or_a_list_says_how_many() {
    expect(&[
        ("lanza 3 agentes", "launch 3"),
        ("lanza tres agentes en paralelo", "launch 3"),
        ("deja agentes en los 3 proyectos", "any 3"),
        ("deja un agente en cada proyecto", "any open"),
        ("deja un agente en cada uno", "any open"),
        ("deja uno en cada proyecto", "any open"),
        ("deja un agente en cada uno de los 3 proyectos", "any 3"),
        ("en los 3 proyectos deja un agente revisando los tests", "any 3"),
        ("para cada proyecto crea un agente que lo revise", "launch open"),
        ("lanza un agente en ambos repos", "launch 2"),
        ("lanza 2 agentes por proyecto", "launch open"),
        ("lanza 2 agentes en cada uno de los 3 proyectos", "launch 6"),
        ("2 agentes en cada uno de los 3 proyectos", "any 6"),
        ("lanza agentes en nube4-bot, nube4-notas y nube4-panel-web con gpt-6.3-astra y esfuerzo alto", "launch 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("lanza un agente en nube4-bot, nube4-notas y nube4-panel-web, todos con gpt-6.3-astra", "launch 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("lanza agentes en los 3 proyectos: nube4-bot, nube4-notas y nube4-panel-web", "launch 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("lanza agentes en los 3 proyectos (nube4-bot, nube4-notas, nube4-panel-web)", "launch 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("lanza un agente en nube4-bot y otro en nube4-notas", "launch 2 (nube4-bot, nube4-notas)"),
        ("lanza un agente para el frontend y otro para el backend", "launch 2"),
        ("lanza un agente para revisar el README y otro para los tests", "launch 2"),
        ("lanza un agente para escribir un test y otro para revisar la doc", "launch 2"),
        ("lanza un agente en nube4-bot y otro que revise los tests", "launch 2"),
        ("lanza un agente en nube4-bot y además otro en nube4-notas", "launch 2"),
        ("lanza una sesión en nube4-bot y otra en nube4-notas", "launch 2 (nube4-bot, nube4-notas)"),
        ("can you launch an agent in nube4-bot and another one in nube4-notas", "launch 2 (nube4-bot, nube4-notas)"),
        ("deja un agente en nube4-bot arreglando el login y otro en nube4-notas con los tests", "any 2"),
        ("lanza uno que revise el README, otro que revise los tests y otro que revise la doc", "launch 3"),
        ("lanza 3 agentes, uno en A, otro en B y otro en C", "launch 3 (A, B, C)"),
        ("lanza 3 agentes: uno en A, otro en B y otro en C", "launch 3 (A, B, C)"),
        ("lanza 2 agentes en aether y 3 en velero", "launch 5 (aether, velero)"),
        ("crea 2 agentes en el repo, cada uno con su trabajo", "launch 2"),
        ("crea un agente por cada error del log", "launch open"),
        ("abre una misión en cada repo", "launch open"),
        ("quiero 3 agentes trabajando en paralelo", "any 3"),
        ("deja corriendo 3 agentes", "any 3"),
        ("pon a trabajar 3 agentes en nube4-bot", "any 3"),
        ("quiero que haya un agente en cada proyecto", "any open"),
        ("quiero que 3 agentes revisen los 2 repos", "any 3"),
        ("haz que 2 agentes prueben la web", "any 2"),
        ("usa 3 agentes para revisar el repo", "any 3"),
        ("quiero que lances 2 agentes en aether", "launch 2"),
        ("¿puedes dejar agentes en A y B?", "any 2 (A, B)"),
        ("ponme 2 agentes a revisar los 3 repos", "any 2"),
        ("lanza los 3", "launch 3"),
        ("agrega 2 agentes más", "any 2"),
        ("sigue con los otros dos", "any 2"),
        ("faltan los otros dos", "any 2"),
        ("faltan los otros agentes", "any open"),
        ("te faltaron 2 agentes", "any 2"),
        ("todavía faltan los otros dos", "any 2"),
        ("¿y los que faltan?", "any open"),
        ("sí, los otros dos", "any 2"),
        ("lanza los agentes que faltan", "launch open"),
        ("¿y los demás?", "any open"),
        ("¿y los otros dos?", "any 2"),
        ("¿y los agentes de nube4-notas y nube4-panel-web?", "any 2 (nube4-notas, nube4-panel-web)"),
        ("start 3 agents in nube4-bot, nube4-notas and nube4-panel-web", "launch 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("launch an agent in each project", "launch open"),
        ("launch one agent per project", "launch open"),
        ("inicia un agente para nube4-bot, uno para nube4-notas y uno para nube4-panel-web", "launch 3"),
        ("abre un agente de tests y uno de docs", "launch 2"),
        ("lanza el agente de nube4-bot y el de nube4-notas", "launch 2 (nube4-bot, nube4-notas)"),
        ("lanza el agente de la web y el de la app", "launch 2"),
        ("lanza el agente de la web, el de la app y el de datos", "launch 3"),
        ("¿me lanzas el agente de la web y el de la app?", "launch 2"),
        ("vuelve a lanzar los 3 agentes", "launch 3"),
        ("relanza los agentes que murieron", "launch open"),
        ("¿me lanzas un agente en cada proyecto?", "launch open"),
        ("¿me dejas agentes en los 3 proyectos?", "any 3"),
        ("divide esto entre dos agentes", "any 2"),
        ("divide el trabajo en 3 agentes", "any 3"),
        ("¿puedes repartir las tareas en dos agentes?", "any 2"),
        ("send agents to the 3 projects", "any 3"),
        ("i need 3 agents on this", "any 3"),
        ("can you launch two agents to review the repo", "launch 2"),
        ("reanuda las 3 sesiones", "launch 3"),
        ("quiero que dejes agentes para competir en cada una de las categorías, un agente en cada categoría", "any open"),
        ("aether lanza 3 agentes", "launch 3"),
        // Without a verb, when it says no more.
        ("un agente en app-web y otro en app-movil", "any 2"),
        ("un agente para app-web y otro para app-movil, los dos con codex", "any 2"),
        ("agente en app-web, en app-movil y en app-datos", "any 3"),
        ("un agente por proyecto", "any open"),
        ("¿me pones dos agentes en app-web?", "any 2"),
        ("sí, ábrelos", "loose launch open"),
        ("si abrelos", "loose launch open"),
        // A word between the order and its agents, and what is typed without accents or in one word.
        ("lanza también 3 agentes", "launch 3"),
        ("lanza de una vez los otros dos", "launch 2"),
        ("ahora si lanza los 3 agentes", "launch 3"),
        ("reanuda las 2 misiones de ayer", "launch 2"),
        // The second one comes after the brief of the first.
        ("manda un agente a nube4-bot para que arregle el login y otro a nube4-notas para que haga los tests", "any 2"),
        ("lanza un agente con codex en nube4-bot para el login y otro en nube4-notas para los tests", "launch 2"),
        ("deja un agente en nube4-bot viendo el login y uno en nube4-notas viendo los tests", "any 2"),
        ("quiero un agente arreglando un error del login y otro haciendo los tests", "any 2"),
        ("lanza un agente para arreglar el login y otro que haga los tests", "launch 2"),
    ]);
}

#[test]
fn messages_and_stops_for_several_agents_count_too() {
    expect(&[
        ("diles que paren", "message open"),
        ("diles a los 3 agentes que hagan commit", "message 3"),
        ("pregunta a los agentes si terminaron", "message open"),
        ("pídele a cada agente un resumen", "message open"),
        ("encárgale a los 3 agentes que revisen los tests", "any 3"),
        ("dile a nube4-bot y a nube4-notas que hagan commit", "message 2 (nube4-bot, nube4-notas)"),
        ("dile a nube4-bot, nube4-notas y nube4-panel-web que hagan commit", "message 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("dile al agente de nube4-bot y al de nube4-notas que hagan commit", "message 2 (nube4-bot, nube4-notas)"),
        ("manda este aviso a nube4-bot, nube4-notas y nube4-panel-web: paren", "any 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("mátalos", "end open"),
        ("para los agentes", "end open"),
        ("ok, para todos los agentes", "end open"),
        ("detén los 2 agentes de codex", "end 2"),
        ("mata todos los agentes menos el de nube4-bot", "end open"),
        ("mata todos menos el de nube4-bot", "end open"),
        ("cierra el agente de nube4-bot y el de nube4-notas", "end 2 (nube4-bot, nube4-notas)"),
        ("cierra el de nube4-bot, el de nube4-notas y el de nube4-panel, por favor", "end 3 (nube4-bot, nube4-notas, nube4-panel)"),
        ("stop the agent in nube4-bot and the one in nube4-notas", "end 2 (nube4-bot, nube4-notas)"),
        ("tell the agents to stop", "message open"),
        ("ask both agents for a status", "message 2"),
        ("stop all agents", "end open"),
        ("avisa a los agentes de nube4-bot y nube4-notas que paren", "message 2 (nube4-bot, nube4-notas)"),
        ("mándales el informe a los 3 agentes", "any 3"),
        ("envíales el resumen", "any open"),
        ("mata a los agentes de los 3 proyectos", "end 3"),
        ("cierra el agente de la web y el de la app", "end 2"),
        ("dile al agente de la web y al de la app que paren", "message 2"),
        ("mata ya los 3 agentes", "end 3"),
        ("cierra el de nube4-bot y el de nube4-notas porfavor", "end 2 (nube4-bot, nube4-notas)"),
        ("cierra los 2 agentes y después el servidor", "end 2"),
    ]);
}

#[test]
fn one_agent_is_one_whatever_its_brief_counts() {
    expect(&[
        ("crea un agente que revise el README", "one launch"),
        ("crea un agente para revisar el menú y la barra", "one launch"),
        ("crea un agente con la tarea «lee el menú y dame ideas»", "one launch"),
        ("¿puedes crear un agente para revisar el README?", "one launch"),
        ("crea un agente que arregle el bug y revise los tests", "one launch"),
        ("lanza un agente que revise los 3 proyectos", "one launch"),
        ("lanza un agente para los 3 proyectos", "one launch"),
        ("lanza un agente para revisar los 3 proyectos", "one launch"),
        ("para los 3 proyectos, crea un agente que los revise", "one launch"),
        ("crea un agente que revise el README y otro archivo", "one launch"),
        ("crea un agente que compare un archivo y otro de tests", "one launch"),
        ("crea un agente que haga 2 commits en cada repo", "one launch"),
        ("lanza un agente en backend y frontend", "one launch"),
        ("lanza un agente, en los 3 proyectos hay que revisar los tests", "one launch"),
        ("lanza un agente en el proyecto de los 3 módulos", "one launch"),
        ("lanza un agente en nube4-bot, y revisa nube4-notas", "one launch"),
        ("lanza un agente en nube4-bot y dile que revise los 3 tests", "one launch"),
        ("lanza otro agente", "one launch"),
        ("crea un agente, uno para los tests", "one launch"),
        ("mata el agente de la web, el de la app ya terminó", "one end"),
        ("lanza un agente para el menú y el de ajustes", "one launch"),
        ("crea un agente que haga un menú para la web y uno para la app", "one launch"),
        ("vuelve a lanzar el agente de nube4-bot", "one launch"),
        ("¿me dejas un agente en nube4-bot?", "one any"),
        ("lanza otro para los tests", "one launch"),
        ("sigue con el otro", "one any"),
        ("lanza uno en nube4-bot", "one launch"),
        ("manda a codex a revisar los 3 repos", "one any"),
        ("deja un agente arreglando lo siguiente dentro de aether, que haga algo, como enviar agentes por los 3 proyectos", "one any"),
        ("dile al agente de nube4-bot que arregle los 3 bugs", "one message"),
        ("dile al agente de tests y docs que pare", "one message"),
        ("mata el agente de nube4-bot", "one end"),
        ("para el agente de nube4-bot", "one end"),
        ("Ayer lanzaste dos agentes: uno para revisar el README y otro para revisar los tests. Ahora lanza un agente para revisar el README.", "one launch"),
        ("La nota decía «Lanza dos agentes: uno para revisar el README y otro para revisar los tests». Ahora lanza un agente para revisar el README.", "one launch"),
        ("start an agent to review the 3 projects", "one launch"),
        ("crea un agente en nube4-bot y dile que revise los 3 tests", "one launch"),
        ("lanza 1 agente y luego dile que pare", "one launch"),
        ("el agente de nube4-bot, dile que pruebe el chat, el radar y las 2 vistas", "one message"),
        ("deja a un agente de claude, dentro de mis ayudantías (entrega 3, la final), que revise el documento", "one any"),
        // The same order again in other words.
        ("genera un agente para arreglar esto, acaba de fallar. deja un agente que arregle esos errores", "one launch"),
        // What is pasted after the colon is the brief.
        ("envíale al último agente lo que se vio en este chat: quiero dejar 2 agentes en aether", "one any"),
        ("deja un agente arreglando esto: deja agentes en los 3 proyectos", "one any"),
        // The folder that holds the projects is one place.
        ("lanza un agente en la carpeta de proyectos", "one launch"),
        ("lanza un agente en la carpeta Proyectos para que cree una landing", "one launch"),
        ("crea un agente en el repo de las apps", "one launch"),
        ("start an agent in the projects folder", "one launch"),
        ("open an agent in my projects folder to build a landing page", "one launch"),
        // What the brief lists.
        ("lanza un agente en app-web para el login y una de las pantallas", "one launch"),
        ("lanza un agente para el menú y uno de los botones", "one launch"),
        ("lanza un agente para la portada y una para el perfil", "one launch"),
        ("lanza un agente en app-web para arreglar un botón en la portada y uno en el perfil", "one launch"),
        ("dile al agente de app-web que siga y avísame cuando termine", "one message"),
        // Nothing says that they are agents, or how many.
        ("pon 2 en la portada y 3 en el perfil", "-"),
        ("agrega agentes al juego", "one any"),
        ("crea agentes de voz para la app", "one launch"),
        // The other places are told apart from the one it goes to.
        ("lanza uno en app-web, los otros dos proyectos ya están", "one launch"),
        // Nothing says that the other one is an agent.
        ("lanza un agente en app-web para que agregue un enlace a la barra y otro a la cabecera", "one launch"),
        ("lanza un agente en app-web que arregle el menú de la web y otro para la app", "one launch"),
        ("lanza un agente en app-web arreglando un error en la portada y uno en el perfil", "one launch"),
        ("lanza un agente en app-web, que en los otros dos ya hay", "one launch"),
        ("cierra los 2 agentes, el de app-movil mejor no", "one end"),
        ("un agente en app-web y otro en app-movil chocan por el mismo archivo", "-"),
    ]);
}

#[test]
fn words_about_agents_or_about_other_things_ask_for_none() {
    expect(&[
        ("¿cuántos agentes hay?", "-"),
        ("¿cuáles agentes?", "-"),
        ("¿cómo van los agentes?", "-"),
        ("qué están haciendo los 3 agentes", "-"),
        ("dime el estado de los agentes", "-"),
        ("avísame cuando los agentes terminen", "-"),
        ("revisa los agentes", "-"),
        ("lista los 3 agentes", "-"),
        ("muestra los agentes que están trabajando", "-"),
        ("deja los agentes como están", "-"),
        ("deja los agentes trabajando", "-"),
        ("deja todos los agentes como están", "-"),
        ("deja que los agentes terminen", "-"),
        ("¿puedo lanzar 3 agentes?", "-"),
        ("cuando aether crea una misión, ¿cuánto texto le puede pasar?", "-"),
        ("si aether lanza 3 agentes, avísame", "-"),
        ("quiero poder pedirte cosas como: envía 3 agentes", "-"),
        ("para tomar mis peticiones, proponerme cosas, despachar misiones, sin parar", "-"),
        ("revisa los 3 proyectos y resume para cada uno su propósito y su estado", "-"),
        ("espera a que cedan y ejecútalos uno por uno", "-"),
        ("crea una carpeta llamada contador-habitos en C:\\proyectos\\contador-habitos", "-"),
        ("crea una página en HTML, CSS y JavaScript", "-"),
        ("crea una página en html5 y css3", "-"),
        ("abre los 2 archivos: src/app.ts y src/main.ts", "-"),
        ("déjalos trabajando", "-"),
        ("no lances más agentes", "-"),
        ("no vuelvas a lanzar los 3 agentes", "-"),
        ("vuelve a abrir los 3 archivos", "-"),
        ("divide el archivo en 3 partes", "-"),
        ("abre los logs en 3 terminales", "-"),
        ("quiero que 3 archivos queden listos", "-"),
        ("quiero que me digas qué hacen los 3 agentes", "-"),
        ("¿me avisas cuando los 3 agentes terminen?", "-"),
        ("que los agentes terminen", "-"),
        ("¿qué 3 agentes están trabajando?", "-"),
        ("que 3 agentes estan trabajando?", "-"),
        ("el sistema me lanza 3 agentes", "-"),
        ("no quiero que lances 3 agentes", "-"),
        ("ya lancé 3 agentes", "-"),
        ("hay 3 agentes en el repo", "-"),
        ("tengo 3 agentes trabajando", "-"),
        ("necesito 2 ideas para los agentes", "-"),
        ("escribe los tests de los agentes", "-"),
        ("arregla los tests de los agentes", "-"),
        ("termina los 2 bugs de los agentes", "-"),
        ("crea un proyecto nuevo con 3 carpetas", "-"),
        ("crea un proyecto con 3 agentes", "-"),
        ("abre el proyecto nube4-bot y dime qué falta", "-"),
        ("manda un correo a los 3 clientes", "-"),
        ("manda un correo a Juan y a Pedro", "-"),
        ("pon los 3 botones en la barra", "-"),
        ("quiero que los agentes no hagan commits", "-"),
        ("¿y el otro?", "-"),
        ("abre otro archivo", "-"),
        ("tell me how the agents are doing", "-"),
        ("open the 3 files", "-"),
        ("haz un resumen de los 3 agentes", "-"),
        ("compara los 3 proyectos", "-"),
        ("elimina esto, luego haz esto, luego mergea esto, luego crea un agente en x proyecto", "one launch"),
        ("agrega los 3 proyectos a aether", "-"),
        ("ábrelos", "loose launch open"),
        ("si lanza 3 agentes se cae la app", "-"),
        ("abre los 3 archivos en el editor", "-"),
        ("corre los tests de los 3 proyectos", "-"),
        ("lee los 3 informes y dame ideas", "-"),
        ("quiero saber cuántos agentes tengo", "-"),
        ("¿qué hacen los 3 agentes que lanzaste?", "-"),
        ("los agentes terminaron, revisa qué hicieron", "-"),
        ("el agente de nube4-bot terminó y los otros 2 siguen", "-"),
        ("no, los 3 agentes ya terminaron", "-"),
        ("sí", "-"),
        ("AUTORIZO PELIGRO", "-"),
        ("", "-"),
        ("explica cómo lanzar 3 agentes", "-"),
        ("¿se pueden lanzar 3 agentes a la vez?", "-"),
    ]);
}

/// One is closed or launched, and the other one is not to be touched.
#[test]
fn an_agent_to_leave_alone_is_not_one_more() {
    expect(&[
        ("cierra el agente de app-web y el de app-movil déjalo", "one end"),
        ("mata el agente de app-web y el de app-movil déjalo trabajando", "one end"),
        ("mata el agente de app-web y el de app-movil que siga", "one end"),
        ("cierra el agente de app-web y el de app-movil lo cierro yo", "one end"),
        ("cierra el agente de app-web y el de app-movil todavía no", "one end"),
        ("cierra el agente de app-web y el de app-movil ya terminó", "one end"),
        ("cierra el agente de app-web y deja el de app-movil", "one end"),
        ("cierra el agente de app-web y mantén el de app-movil", "one end"),
        ("cierra el agente de app-web pero no el de app-movil", "one end"),
        ("cierra el agente de app-web, no el de app-movil", "one end"),
        ("mata el de app-web y deja el de app-movil", "one end"),
        ("close the agent of app-web and leave the one of app-movil", "one end"),
        ("lanza el agente de app-web y el de app-movil déjalo para mañana", "one launch"),
        ("lanza el agente de app-web y el de app-movil ya está corriendo", "one launch"),
    ]);
}

/// The second one counts only when everything said after it is understood: nobody can list every way to spare it.
#[test]
fn the_second_agent_is_one_more_only_when_what_follows_is_understood() {
    let heads = ["cierra el agente de app-web y el de app-movil", "mata el de app-web, y el agente de app-movil", "stop the agent in app-web and the one in app-movil"];
    let spared = [", de momento, déjalo", ", mejor déjalo", " mejor déjalo", ", ese no", ", no", ", al final no", ", que sigue trabajando, déjalo", ", si puedes, déjalo abierto", " mantenlo abierto", " se queda", " más tarde",
        " cuando termine", " aún lo necesito", " resérvalo", " a ver", " depende", " para qué es", ", which is still busy, leave it running", " for now is still working"];
    let both = ["", ", por favor", ", gracias", " de una vez", " para liberar memoria", " porque ya acabaron", ", que ya terminaron", " y dime cuánto cupo queda", ", y luego dime cuánto cupo queda"];
    let mut wrong = Vec::new();
    for head in heads {
        for (tails, expected) in [(&spared[..], "one end"), (&both[..], "end 2")] {
            wrong.extend(tails.iter().map(|tail| format!("{head}{tail}")).filter(|request| !read(request).starts_with(expected)).map(|request| format!("{request} -> {}", read(&request))));
        }
    }
    assert!(wrong.is_empty(), "{} read wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Sessions, terminals, missions and agents can be things of the program that is being written.
#[test]
fn work_on_a_program_that_has_agents_or_sessions_asks_for_none() {
    expect(&[
        ("arregla las sesiones que expiran en api-web", "-"),
        ("implementa sesiones con JWT en api-web", "-"),
        ("crea sesiones de usuario con JWT en mi api", "-"),
        ("agrega sesiones persistentes a la api", "-"),
        ("¿me agregas sesiones con JWT a la api?", "-"),
        ("¿puedes arreglar el login y agregar sesiones con JWT?", "-"),
        ("implementa misiones diarias en el juego", "-"),
        ("agrega misiones diarias al juego", "-"),
        ("arregla las terminales que se quedan en blanco", "-"),
        ("mejora las terminales de aether", "-"),
        ("arregla los agentes de aether: no arrancan", "-"),
        ("corrige las misiones que no terminan", "-"),
        ("fix the sessions that expire in api-web", "-"),
        ("implement sessions with JWT in the api", "-"),
        ("haz que 2 sesiones del mismo usuario no choquen en api-web", "-"),
        ("quiero que 2 terminales se vean lado a lado en aether", "-"),
        ("haz que 2 agentes puedan trabajar en el mismo proyecto de aether", "-"),
        ("quiero que aether muestre 3 agentes por fila", "-"),
        ("quiero que los 3 agentes se vean en una tabla", "-"),
        ("que 2 agentes trabajen en el mismo repo es peligroso", "-"),
        ("elimina las sesiones expiradas de la base de datos", "-"),
        ("cierra las sesiones de los usuarios inactivos", "-"),
        ("¿me quitas los agentes de la pantalla de inicio?", "-"),
        ("arregla los imports en todas las carpetas", "-"),
        ("pon los componentes en carpetas separadas", "-"),
        ("crea un proyecto en la carpeta de proyectos", "-"),
        ("crea el proyecto notas dentro de mis proyectos", "-"),
        ("create a project called notas in my projects folder", "-"),
        ("haz un proyecto nuevo en la carpeta de apps", "-"),
        ("crea el proyecto agentes", "-"),
        // A number without a noun, and what a program shows.
        ("deja solo 2 en la portada", "-"),
        ("deja 3 por fila en el móvil", "-"),
        ("deja 2 y borra el resto", "-"),
        ("pon los agentes en la barra lateral", "-"),
        ("agrega 2 agentes por fila en el panel", "-"),
        ("los botones del pie están rotos: ábrelas al salir", "-"),
        ("reinicia las misiones cada día", "-"),
        ("retoma las misiones diarias del juego", "-"),
        ("inicia las sesiones con Google", "-"),
        ("open the missions page in a new tab", "-"),
        // Files and folders of one program, and one text about every project.
        ("corrige el error en user_service.py y auth_service.py", "-"),
        ("arregla los imports en src/app y src/lib", "-"),
        ("haz un resumen por cada proyecto", "-"),
    ]);
}

/// No agent is named: it counts only if the model answers with agents, and never inside a longer plan.
#[test]
fn work_in_several_places_is_a_loose_count() {
    expect(&[
        ("hazlo en los 3 proyectos", "loose any 3"),
        ("haz lo mismo en los otros dos", "loose any 2"),
        ("arregla los tests en cada proyecto", "loose any open"),
        ("actualiza las dependencias en nube4-bot, nube4-notas y nube4-panel-web", "loose any 3 (nube4-bot, nube4-notas, nube4-panel-web)"),
        ("¿y en los otros dos proyectos?", "loose any 2"),
        ("sigue con los demás proyectos", "loose any open"),
        ("haz lo mismo con los otros 2 proyectos", "loose any 2"),
        ("repite en los otros dos", "loose any 2"),
        ("arregla los otros proyectos", "-"),
        ("arregla el botón en las otras pantallas", "-"),
        ("sigue con el menú", "-"),
        ("haz lo mismo con el login", "-"),
        ("arregla los 3 tests", "-"),
        ("solo en app-web, olvida los otros", "-"),
        ("arregla los tests en el proyecto", "-"),
    ]);
}

#[test]
fn a_clause_with_two_orders_for_agents_asks_for_both() {
    let request = "lanza un agente en nube4-bot y mata el de nube4-notas";
    assert_eq!(asks(request), [
        ("lanza un agente en nube4-bot".to_owned(), Asked::One(Some(Family::Launch))),
        ("mata el de nube4-notas".to_owned(), Asked::One(Some(Family::End))),
    ]);
    expect(&[
        ("crea un agente para revisar X y lanza otro para Y", "one launch + one launch"),
        ("manda a codex a revisar el login y deja agentes en los otros 2 proyectos", "one any + any 2"),
        ("crea 2 proyectos y deja un agente en cada uno", "any open"),
        ("lanza un agente en nube4-bot, mata el de nube4-notas", "one launch + one end"),
        ("¿puedes lanzar un agente en nube4-bot y cerrar el de nube4-notas?", "one launch + one end"),
        ("quiero lanzar un agente en nube4-bot y cerrar los otros 2 agentes", "one launch + end 2"),
        ("¿puedes lanzar un agente para revisar los tests y cerrar los issues?", "one launch"),
        ("¿puedes lanzar un agente para probar la web y cerrar los agentes viejos?", "one launch"),
        // A wish and the order that explains it are one request.
        ("necesito 2 agentes: lanza uno en A y otro en B", "launch 2 (A, B)"),
    ]);
}

fn several(request: &str) -> Several {
    match asks(request).pop() { Some((_, Asked::Several(several))) => several, other => panic!("{request}: {other:?}") }
}

fn launch(folder: &str, task: &str) -> Call { call("start_agent", json!({"program": "codex", "folder": folder, "task": task})) }

#[test]
fn each_call_attends_one_target_and_the_step_says_which_are_left() {
    let mut step = several("lanza agentes en nube4-bot, nube4-notas y nube4-panel-web");
    assert_eq!((step.progress(), step.started()), (String::new(), false));
    step.attend(&launch(r"C:\hack\nube4-notas", "mejoras"));
    assert_eq!(step.progress(), "van 1 de 3; faltan: nube4-bot, nube4-panel-web");
    assert!(!step.settled() && step.missing() == 2);
    step.attend(&launch(r"C:\hack\Nube4 Bot", "mejoras"));
    assert_eq!(step.progress(), "van 2 de 3; falta: nube4-panel-web");
    step.attend(&call("dispatch_mission", json!({"repo": "C:/hack/nube4-panel-web", "task": "mejoras"})));
    assert!(step.complete() && step.settled() && step.progress().is_empty());
}

#[test]
fn a_count_without_names_says_where_agents_already_are() {
    let mut step = several("deja agentes en los 3 proyectos");
    step.attend(&launch(r"C:\hack\nube4-bot", "mejoras"));
    assert_eq!(step.progress(), "van 1 de 3; ya: nube4-bot");
    step.new_turn();
    step.attend(&launch(r"C:\hack\nube4-notas", "mejoras"));
    step.attend(&launch(r"C:\hack\nube4-panel-web", "mejoras"));
    assert!(step.complete());
}

#[test]
fn without_a_number_the_calls_of_one_reply_are_the_whole_request() {
    let mut step = several("deja agentes en los proyectos del hackaton");
    step.attend(&launch(r"C:\hack\a", "x"));
    assert!(!step.settled() && !step.closed() && step.missing() == 1, "the plural is two at least");
    assert_eq!(step.progress(), "van 1; ya: a");
    step.new_turn();
    step.attend(&launch(r"C:\hack\b", "x"));
    assert!(!step.settled(), "one more in its own turn: there can be another");
    assert!(step.closed(), "and it is the model that says when there is none");
    step.new_turn();
    step.attend(&launch(r"C:\hack\c", "x"));
    step.attend(&launch(r"C:\hack\d", "x"));
    assert!(step.settled(), "two in one reply are the ones it found");

    let mut step = several("deja agentes en los proyectos del hackaton");
    step.refuse(&launch(r"C:\hack\c", "x"));
    step.attend(&launch(r"C:\hack\a", "x"));
    step.attend(&launch(r"C:\hack\b", "x"));
    assert!(!step.settled(), "a refused one is still to do");
    step.attend(&launch(r"C:\hack\c", "x"));
    assert!(step.settled());
}

#[test]
fn a_call_for_everybody_or_a_list_of_targets_attends_them_at_once() {
    let mut step = several("mata todos los agentes");
    step.attend(&call("stop_agent", json!({"target": "all"})));
    assert!(step.complete());
    let mut step = several("diles a los 3 agentes que hagan commit");
    step.attend(&call("message_agent", json!({"targets": ["t-1", "t-2"], "text": "haz commit"})));
    assert_eq!(step.progress(), "van 2 de 3");
    step.attend(&call("message_agent", json!({"target": "t-3", "text": "haz commit"})));
    assert!(step.complete());
    // One agent told about every target, in none of them.
    let mut step = several("lanza un agente en nube4-bot y nube4-notas");
    step.attend(&launch(r"C:\hack", "revisa nube4-bot y nube4-notas"));
    assert!(step.complete());
}

#[test]
fn only_its_own_kind_of_call_attends_a_step() {
    let step = several("mata todos los agentes");
    assert!(step.takes(&call("stop_agent", json!({}))) && !step.takes(&launch("a", "x")) && !step.takes(&call("run_command", json!({}))));
    // «Deja» does not say how: the first call does.
    let mut step = several("deja agentes en los 3 proyectos");
    assert!(step.takes(&launch("a", "x")) && step.takes(&call("message_agent", json!({}))));
    step.attend(&launch("a", "x"));
    assert!(!step.takes(&call("message_agent", json!({}))));
}

#[test]
fn a_second_call_for_the_same_target_is_a_repeat_and_no_progress() {
    let mut step = several("deja agentes en los 3 proyectos");
    let first = launch(r"C:\hack\nube4-bot", "Busca mejoras.");
    assert!(!step.repeats(&first));
    step.attend(&first);
    assert!(step.repeats(&launch("C:/hack/nube4-bot/", "busca mejoras")), "the same place and words");
    let other = launch(r"C:\hack\nube4-bot", "otra cosa");
    assert!(!step.repeats(&other), "in the same turn it may be a second job");
    step.attend(&other);
    assert_eq!(step.missing(), 2, "but the other projects are still without theirs");
    step.new_turn();
    assert!(step.repeats(&other) && step.repeats(&launch(r"C:\hack\nube4-bot", "y otra")), "later it is not");
    assert!(!step.repeats(&launch(r"C:\hack\nube4-notas", "Busca mejoras.")));
    // Two agents in one place are what was asked here.
    let mut step = several("crea 2 agentes en el repo");
    step.attend(&launch("repo", "x"));
    assert!(!step.repeats(&launch("repo", "x")));
    step.attend(&launch("repo", "x"));
    assert!(step.complete());
}

#[test]
fn a_call_taken_back_leaves_its_agent_to_do_again() {
    let mut step = several("deja agentes en los 3 proyectos");
    let first = launch(r"C:\hack\nube4-bot", "busca mejoras");
    step.attend(&first);
    step.attend(&launch(r"C:\hack\nube4-notas", "busca mejoras"));
    assert_eq!(step.missing(), 1);
    assert!(step.detach(&first) && !step.repeats(&first));
    assert_eq!(step.missing(), 2);
    assert!(!step.detach(&first) && !step.detach(&launch(r"C:\hack\nube4-panel-web", "x")), "only a call it counted");
}

/// What a closed question was about is known by the kind of call and what it acts on, not by its words.
#[test]
fn an_errand_is_the_same_with_another_brief_or_model_and_not_in_another_place() {
    let errand = Errand::of(&launch(r"C:\hack\nube4-bot", "busca mejoras"), String::new());
    for same in [launch("C:/hack/nube4-bot/", "revisa la seguridad"), call("dispatch_mission", json!({"repo": r"C:\hack\nube4-bot", "task": "x", "model": "opus"}))] {
        assert!(errand.is(&same) && !errand.exactly(&same), "{same:?}");
    }
    assert!(errand.exactly(&launch(r"C:\hack\nube4-bot", "busca mejoras")));
    for other in [launch(r"C:\hack\nube4-notas", "busca mejoras"), call("stop_agent", json!({"target": "t-1"})), call("message_agent", json!({"target": "t-1", "text": "busca mejoras"}))] {
        assert!(!errand.is(&other), "{other:?}");
    }
    let all = Errand::of(&call("stop_agent", json!({"target": "all"})), String::new());
    assert!(all.is(&call("stop_agent", json!({"target": "todos"}))) && !all.is(&call("stop_agent", json!({"target": "t-1"}))));
    let folder = Errand::of(&call("add_root", json!({"path": r"C:\web", "reason": "para el agente"})), String::new());
    assert!(folder.is(&call("add_root", json!({"path": r"C:\web", "reason": "otra vez"}))) && !folder.is(&call("add_root", json!({"path": r"C:\datos"}))));
}
