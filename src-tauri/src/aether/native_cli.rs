//! Optional, ordinary provider CLI sessions augmented with Aether's standalone MCP server.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

pub(crate) const FLAG: &str = "--cli";
const SERVER: &str = "aether";

/// The interactive child command and any private configuration that must outlive it.
struct Prepared {
    command: Command,
    _resource: Option<Resource>,
}

enum Resource {
    Claude { _file: crate::assistant_claude_native::TempFile },
    Agy { _staged: crate::assistant_agy_native::StagedGeminiDir },
}

/// Test seam for deterministic launcher construction. Production resolves both argv lists first.
#[cfg(test)]
fn prepare_with(
    provider: &str,
    root: &Path,
    provider_argv: &[OsString],
    aether_argv: &[OsString],
) -> Result<Prepared, String> {
    prepare_inner(provider, root, provider_argv, aether_argv, None, false)
}

fn prepare_inner(
    provider: &str,
    root: &Path,
    provider_argv: &[OsString],
    aether_argv: &[OsString],
    agy_source: Option<&Path>,
    opencode_config_present: bool,
) -> Result<Prepared, String> {
    let provider = match provider {
        "claude" | "codex" | "agy" | "opencode" => provider,
        _ => return Err("Proveedor no compatible".into()),
    };

    // Reuse the application's existing local-root policy before doing any provider setup.
    let root_text = root.to_str().ok_or("La ruta debe ser texto válido")?;
    let root = crate::aether::workspace::root_is_acceptable(root_text)?;
    if !root.is_dir() { return Err("La ruta debe ser una carpeta local existente".into()); }
    if provider_argv.is_empty() || aether_argv.len() != 4
        || aether_argv[1] != "--mcp-serve" || aether_argv[2] != "--root"
        || Path::new(&aether_argv[3]) != root.as_path()
    {
        return Err("No se pudo preparar el servidor MCP local".into());
    }
    if aether_argv.iter().any(|arg| arg.is_empty()) {
        return Err("No se pudo preparar el servidor MCP local".into());
    }

    // These native CLIs keep their ordinary profiles, defaults, permissions and non-Aether settings.
    // Refuse only explicit conflicts instead of silently replacing a provider-supplied config.
    if provider == "claude" && provider_argv.iter().any(|arg| arg == "--mcp-config") {
        return Err("Claude ya recibió una configuración MCP explícita".into());
    }
    if provider == "agy" && provider_argv.iter().any(|arg| arg == "--gemini-dir") {
        return Err("AGY ya recibió un directorio de configuración explícito".into());
    }
    if provider == "codex" && provider_argv.iter().any(|arg| arg.to_string_lossy().contains("mcp_servers.aether")) {
        return Err("Codex ya recibió una configuración MCP explícita para Aether".into());
    }
    if provider == "opencode" && opencode_config_present {
        return Err("OpenCode ya recibió OPENCODE_CONFIG_CONTENT; no se reemplazó".into());
    }

    let command_text = aether_argv[0].to_str().ok_or("La ruta del ejecutable debe ser texto válido")?;
    let args_text: Vec<&str> = aether_argv[1..].iter().map(|arg| arg.to_str().ok_or("Los argumentos MCP deben ser texto válido")).collect::<Result<_, _>>()?;
    // Codex embeds these values in TOML strings which cross platform command shims. Keep the existing
    // helper's exact conservative alphabet policy; JSON-based adapters preserve ordinary spaces safely.
    if provider == "codex" && !std::iter::once(command_text).chain(args_text.iter().copied()).all(crate::assistant_codex_native::plain) {
        return Err("La ruta contiene caracteres no admitidos por la configuración segura de Codex".into());
    }
    let config = serde_json::json!({"mcpServers": {SERVER: {
        "command": command_text,
        "args": args_text,
    }}});

    let mut command = Command::new(&provider_argv[0]);
    command.args(&provider_argv[1..]).current_dir(&root);
    let resource = match provider {
        "claude" => {
            let path = std::env::temp_dir().join(format!("aether-cli-mcp-{}.json", uuid::Uuid::new_v4()));
            let resource = crate::assistant_claude_native::TempFile::create(&path, &serde_json::to_vec(&config).map_err(|_| "No se pudo serializar la configuración MCP")?)
                .map_err(|_| "No se pudo crear la configuración MCP privada")?;
            command.args([OsStr::new("--mcp-config"), resource.path().as_os_str()]);
            Some(Resource::Claude { _file: resource })
        }
        "codex" => {
            let literal = |text: &str| format!("'{text}'");
            let args = args_text.iter().map(|arg| literal(arg)).collect::<Vec<_>>().join(",");
            command.args([OsStr::new("-c"), OsStr::new(&format!("mcp_servers.{SERVER}.command={}", literal(command_text)))])
                .args([OsStr::new("-c"), OsStr::new(&format!("mcp_servers.{SERVER}.args=[{args}]"))]);
            None
        }
        "agy" => {
            let source = agy_source.filter(|path| path.is_dir());
            let staged = crate::assistant_agy_native::StagedGeminiDir::create(&config, source)
                .map_err(|_| "No se pudo preparar la configuración MCP privada para AGY")?;
            command.args([OsStr::new("--gemini-dir"), staged.path().as_os_str()]);
            Some(Resource::Agy { _staged: staged })
        }
        "opencode" => {
            let config = serde_json::json!({"mcp": {SERVER: {
                "type": "local",
                "command": aether_argv.iter().map(|arg| arg.to_str().ok_or("Los argumentos MCP deben ser texto válido")).collect::<Result<Vec<_>, _>>()?,
            }}});
            let text = serde_json::to_string(&config).map_err(|_| "No se pudo serializar la configuración MCP")?;
            command.env("OPENCODE_CONFIG_CONTENT", text);
            None
        }
        _ => unreachable!(),
    };
    Ok(Prepared { command, _resource: resource })
}

