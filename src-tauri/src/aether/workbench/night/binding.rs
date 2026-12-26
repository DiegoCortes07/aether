//! A visual verdict names the two actual artifacts delivered to this reviewer.
use super::{digest, Candidate, Value};
use std::{fs, path::Path};

pub(super) fn screenshots(c: &Candidate) -> Result<[String; 2], String> {
    let capture = |v: &Value| -> Result<String, String> {
        let name = v["path"].as_str().ok_or("falta captura")?;
        let path = Path::new(name);
        let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
        if !path.is_absolute()
            || !meta.is_file()
            || meta.len() > 16 * 1024 * 1024
            || v["sha256"] != digest(&fs::read(path).map_err(|e| e.to_string())?)
        {
            return Err("la captura ya no coincide con el artefacto verificado".into());
        }
        Ok(name.to_owned())
    };
    if c.after["sha"] != c.sha || c.after["sha256"] == c.before["sha256"] {
        return Err("sin cambio visual verificable en el candidato".into());
    }
    Ok([capture(&c.before)?, capture(&c.after)?])
}

pub(super) fn visual_proof(c: &Candidate, reply: &str) -> Result<(), String> {
    let [before, after] = screenshots(c)?;
    let result: Value = serde_json::from_str(reply).map_err(|_| "respuesta visual inválida")?;
    if result["visual"]["before"] != before || result["visual"]["after"] != after {
        return Err("el crítico no identificó las capturas verificadas".into());
    }
    Ok(())
}
