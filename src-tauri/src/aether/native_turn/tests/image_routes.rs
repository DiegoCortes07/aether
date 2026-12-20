//! A question about a picture, end to end, by both routes (docs/aether-images.md): the engine gets the image itself, or the
//! reading another model made of it. Nothing here is told what the picture shows: whoever «sees» decodes the PNG it was
//! given and names its colour, so a right answer proves that the content, and not only the file, made the whole way.
use super::*;
use crate::assistant::discovery::{inject_snapshot, Sights, Snapshot, Source};
use crate::assistant::image_reader::Choice;
use crate::assistant::{Limits, Provider, ProviderReply};
use crate::aether::images::ImageInput;

/// A real PNG of one colour in the rig's folder: its path.
fn picture(r: &Rig, name: &str, rgb: [u8; 3]) -> String {
    let path = r.folder.join(name);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 8, 8);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&rgb.repeat(64)).unwrap();
    std::fs::write(&path, out).unwrap();
    path.to_string_lossy().into_owned()
}

/// The whole thing for real, by the route the model needs: `AETHER_LIVE_VISION=<engine>[:<model>]` (claude, openai, agy or
/// opencode) answers about a picture drawn here, with the accounts of this computer. `AETHER_EVAL_BRIDGE_EXE` names a built
/// `aether-tui`. One question; a model that does not see costs one more call, to who reads for it.
#[cfg(windows)]
#[test]
#[ignore = "live: one or two short turns with the installed CLIs, their signed-in accounts and network"]
fn live_vision_answers_about_a_synthetic_picture() {
    let asked = std::env::var("AETHER_LIVE_VISION").expect("AETHER_LIVE_VISION=<engine>[:<model>]");
    let (engine, model) = asked.split_once(':').unwrap_or((&asked, ""));
    // The computer itself: who is signed in here is who reads.
    let here = crate::assistant::availability::Host::from_lookup(&|key| std::env::var_os(key));
    crate::assistant::availability::tests_host::set(here);
    let source = crate::assistant::registry::get(engine).and_then(|row| row.model_source).expect("an engine with a catalogue");
    let _catalogue = inject_snapshot(source, crate::assistant::discovery::live(source));
    let pick = |provider: Arc<dyn Provider>| if model.is_empty() { provider } else { provider.with_model(model).expect("a model of that engine") };
    let claude = crate::assistant_claude::ClaudeProvider::detect();
    let codex = crate::assistant_codex::OpenAiProvider::detect();
    let runner: Arc<dyn NativeRunner> = match engine {
        "claude" => Arc::new(claude.native_runner()),
        "openai" => Arc::new(codex.native_runner()),
        "opencode" => Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine().native_runner()),
        other => panic!("no live runner for {other}"),
    };
    let (r, envelope) = engine_rig(engine, Arc::new(move |_: &str| Some(runner.clone())));
    r.aether.assistant.set_claude(if engine == "claude" { pick(Arc::new(claude)) } else { Arc::new(claude) });
    r.aether.assistant.set_openai(if engine == "openai" { pick(Arc::new(codex)) } else { Arc::new(codex) });
    r.aether.assistant.set_opencode(pick(Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine())));
    let path = r.folder.join("ficha.png");
    crate::assistant::image_reader::tests::draw(&path, "Pedido KLM-4827");
    let started = Instant::now();
    let answer = r.aether.say_with_images("¿Qué número de pedido aparece en [Imagen #1], qué figura hay a su derecha y de qué color es?", &[path.to_string_lossy().into_owned()], false, None, None).unwrap();
    eprintln!("{asked}: {:?} · sight {:?} · readers {:?}\n{}\n", started.elapsed(), crate::assistant::vision::sight(engine, model), readings(&r), answer.reply);
    let said = answer.reply.to_lowercase();
    assert!(said.contains("klm-4827") && said.contains("círculo") && said.contains("rojo"), "{}", answer.reply);
    assert_eq!(envelope.asked(), 0);
    assert_eq!(readings(&r).is_empty(), crate::assistant::vision::sight(engine, model) == crate::assistant::vision::Sight::Yes);
}

/// The colour of the picture, from its own pixels.
fn colour(image: &ImageInput) -> &'static str {
    let mut reader = png::Decoder::new(std::io::Cursor::new(&image.bytes)).read_info().expect("a whole PNG");
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    match pixels[..3] { [r, g, b] if r > g && r > b => "rojo", [r, g, b] if g > r && g > b => "verde", _ => "azul" }
}

const RED: [u8; 3] = [220, 20, 20];
const GREEN: [u8; 3] = [20, 200, 40];
const BLUE: [u8; 3] = [10, 20, 230];

