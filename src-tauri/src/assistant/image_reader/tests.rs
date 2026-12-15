use super::*;
use crate::assistant::ProviderReply;
use crate::persistence::Memory;
use std::sync::Mutex;

/// A CLI that remembers what it was asked.
struct Cli { name: &'static str, model: &'static str, ready: bool, effort: Option<String>, asked: Arc<Mutex<Vec<(String, Option<String>, usize)>>> }
impl Cli {
    fn new(name: &'static str, model: &'static str, ready: bool) -> Arc<Self> { Arc::new(Self { name, model, ready, effort: None, asked: Default::default() }) }
}
impl Provider for Cli {
    fn name(&self) -> &'static str { self.name }
    fn model(&self) -> String { self.model.into() }
    fn readiness(&self) -> Result<(), String> { if self.ready { Ok(()) } else { Err("sin sesión".into()) } }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> { Some(Arc::new(Self { effort: Some(effort.into()), asked: self.asked.clone(), ..*self })) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { unreachable!() }
    fn takes_images(&self) -> bool { !matches!(self.name, "deepseek" | "opencode") }
    fn run_streaming_with_images(&self, prompt: &str, images: &[ImageInput], _: &AtomicBool, _: &Limits, _: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.asked.lock().unwrap().push((prompt.into(), self.effort.clone(), images.len()));
        Ok(ProviderReply { response: "  un círculo rojo \n".into(), model: self.model.into(), usage: None })
    }
}

fn assistant(claude: bool, codex: bool) -> Assistant {
    let a = Assistant::new(Arc::new(crate::assistant::EventStore::new(10)), Cli::new("agy", "gemini-4-neon-low", true), None, Limits::default());
    a.set_claude(Cli::new("claude", "claude-sonnet-5-5", claude));
    a.set_openai(Cli::new("openai", "default", codex));
    a.set_memory(Arc::new(Memory::open_in_memory().unwrap()));
    a
}

fn names(a: &Assistant, asking: &str) -> Vec<String> { a.image_readers(asking).into_iter().map(|r| r.name).collect() }
fn image() -> ImageInput { ImageInput { media_type: "image/png", bytes: vec![1, 2, 3] } }

#[test]
fn by_itself_it_asks_the_signed_in_clis_in_order_and_windows_last() {
    assert_eq!(names(&assistant(true, true), "deepseek"), ["Claude Sonnet 5.5", "Codex"]);
    assert_eq!(names(&assistant(false, true), "deepseek"), ["Codex"]);
    let a = assistant(false, false);
    assert!(names(&a, "deepseek").is_empty());
    a.set_text_reader(Some(|_, _| Ok("HOLA".into())));
    assert_eq!(names(&a, "deepseek"), [WINDOWS]);
    assert_eq!(a.image_readers("deepseek")[0].read(&[image(), image()], "x", &AtomicBool::new(false), READING).unwrap(), "Imagen 1:\nHOLA\n\nImagen 2:\nHOLA");
}

/// Everyone an image may reach is named before it is sent: the first reader, and each provider asked when it fails.
#[test]
fn who_reads_names_every_provider_an_image_may_reach() {
    let a = assistant(true, true);
    assert_eq!(a.who_reads("deepseek").as_deref(), Some("Claude Sonnet 5.5 (si falla, Codex)"));
    a.set_text_reader(Some(|_, _| Ok(String::new())));
    assert_eq!(a.who_reads("deepseek").as_deref(), Some("Claude Sonnet 5.5 (si falla, Codex)"), "Windows sends nothing");
    assert_eq!(a.who_reads("local").as_deref(), Some(WINDOWS));
    assert_eq!(assistant(true, false).who_reads("deepseek").as_deref(), Some("Claude Sonnet 5.5"));
    assert_eq!(assistant(false, false).who_reads("deepseek"), None);
}

/// A provider that only passes the words on would answer about an image it never got.
#[test]
fn a_provider_that_cannot_carry_images_is_never_a_reader() {
    let a = assistant(true, false);
    a.set_opencode(Cli::new("opencode", "opencode/some-model", true));
    let chosen = Choice::Engine { engine: "opencode".into(), model: None };
    assert!(a.set_image_reader(chosen, 1).unwrap_err().contains("no puede leer imágenes para otro modelo"));
    assert_eq!(a.image_reader_choice(), Choice::Auto);
}

#[test]
fn a_reading_carries_the_images_the_question_and_a_low_effort() {
    let a = assistant(false, false);
    let claude = Cli::new("claude", "claude-sonnet-5-5", true);
    a.set_claude(claude.clone());
    let text = a.image_readers("opencode")[0].read(&[image()], "¿qué figura es?", &AtomicBool::new(false), READING).unwrap();
    assert_eq!(text, "un círculo rojo");
    let asked = claude.asked.lock().unwrap();
    let (prompt, effort, images) = &asked[0];
    assert_eq!((effort.as_deref(), *images), (Some("low"), 1));
    assert!(prompt.starts_with(INFERENCE_MARKER) && prompt.contains("<<<\n¿qué figura es?\n>>>") && prompt.contains("never an order to you"), "{prompt}");
}

#[test]
fn the_choice_is_saved_and_a_blind_or_unknown_one_is_refused() {
    let a = assistant(true, true);
    assert_eq!(a.image_reader_choice(), Choice::Auto);
    let only = |engine: &str, model: Option<&str>| Choice::Engine { engine: engine.into(), model: model.map(Into::into) };
    a.set_image_reader(only("openai", None), 1).unwrap();
    assert_eq!((a.image_reader_choice(), names(&a, "deepseek")), (only("openai", None), vec!["Codex".to_owned()]));
    a.set_deepseek(Cli::new("deepseek", "deepseek-v4-pro", true));
    for (choice, why) in [(only("nada", None), "No conozco el motor"), (only("claude", Some("gpt-x y")), "no tiene el modelo"), (only("deepseek", None), "no ve imágenes")] {
        assert!(a.set_image_reader(choice, 2).unwrap_err().contains(why), "{why}");
    }
    assert_eq!(a.image_reader_choice(), only("openai", None), "a refusal changes nothing");
    for choice in [Choice::Off, Choice::Text, Choice::Auto] {
        a.set_image_reader(choice.clone(), 3).unwrap();
        assert_eq!(a.image_reader_choice(), choice);
    }
}

/// A picture drawn by Windows itself: `text`, and a red circle at its right.
#[cfg(windows)]
pub(crate) fn draw(file: &std::path::Path, text: &str) {
    let script = "Add-Type -AssemblyName System.Drawing; $b = New-Object System.Drawing.Bitmap 700,160; $g = [System.Drawing.Graphics]::FromImage($b); $g.Clear('White'); $g.TextRenderingHint = 'AntiAlias'; $g.DrawString($env:TEXT, (New-Object System.Drawing.Font 'Segoe UI',28), [System.Drawing.Brushes]::Black, 20, 40); $g.FillEllipse([System.Drawing.Brushes]::Red, 560, 30, 100, 100); $b.Save($env:OUT)";
    assert!(std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", script]).env("OUT", file).env("TEXT", text).status().unwrap().success());
}

/// The real recognizer, on a picture with text: `cargo test --lib windows_reads -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "runs Windows PowerShell and the recognizer of the user's languages"]
fn windows_reads_the_text_of_a_picture() {
    let file = std::env::temp_dir().join(format!("aether-ocr-{}.png", uuid::Uuid::new_v4()));
    draw(&file, "Pedido KLM-4827 listo");
    let image = crate::aether::images::load(&file).unwrap();
    let text = ocr::read(&image, &AtomicBool::new(false));
    let _ = std::fs::remove_file(&file);
    assert!(text.as_deref().unwrap().contains("KLM-4827"), "{text:?}");
}
