use super::*;

/// A fresh folder under the test temp dir, removed when dropped.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn scratch() -> Scratch {
    let dir = std::env::temp_dir().join(format!("aether-prompts-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

#[test]
fn a_name_is_one_to_forty_lowercase_letters_digits_dashes_or_underscores_and_never_a_path() {
    for good in ["a", "revisar", "mi_prompt-2", &"x".repeat(MAX_NAME)] {
        assert_eq!(valid_name(good), Ok(()), "{good}");
    }
    for bad in ["", &"x".repeat(MAX_NAME + 1), "Revisar", "dos palabras", "..", ".", "../fuera", "a/b", r"a\b", "a.md", "canción", "a:b"] {
        assert_eq!(valid_name(bad), Err(BAD_NAME.to_owned()), "{bad:?}");
    }
    for device in ["con", "prn", "aux", "nul", "com1", "lpt9"] {
        assert!(valid_name(device).is_err_and(|why| why.contains("reserva")), "{device}");
    }
    assert_eq!(valid_name("console"), Ok(()), "only the device names themselves");
}

#[test]
fn saving_writes_a_new_file_and_never_overwrites_or_leaves_the_folder() {
    let root = scratch();
    let dir = root.0.join(PROMPTS);
    let path = save(&dir, "saludo", "hola\nmundo").unwrap();
    assert_eq!(path, dir.join("saludo.md"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hola\nmundo");
    let again = save(&dir, "saludo", "otro texto").unwrap_err();
    assert!(again.contains("no lo sobrescribo"), "{again}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hola\nmundo", "the old text is kept");
    for bad in ["../fuera", "nul", "a/b"] {
        assert!(save(&dir, bad, "x").is_err(), "{bad}");
    }
    assert!(!root.0.join("fuera.md").exists() && !dir.join("nul.md").exists());
    let big = "x".repeat(MAX_BYTES + 1);
    assert!(save(&dir, "grande", &big).is_err_and(|why| why.contains("32 KB")));
    assert!(!dir.join("grande.md").exists(), "nothing is written for a refusal");
    assert!(save(&dir, "justo", &"y".repeat(MAX_BYTES)).is_ok(), "exactly 32 KB fits");
}

#[test]
fn reading_takes_the_text_without_its_byte_order_mark_and_refuses_what_is_missing_big_or_not_text() {
    let root = scratch();
    let dir = &root.0;
    std::fs::write(dir.join("bom.md"), "\u{feff}con marca").unwrap();
    assert_eq!(read(dir, "bom"), Ok("con marca".to_owned()));
    assert!(read(dir, "falta").is_err_and(|why| why.contains("no existe")));
    std::fs::write(dir.join("grande.md"), "x".repeat(MAX_BYTES + 1)).unwrap();
    assert!(read(dir, "grande").is_err_and(|why| why.contains("32 KB")));
    std::fs::write(dir.join("binario.md"), [0xff, 0xfe, 0x00, 0xc3]).unwrap();
    assert!(read(dir, "binario").is_err_and(|why| why.contains("UTF-8")));
    assert_eq!(read(dir, "../bom"), Err(BAD_NAME.to_owned()), "never a path");
}

#[test]
fn a_listing_names_the_valid_files_and_says_why_the_others_are_ignored() {
    let root = scratch();
    let dir = &root.0;
    for file in ["revisar.md", "deploy.md", "help.md", "Mayus.md", "dos palabras.md", "notas.txt"] {
        std::fs::write(dir.join(file), "x").unwrap();
    }
    std::fs::create_dir(dir.join("carpeta.md")).unwrap();
    let found = listing(dir, |name| crate::tui::commands::find(name).is_some());
    assert_eq!(found.names, ["deploy", "revisar"]);
    assert_eq!(found.ignored, [("Mayus.md".to_owned(), NOT_A_NAME), ("dos palabras.md".to_owned(), NOT_A_NAME), ("help.md".to_owned(), SHADOWS)]);
    assert_eq!(listing(&dir.join("no-existe"), |_| false), Listing::default());
}

#[test]
fn arguments_replace_every_mark_and_nothing_typed_leaves_none() {
    assert_eq!(expand("Revisa $ARGUMENTS y luego $ARGUMENTS otra vez", "  src/main.rs "), "Revisa src/main.rs y luego src/main.rs otra vez");
    assert_eq!(expand("Sin marca", "algo"), "Sin marca");
    assert_eq!(expand("Revisa $ARGUMENTS.", ""), "Revisa .");
}