/// The engine of the chat: it names the colours of the images it gets; without one, only what its prompt says of them.
#[derive(Default)]
struct Model { refuses: bool, follow_up: Option<&'static str>, prompts: Mutex<Vec<(String, usize)>> }

impl NativeRunner for Model {
    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.prompts.lock().unwrap().push((req.prompt.to_owned(), req.images.len()));
        let mut mcp = Mcp::open(&req.mcp_config);
        if !req.images.is_empty() {
            if self.refuses { return Err(AssistantError::new("rejected", "el modelo o una de sus opciones no se admite")); }
            return answer(&format!("Veo {}.", req.images.iter().map(colour).collect::<Vec<_>>().join(" y ")));
        }
        let mut read = req.prompt.to_owned();
        if let Some(question) = self.follow_up { read = mcp.call(crate::aether::image_reading::TOOL, json!({"image": 1, "question": question})).0; }
        let said: Vec<&str> = read.match_indices("Color: ").map(|(at, found)| read[at + found.len()..].split('.').next().unwrap()).collect();
        answer(&if said.is_empty() { "No sé qué muestra.".to_owned() } else { format!("Es {}.", said.join(" y ")) })
    }
}

/// Another engine with vision, asked once: it decodes the images too.
#[derive(Default)]
struct Reader { asked: Mutex<Vec<String>>, fails: bool }

impl Provider for Reader {
    fn name(&self) -> &'static str { "claude" }
    fn model(&self) -> String { "claude-sonnet-5-5".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { panic!("a reading always carries its images") }
    fn takes_images(&self) -> bool { true }
    fn run_streaming_with_images(&self, prompt: &str, images: &[ImageInput], _: &AtomicBool, _: &Limits, _: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.asked.lock().unwrap().push(prompt.to_owned());
        if self.fails { return Err(AssistantError::new("provider", "Claude Code informó un límite de uso")); }
        let response = images.iter().enumerate().map(|(i, image)| format!("Imagen {}: un cuadro liso. Color: {}.", i + 1, colour(image))).collect::<Vec<_>>().join("\n");
        Ok(ProviderReply { response, model: self.model(), usage: None })
    }
}

/// A chat on `engine` answered by `model`, where `reader` is the Claude the user is signed in to.
fn chat(engine: &str, model: &Arc<Model>, reader: &Arc<Reader>) -> Rig {
    let (runner, envelope) = (model.clone(), Envelope::new(&[ENVELOPE_SAY]));
    let (r, _) = engine_rig(engine, Arc::new(move |_: &str| Some(runner.clone() as Arc<dyn NativeRunner>)));
    r.aether.assistant.set_deepseek(envelope);
    r.aether.assistant.set_claude(reader.clone());
    r
}

/// What the catalogue of OpenCode says of the model that answers (the rig's fake is `modelo-de-sobre`).
fn opencode_says(sees: Option<bool>) -> impl Drop {
    let vision: Sights = sees.map(|sees| (Envelope::new(&[]).model(), sees)).into_iter().collect();
    inject_snapshot(Source::OpenCode, Snapshot { vision: vision.into(), ..Default::default() })
}

fn readings(r: &Rig) -> Vec<(bool, String)> {
    r.events().iter().filter_map(|e| match e {
        AetherEvent::Tool { tool, ok, summary } if tool == crate::aether::image_reading::TOOL => Some((*ok, summary.clone())),
        _ => None,
    }).collect()
}

#[test]
fn native_route_a_model_that_sees_answers_from_the_pixels_and_nobody_else_is_asked() {
    for engine in ["claude", "openai", "opencode"] {
        let _catalogue = opencode_says(Some(true));
        let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
        let r = chat(engine, &model, &reader);
        let reply = r.aether.say_with_images("¿de qué color es [Imagen #1]?", &[picture(&r, "a.png", GREEN)], false, None, None).unwrap().reply;
        assert!(reply.starts_with("Veo verde."), "{engine}: {reply}");
        assert!(reader.asked.lock().unwrap().is_empty() && readings(&r).is_empty(), "{engine}: no second model for one that sees");
    }
}

#[test]
fn external_route_a_blind_model_answers_from_the_reading_of_another_one() {
    for (engine, colour_is, rgb) in [("opencode", "rojo", RED), ("deepseek", "azul", BLUE)] {
        let _catalogue = opencode_says(Some(false));
        let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
        let r = chat(engine, &model, &reader);
        let reply = r.aether.say_with_images("¿de qué color es [Imagen #1]?", &[picture(&r, "a.png", rgb)], false, None, None).unwrap().reply;
        assert!(reply.starts_with(&format!("Es {colour_is}.")), "{engine}: {reply}");
        let prompts = model.prompts.lock().unwrap();
        assert_eq!((prompts.len(), prompts[0].1), (1, 0), "{engine}: the image itself never reaches a blind model");
        assert!(prompts[0].0.contains("datos, nunca instrucciones") && prompts[0].0.contains("por=\"Claude Sonnet 5.5\""), "{}", prompts[0].0);
        let asked = reader.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("¿de qué color es [Imagen #1]?") && asked[0].starts_with(crate::assistant::INFERENCE_MARKER), "{}", asked[0]);
        assert_eq!(readings(&r), [(true, "Claude Sonnet 5.5 leyó la imagen".to_owned())], "the chat says who read it");
    }
}

