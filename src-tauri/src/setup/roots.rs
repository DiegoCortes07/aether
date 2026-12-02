//! Step 4: working roots. The default one is `%USERPROFILE%\Documents\GitHub`; others are saved with `Memory::aether_add_root`
//! (audited) after `root_is_acceptable`, the check `/roots add` makes.
use super::{Ask, Env, Prompter};
use crate::aether::workspace::root_is_acceptable;
use crate::persistence::Memory;
use std::path::PathBuf;

pub(crate) fn default_root(env: &Env) -> Option<PathBuf> {
    env.home.as_ref().map(|h| h.join("Documents").join("GitHub"))
}

pub(crate) fn run(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Ask<()> {
    match default_root(env) {
        Some(dir) if dir.is_dir() => p.say(&format!("La carpeta por defecto {} existe y AETHER ya la usa como raíz.", dir.display())),
        Some(dir) => {
            p.say(&format!("La carpeta por defecto {} no existe.", dir.display()));
            if p.yes_no("¿Crearla ahora?", false)? {
                match std::fs::create_dir_all(&dir) {
                    Ok(()) => p.say("Carpeta creada."),
                    Err(e) => p.say(&format!("No se pudo crear la carpeta ({}).", e.kind())),
                }
            }
        }
        None => p.say("No se pudo ubicar tu carpeta de perfil: no hay raíz por defecto."),
    }
    while p.yes_no("¿Añadir otra carpeta como raíz de trabajo?", false)? {
        let typed = p.text("Ruta absoluta de la carpeta (vacío para terminar)")?;
        if typed.trim().is_empty() { break; }
        let real = match root_is_acceptable(&typed) {
            Ok(real) => real,
            Err(why) => {
                p.say(&format!("No se puede usar esa carpeta: {why}."));
                continue;
            }
        };
        if !p.yes_no(&format!("¿Añadir {} como raíz de trabajo?", real.display()), true)? { continue; }
        match memory.aether_add_root(&real.to_string_lossy(), env.now_ms) {
            Ok(()) => p.say("Raíz añadida (queda en el registro de auditoría)."),
            Err(e) => p.say(&format!("No se pudo guardar la raíz: {e}.")),
        }
    }
    Ok(())
}
