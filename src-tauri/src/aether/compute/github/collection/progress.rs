//! A narrow projection of Actions metadata. Never a test receipt, a grant,
//! or an input to retry and delivery decisions.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    Checkout,
    Tools,
    Dependencies,
    Suite,
    Release,
    Smoke,
    Upload,
}

impl Step {
    fn known(name: &str) -> Option<Self> {
        Some(match name {
            "Checkout trusted workflow control" | "Checkout exact candidate" => Self::Checkout,
            "Set up Node.js 24" | "Install zsh for Linux console coverage"
            | "Set up isolated Rust 1.93.0 toolchain"
            | "Cache candidate build output separately from release" => Self::Tools,
            "Verify exact candidate SHA and install locked Node dependencies" => Self::Dependencies,
            "Run full test suite" => Self::Suite,
            "Build release executables" => Self::Release,
            "Smoke-test and collect available outputs" => Self::Smoke,
            "Upload platform evidence and available binaries" => Self::Upload,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Checkout => "obtener el código",
            Self::Tools => "preparar las herramientas",
            Self::Dependencies => "comprobar el commit e instalar las dependencias",
            Self::Suite => "pruebas",
            Self::Release => "release",
            Self::Smoke => "probar y reunir los ejecutables",
            Self::Upload => "guardar los resultados en Actions",
        }
    }
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub(super) struct Progress {
    running: Option<Step>,
    failed: Option<Step>,
    timed_out: bool,
}

impl Progress {
    pub(super) fn empty(&self) -> bool {
        self.running.is_none() && self.failed.is_none() && !self.timed_out
    }

    pub(super) fn read(row: &Value) -> Self {
        let mut state = Self {
            timed_out: row["conclusion"] == "timed_out",
            ..Self::default()
        };
        let Some(steps) = row["steps"].as_array().filter(|s| s.len() <= 64) else { return state };
        for step in steps {
            let Some(known) = step["name"].as_str().and_then(Step::known) else { continue };
            match (step["status"].as_str(), step["conclusion"].as_str()) {
                (Some("in_progress"), None) if row["status"] == "in_progress" => {
                    state.running = Some(known);
                }
                (Some("completed"), Some("failure" | "timed_out")) => {
                    state.failed.get_or_insert(known);
                    state.timed_out |= step["conclusion"] == "timed_out";
                }
                _ => {}
            }
        }
        state
    }

    pub(super) fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.timed_out {
            parts.push("Tiempo agotado en Actions. No se repite el trabajo.".to_owned());
        }
        if let Some(step) = self.failed {
            let mut message = format!("Falló el paso: {}.", step.label());
            if matches!(step, Step::Suite) {
                message.push_str(" Este dato no identifica la prueba ni su causa.");
            }
            parts.push(message);
        }
        if let Some(step) = self.running {
            parts.push(format!("En curso: {}.", step.label()));
        }
        parts.join(" ")
    }
}

/// Preserve only the numeric instant. Bound the year and fraction before
/// passing remote data to the project's ISO parser.
pub(super) fn expires_ms(value: &Value) -> Option<u64> {
    let s = value.as_str()?;
    let stamp = s.strip_suffix('Z')?;
    let (main, fraction) = match stamp.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (stamp, ""),
    };
    if main.len() != 19 || fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit())
        || !main.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'T',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        }) { return None; }
    crate::timeutil::parse_iso_ms(s)
}