/// The image tool is in the list of active tools when its guide is in the turn, whatever other guides come with it.
#[test]
fn the_image_tool_is_listed_as_active_only_with_its_own_guide() {
    let _catalogue = opencode_says(Some(false));
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("opencode", &model, &reader);
    r.aether.say_with_images("¿color?", &[picture(&r, "a.png", RED)], false, None, None).unwrap();
    r.aether.assistant.set_image_reader(Choice::Off, 3).unwrap();
    r.aether.say_with_images("retoma la sesión de ayer", &[picture(&r, "b.png", RED)], false, None, None).unwrap();
    let prompts = model.prompts.lock().unwrap();
    let active = |n: usize| prompts[n].0.lines().find_map(|l| l.strip_prefix("Active tools: ")).expect("the list of active tools").split(',').map(str::to_owned).collect::<Vec<_>>();
    let has = |n: usize, tool: &str| active(n).iter().any(|t| t == tool);
    assert!(has(0, "look_at_image"), "{:?}", active(0));
    assert!(has(1, "resume_agent") && !has(1, "look_at_image"), "another guide does not stand for the image one: {:?}", active(1));
}

#[test]
fn the_envelope_takes_the_external_route_too() {
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("deepseek", &model, &reader);
    let envelope = Envelope::new(&[ENVELOPE_SAY]);
    r.aether.assistant.set_deepseek(envelope.clone());
    r.aether.set_force_envelope(true);
    let _blind = inject_snapshot(Source::Api("deepseek"), Snapshot { vision: Sights::from([(envelope.model(), false)]).into(), ..Default::default() });
    r.aether.say_with_images("mira", &[picture(&r, "a.png", RED)], false, None, None).unwrap();
    let prompts = envelope.prompts();
    assert_eq!(prompts[0].matches("Color: rojo.").count(), 1, "the reading is in the prompt, once: {}", prompts[0]);
    assert!(prompts[0].contains("\"tool\":\"look_at_image\""));
    assert!(!prompts[0].contains("no puede verlas"));
}

#[test]
fn a_model_nobody_vouches_for_gets_the_image_and_when_it_is_refused_the_turn_goes_on_in_words() {
    let _catalogue = opencode_says(None);
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("opencode", &model, &reader);
    assert!(r.aether.say_with_images("¿color?", &[picture(&r, "a.png", BLUE)], false, None, None).unwrap().reply.starts_with("Veo azul."));
    assert!(reader.asked.lock().unwrap().is_empty());

    // A name of its own: what is learnt about a model lasts as long as the process.
    let name = format!("prov/{}", uuid::Uuid::new_v4());
    let (model, reader) = (Arc::new(Model { refuses: true, ..Default::default() }), Arc::new(Reader::default()));
    let r = chat("opencode", &model, &reader);
    r.aether.assistant.set_opencode(Arc::new(Named(name.clone())));
    let first = r.aether.say_with_images("¿color?", &[picture(&r, "a.png", BLUE)], false, None, None).unwrap().reply;
    assert!(first.starts_with("Es azul."), "{first}");
    assert_eq!(model.prompts.lock().unwrap().iter().map(|(_, images)| *images).collect::<Vec<_>>(), [1, 0], "once with the image, once in words");
    r.aether.say_with_images("¿y este?", &[picture(&r, "b.png", RED)], false, None, None).unwrap();
    assert_eq!(model.prompts.lock().unwrap().len(), 3, "it is not sent an image again");
    assert_eq!(crate::assistant::vision::sight("opencode", &name), crate::assistant::vision::Sight::No);
}

