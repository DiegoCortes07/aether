use super::*;

/// A base folder of its own, removed on drop.
struct Base(PathBuf);
impl Base {
    fn new() -> Self { Self(std::env::temp_dir().join(format!("aether-shared-test-{}", uuid::Uuid::new_v4()))) }
}
impl Drop for Base {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn png() -> ImageInput { ImageInput { media_type: "image/png", bytes: b"\x89PNG\r\n\x1a\nrest".to_vec() } }
fn jpeg() -> ImageInput { ImageInput { media_type: "image/jpeg", bytes: vec![0xFF, 0xD8, 0xFF, 1, 2, 3] } }

#[test]
fn share_writes_the_checked_bytes_in_the_mission_folder_named_by_number() {
    let base = Base::new();
    // The second image of the message was refused: the copies keep the user's own numbers (#1 and #3).
    let shared = share(&base.0, &mission_key("3537cb"), &[(0, png()), (2, jpeg())]).unwrap();
    assert_eq!(shared.iter().map(|s| s.number).collect::<Vec<_>>(), [1, 3]);
    for (s, image) in shared.iter().zip([png(), jpeg()]) {
        assert_eq!(s.path.parent().unwrap(), base.0.join("m-3537cb"));
        assert_eq!(std::fs::read(&s.path).unwrap(), image.bytes);
    }
    let names: Vec<String> = shared.iter().map(|s| s.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert!(names[0].starts_with("aether-image-1-") && names[0].ends_with(".png"), "{names:?}");
    assert!(names[1].starts_with("aether-image-3-") && names[1].ends_with(".jpg"), "{names:?}");
    // A second share to the same mission adds copies; it never overwrites the first ones.
    let again = share(&base.0, &mission_key("3537cb"), &[(0, png())]).unwrap();
    assert_ne!(again[0].path, shared[0].path);
    assert!(shared[0].path.is_file());
}

#[test]
fn keys_are_plain_folder_names_whatever_the_id() {
    assert_eq!(mission_key("abc-1_2"), "m-abc-1_2");
    assert_eq!(terminal_key("../x\\y"), "t-___x_y");
    assert_eq!(terminal_key(&"z".repeat(90)).len(), 2 + 64);
}

#[test]
fn release_removes_only_that_folder_and_ignores_a_missing_or_unsafe_key() {
    let base = Base::new();
    let gone = share(&base.0, &mission_key("a"), &[(0, png())]).unwrap();
    let kept = share(&base.0, &terminal_key("b"), &[(0, png())]).unwrap();
    release(&base.0, &mission_key("a"));
    assert!(!gone[0].path.exists() && !base.0.join("m-a").exists());
    assert!(kept[0].path.is_file());
    release(&base.0, &mission_key("never"));
    release(&base.0, "..");
    release(&base.0, "");
    assert!(kept[0].path.is_file() && base.0.is_dir());
}

#[test]
fn sweep_removes_the_folders_whose_mission_or_terminal_is_gone() {
    let base = Base::new();
    let live = share(&base.0, &mission_key("live"), &[(0, png())]).unwrap();
    let dead = share(&base.0, &terminal_key("dead"), &[(0, png())]).unwrap();
    // Something else in the folder is not AETHER's to remove.
    std::fs::create_dir_all(base.0.join("other")).unwrap();
    sweep(&base.0, &|key| key == "m-live");
    assert!(live[0].path.is_file());
    assert!(!dead[0].path.exists() && !base.0.join("t-dead").exists());
    assert!(base.0.join("other").is_dir());
    // No base folder yet: nothing to do.
    sweep(&base.0.join("missing"), &|_| false);
}

#[test]
fn a_folder_that_cannot_be_made_shares_nothing() {
    let base = Base::new();
    std::fs::create_dir_all(&base.0).unwrap();
    // A file where the mission's folder should be.
    std::fs::write(base.0.join("m-x"), b"").unwrap();
    assert_eq!(share(&base.0, &mission_key("x"), &[(0, png())]), Err(NOT_SAVED.to_owned()));
}

#[test]
fn forwarded_text_is_one_line_naming_each_copy_and_passes_the_message_checks() {
    let shared = vec![
        Shared { number: 1, path: PathBuf::from(r"C:\Users\diego\AppData\Local\Temp\aether-shared-images\m-3537cb\aether-image-1-0f3a9c2b.png") },
        Shared { number: 3, path: PathBuf::from(r"C:\Users\diego\AppData\Local\Temp\aether-shared-images\m-3537cb\aether-image-3-77aa01de.jpg") },
    ];
    let text = forwarded_text("Revisa el aviso de la captura", &shared);
    assert_eq!(text, concat!(
        r"Revisa el aviso de la captura (Imágenes adjuntas por el usuario; ábrelas desde estas rutas, copias temporales de AETHER que existen mientras dure la misión: ",
        r"[Imagen #1] C:\Users\diego\AppData\Local\Temp\aether-shared-images\m-3537cb\aether-image-1-0f3a9c2b.png; ",
        r"[Imagen #3] C:\Users\diego\AppData\Local\Temp\aether-shared-images\m-3537cb\aether-image-3-77aa01de.jpg)",
    ));
    assert_eq!(crate::assistant::actions::clean_message(&text), text);
    assert!(matches!(crate::assistant::policy::danger(&text), crate::assistant::policy::Danger::None), "{text}");
    assert_eq!(forwarded_text("hola", &[]), "hola");
    assert_eq!(card_lines(&shared).lines().count(), 2);
}

#[test]
fn handoff_section_and_image_reference_detection_preserve_marker_mapping() {
    let shared = vec![
        Shared { number: 1, path: PathBuf::from(r"C:\tmp\m-19c99d\aether-image-1-aaaa1111.png") },
        Shared { number: 2, path: PathBuf::from(r"C:\tmp\m-19c99d\aether-image-2-bbbb2222.jpg") },
    ];
    let md = handoff_section(&shared);
    assert!(md.contains("- [Imagen #1]: C:\\tmp\\m-19c99d\\aether-image-1-aaaa1111.png"), "{md}");
    assert!(md.contains("- [Imagen #2]: C:\\tmp\\m-19c99d\\aether-image-2-bbbb2222.jpg"), "{md}");
    assert!(pending_card_lines(&[(0, png())]).contains("[Imagen #1] copia temporal (.png;"), "pending card line");

    for positive in [
        "pásale esta captura al agente",
        "arregla lo de [Imagen #1]",
        "send the screenshot to the agent",
        "revisa la imagen adjunta",
    ] {
        assert!(text_references_images(positive), "expected match: {positive}");
    }
    for negative in [
        "corre los tests del backend",
        "crea un worktree y corrige el parser",
        "imagina una solución más simple",
    ] {
        assert!(!text_references_images(negative), "unexpected match: {negative}");
    }
}

#[test]
fn a_long_id_is_released_like_any_other() {
    let base = Base::new();
    for len in [62, 63, 64, 90] {
        let key = terminal_key(&"z".repeat(len));
        share(&base.0, &key, &[(0, png())]).unwrap();
        assert!(base.0.join(&key).is_dir());
        release(&base.0, &key);
        assert!(!base.0.join(&key).exists(), "id of {len} characters");
    }
}

/// `<link>` as a junction to `target` (no privilege needed, unlike a symlink).
#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let status = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target)
        .stdout(std::process::Stdio::null()).status().unwrap();
    assert!(status.success());
}

#[cfg(windows)]
#[test]
fn a_base_that_is_a_junction_is_never_swept_nor_released_through() {
    let outside = Base::new();
    let kept = share(&outside.0, "t-x", &[(0, png())]).unwrap();
    let holder = Base::new();
    std::fs::create_dir_all(&holder.0).unwrap();
    let link = holder.0.join("linked-base");
    junction(&link, &outside.0);
    sweep(&link, &|_| false);
    assert!(kept[0].path.is_file(), "sweep followed the junction");
    release(&link, "t-x");
    assert!(kept[0].path.is_file(), "release followed the junction");
    let _ = std::fs::remove_dir(&link);
}
