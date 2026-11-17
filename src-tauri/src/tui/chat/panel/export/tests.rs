//! `/export`'s file: its name, where a typed path goes, and that nothing is ever overwritten.
use super::*;

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-tui-export-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn conversation(id: &str, title: &str) -> Conversation {
    Conversation { id: id.into(), title: title.into(), created_at: 1, updated_at: 2, turns: 2, current: true }
}

/// 2026-11-17 10:20:00 UTC.
const NOW: u64 = 1_794_910_800_000;

#[test]
fn the_default_file_is_new_in_the_exports_folder_and_a_second_one_never_overwrites_the_first() {
    let root = scratch();
    let dir = root.join("exports");
    let c = conversation("tui-1a2b3c4d", "¿Cómo va el build? (rama main)");
    let first = write(&dir, None, &c, "uno", NOW).unwrap();
    assert_eq!(first, dir.join("aether-como-va-el-build-rama-main-2026-11-17.md"));
    assert!(first.is_absolute());
    let second = write(&dir, None, &c, "dos", NOW).unwrap();
    assert_eq!(second, dir.join("aether-como-va-el-build-rama-main-2026-11-17-2.md"));
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "uno", "the first file is untouched");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "dos");
    let untitled = write(&dir, None, &conversation("tui-9f9f9f9f", "sin título"), "tres", NOW).unwrap();
    assert_eq!(untitled.file_name().unwrap(), "aether-tui-9f9f9f9f-2026-11-17.md", "no title: the id");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_typed_relative_path_stays_inside_the_exports_folder_and_an_existing_file_is_refused() {
    let root = scratch();
    let dir = root.join("exports");
    let c = conversation("tui", "Notas");
    let path = write(&dir, Some("semana/notas"), &c, "uno", NOW).unwrap();
    assert_eq!(path, dir.join("semana").join("notas.md"), "relative to exports, `.md` added");
    let again = write(&dir, Some("semana/notas.md"), &c, "dos", NOW);
    assert_eq!(again, Err(format!("ya existe {}: no lo sobrescribo; elige otro nombre", path.display())));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "uno");
    for outside in ["../fuera.md", "semana/../../fuera.md"] {
        assert_eq!(write(&dir, Some(outside), &c, "x", NOW), Err("una ruta relativa se guarda dentro de la carpeta exports y no puede salir de ella; escribe una ruta absoluta".to_owned()), "{outside}");
    }
    assert!(!root.join("fuera.md").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_typed_absolute_path_is_used_as_typed_in_a_folder_that_must_exist() {
    let root = scratch();
    let dir = root.join("exports");
    let c = conversation("tui", "Notas");
    let target = root.join("informe.txt");
    assert_eq!(write(&dir, Some(&target.to_string_lossy()), &c, "uno", NOW).unwrap(), target, "its own extension is kept");
    let missing = root.join("no-existe").join("x.md");
    let folder = std::path::absolute(root.join("no-existe")).unwrap();
    assert_eq!(write(&dir, Some(&missing.to_string_lossy()), &c, "x", NOW), Err(format!("la carpeta {} no existe", folder.display())));
    assert!(!dir.exists(), "an absolute export creates no exports folder");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_markdown_has_a_header_and_every_turn_oldest_first_with_aether_answers_as_shown() {
    let turns = [
        AetherTurn { id: 1, ts: NOW, role: "user".into(), text: "¿cómo va?".into() },
        AetherTurn { id: 2, ts: NOW + 5_000, role: "aether".into(), text: r#"{"say":"Va **bien**."}"#.into() },
    ];
    let text = markdown(&conversation("tui", "Build"), &turns, "Proveedor: agy · modelo: canned · esfuerzo: sin niveles", NOW);
    assert_eq!(text, "# Build\n\n- Conversación: `tui`\n- Exportada: 2026-11-17 10:20:00Z\n- Proveedor: agy · modelo: canned · esfuerzo: sin niveles\n- Turnos: 2\n\n---\n\
        \n### Tú · 2026-11-17 10:20:00Z\n\n¿cómo va?\n\
        \n### AETHER · 2026-11-17 10:20:05Z\n\nVa **bien**.\n");
}