fn agy_source() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from).map(|home| home.join(".gemini"))
}

fn launch_status(status: ExitStatus) -> i32 { status.code().unwrap_or(1) }

fn parse_args(args: &[OsString]) -> Result<(&str, &Path), String> {
    match args {
        [provider, root_flag, root] if root_flag == "--root" => {
            let provider = provider.to_str().ok_or("Proveedor no compatible")?;
            Ok((provider, Path::new(root)))
        }
        _ => Err("Uso: aether-tui --cli <claude|codex|agy|opencode> --root <carpeta absoluta existente>".into()),
    }
}

pub(crate) fn main(args: &[OsString]) -> i32 {
    let (provider, requested_root) = match parse_args(args) {
        Ok(args) => args,
        Err(why) => { eprintln!("{why}"); return 2; }
    };
    let Some(root_text) = requested_root.to_str() else { eprintln!("La ruta debe ser texto válido"); return 2; };
    let root = match crate::aether::workspace::root_is_acceptable(root_text) {
        Ok(root) if root.is_dir() => root,
        Ok(_) => { eprintln!("La ruta debe ser una carpeta local existente"); return 2; }
        Err(why) => { eprintln!("No se puede usar esa carpeta: {why}"); return 2; }
    };
    let Some(provider_argv) = crate::terminal::protocol::query_argv(provider, &[], &|key| std::env::var(key).ok()) else {
        eprintln!("No se encontró la CLI solicitada");
        return 2;
    };
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(_) => { eprintln!("No se pudo localizar Aether para el servidor MCP"); return 2; }
    };
    let aether_argv = [executable.into_os_string(), "--mcp-serve".into(), "--root".into(), root.as_os_str().to_owned()];
    let mut prepared = match prepare_inner(provider, &root, &provider_argv, &aether_argv, agy_source().as_deref(), std::env::var_os("OPENCODE_CONFIG_CONTENT").is_some()) {
        Ok(prepared) => prepared,
        Err(why) => { eprintln!("No se pudo preparar el lanzamiento: {why}"); return 2; }
    };
    match prepared.command.status() {
        Ok(status) => launch_status(status),
        Err(_) => { eprintln!("No se pudo iniciar la CLI solicitada"); 2 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn test_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

    fn argv(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    fn prepared(provider: &str, root: &Path) -> Prepared {
        let provider_argv = argv(&["fake-provider", "--existing-option", "keep-me"]);
        let aether_argv = [OsString::from("fake aether-tui"), OsString::from("--mcp-serve"), OsString::from("--root"), root.as_os_str().to_owned()];
        prepare_with(provider, root, &provider_argv, &aether_argv).expect("launcher should be prepared without starting a provider")
    }

    #[test]
    fn launcher_rejects_relative_and_missing_roots_before_resolving_or_spawning_a_cli() {
        let folder = test_root();
        let relative = Path::new("relative-workspace");
        let missing = folder.join(format!("target/aether-native-cli-missing-{}", uuid::Uuid::new_v4()));
        for root in [relative, missing.as_path()] {
            assert!(prepare_with("claude", root, &argv(&["fake-provider"]), &argv(&["fake-aether-tui"])).is_err(),
                "root must be an existing absolute local folder");
        }
        let _valid = prepared("claude", &folder);
    }

    #[test]
    fn launcher_preserves_provider_arguments_and_sets_the_requested_root_as_cwd() {
        let root = test_root();
        let launch = prepared("claude", &root);
        assert_eq!(launch.command.get_current_dir(), Some(root.as_path()));
        let args: Vec<_> = launch.command.get_args().collect();
        assert!(args.windows(2).any(|pair| pair[0] == "--existing-option" && pair[1] == "keep-me"));
        assert!(!args.iter().any(|arg| *arg == "--mcp-serve"), "server arguments belong to MCP, never the provider");
    }

    #[test]
    fn each_provider_receives_only_its_native_aether_mcp_configuration() {
        let root = test_root();
        for provider in ["claude", "codex", "agy", "opencode"] {
            let launch = prepared(provider, &root);
            let args: Vec<_> = launch.command.get_args().collect();
            let env: Vec<_> = launch.command.get_envs().collect();
            match provider {
                "claude" => {
                    let path = args.windows(2).find(|pair| pair[0] == "--mcp-config").expect("Claude MCP config path")[1];
                    let value: serde_json::Value = serde_json::from_slice(&fs::read(PathBuf::from(path)).unwrap()).unwrap();
                    assert_eq!(value["mcpServers"]["aether"]["args"], serde_json::json!(["--mcp-serve", "--root", root.to_string_lossy()]));
                }
                "codex" => {
                    let config: Vec<_> = args.iter().filter_map(|arg| arg.to_str()).collect();
                    assert!(config.iter().any(|arg| arg.contains("mcp_servers.aether.command='fake aether-tui'")), "Codex TOML preserves spaces without shell assembly");
                    assert!(config.iter().any(|arg| arg.contains("mcp_servers.aether.args")));
                }
                "agy" => {
                    let path = args.windows(2).find(|pair| pair[0] == "--gemini-dir").expect("AGY isolated config dir")[1];
                    let mcp = PathBuf::from(path).join("config").join("mcp_config.json");
                    let value: serde_json::Value = serde_json::from_slice(&fs::read(mcp).unwrap()).unwrap();
                    assert_eq!(value["mcpServers"]["aether"]["args"][0], "--mcp-serve");
                }
                "opencode" => {
                    let raw = env.iter().find(|(key, _)| *key == "OPENCODE_CONFIG_CONTENT").and_then(|(_, value)| *value).expect("OpenCode inline config");
                    let value: serde_json::Value = serde_json::from_str(raw.to_str().unwrap()).unwrap();
                    assert_eq!(value["mcp"]["aether"]["command"], serde_json::json!(["fake aether-tui", "--mcp-serve", "--root", root.to_string_lossy()]));
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn private_provider_config_is_removed_when_the_prepared_launch_is_dropped() {
        let root = test_root();
        let launch = prepared("claude", &root);
        let args: Vec<_> = launch.command.get_args().collect();
        let path = PathBuf::from(args.windows(2).find(|pair| pair[0] == "--mcp-config").unwrap()[1]);
        assert!(path.is_file(), "private config exists for the lifetime of its prepared launch");
        drop(launch);
        assert!(!path.exists(), "private MCP config is removed after launch resources are dropped");
    }
}