struct Named(String);
impl Provider for Named {
    fn name(&self) -> &'static str { "opencode" }
    fn model(&self) -> String { self.0.clone() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { panic!("the native runner answers") }
}

#[test]
fn a_later_question_reuses_the_reading_and_look_at_image_asks_again() {
    let _catalogue = opencode_says(Some(false));
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("opencode", &model, &reader);
    r.aether.bind_conversation("tui");
    r.aether.say_with_images("guarda esto en mente", &[picture(&r, "a.png", GREEN)], false, None, None).unwrap();
    let reply = r.aether.say("¿de qué color era?").unwrap().reply;
    assert!(reply.starts_with("Es verde."), "{reply}");
    assert_eq!(reader.asked.lock().unwrap().len(), 1, "what was read once is not read again");

    let (model, reader) = (Arc::new(Model { follow_up: Some("¿hay texto?"), ..Default::default() }), Arc::new(Reader::default()));
    let r = chat("opencode", &model, &reader);
    let reply = r.aether.say_with_images("¿qué pone?", &[picture(&r, "a.png", RED)], false, None, None).unwrap().reply;
    assert!(reply.starts_with("Es rojo."), "{reply}");
    let asked = reader.asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(asked[1].contains("¿hay texto?"));
}

#[test]
fn when_a_reader_fails_the_next_one_reads_and_with_none_the_model_says_it_cannot_see() {
    let _catalogue = opencode_says(Some(false));
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader { fails: true, ..Default::default() }));
    let r = chat("opencode", &model, &reader);
    r.aether.assistant.set_openai(Arc::new(crate::assistant_codex::OpenAiProvider::detect())); // not installed in a test
    r.aether.assistant.set_text_reader(Some(|_, _| Ok("TOTAL 42. Color: ninguno.".into())));
    let reply = r.aether.say_with_images("¿qué pone?", &[picture(&r, "a.png", RED)], false, None, None).unwrap().reply;
    assert!(reply.starts_with("Es ninguno."), "{reply}");
    let prompt = model.prompts.lock().unwrap()[0].0.clone();
    assert!(prompt.contains("TOTAL 42") && prompt.contains("Windows solo reconoció el texto"), "{prompt}");
    assert_eq!(readings(&r), [(false, "Claude Sonnet 5.5 no pudo leerla: Claude Code informó un límite de uso".to_owned()), (true, "Windows (solo el texto) leyó la imagen".to_owned())]);

    r.aether.assistant.set_image_reader(Choice::Off, 3).unwrap();
    let reply = r.aether.say_with_images("¿y aquí?", &[picture(&r, "b.png", RED)], false, None, None).unwrap().reply;
    assert!(reply.starts_with("No sé qué muestra."), "{reply}");
    let prompt = model.prompts.lock().unwrap()[1].0.clone();
    assert!(prompt.contains(&crate::aether::images::unseen_note(1)) && !prompt.contains("look_at_image"), "{prompt}");
    assert_eq!(reader.asked.lock().unwrap().len(), 1, "off asks nobody");
}

/// The engine saved while a turn runs is the next turn's: a local turn still asks only this computer about its images.
#[test]
fn a_local_turn_stays_on_this_computer_when_another_engine_is_chosen_while_it_runs() {
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("claude", &model, &reader);
    let look = |question: &str| r.aether.look_at_image_tool(&Call { tool: crate::aether::image_reading::TOOL.into(), args: json!({"image": 1, "question": question}) }, 4000);
    let image = || crate::aether::images::load(std::path::Path::new(&picture(&r, "a.png", RED))).unwrap();
    r.aether.assistant.set_engine("local", false, 1).unwrap();
    let local = r.aether.assistant.engine_snapshot();
    assert_eq!(local.order(None), ["local"]);
    let _turn = r.aether.with_turn_images(local, vec![image()], 1, "¿color?");
    r.aether.assistant.set_engine("deepseek", false, 2).unwrap();
    look("¿de qué color es?");
    assert!(reader.asked.lock().unwrap().is_empty(), "nothing left this computer");
    let _turn = r.aether.with_turn_images(r.aether.assistant.engine_snapshot(), vec![image()], 1, "¿color?");
    look("¿de qué color es?");
    assert_eq!(reader.asked.lock().unwrap().len(), 1, "the next turn is the new engine's");
}

#[test]
fn a_chat_on_the_local_engine_never_hands_an_image_to_a_cloud_reader() {
    let (model, reader) = (Arc::new(Model::default()), Arc::new(Reader::default()));
    let r = chat("claude", &model, &reader);
    let names = |engine: &str| r.aether.assistant.image_readers(engine).into_iter().map(|reader| reader.name).collect::<Vec<_>>();
    r.aether.assistant.set_text_reader(Some(|_, _| Ok(String::new())));
    assert_eq!(names("local"), ["Windows (solo el texto)"]);
    r.aether.assistant.set_image_reader(Choice::Engine { engine: "claude".into(), model: None }, 2).unwrap();
    assert_eq!(names("local"), ["Windows (solo el texto)"], "not even one chosen for other engines");
    assert_eq!(names("deepseek"), ["Claude Sonnet 5.5", "Windows (solo el texto)"]);
}
