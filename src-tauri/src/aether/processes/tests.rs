use super::*;
use super::command::Recipe;

#[test]
fn server_and_build_recipes_are_argv_not_shell_strings() {
    for input in ["npm run dev", "pnpm dev", "npm start", "node server.js", "dotnet run",
                  "cargo run --release", "go run .", "python -m http.server 8080"] {
        assert_eq!(Recipe::parse(input).unwrap().kind, Kind::Server, "{input}");
    }
    for input in ["npm run build", "pnpm build", "cargo build --release", "dotnet build", "go build ./..."] {
        assert_eq!(Recipe::parse(input).unwrap().kind, Kind::Build, "{input}");
    }
    assert_eq!(Recipe::parse("npm run dev -- --port 5173").unwrap().args,
        ["run", "dev", "--", "--port", "5173"]);
    let http = Recipe::parse("python -m http.server 8080").unwrap();
    assert_eq!(http.args, ["-I", "-m", "http.server", "8080", "--bind", "127.0.0.1"]);
    for bad in ["", "sh -c whoami", "npm run dev; rm foo", "npm run dev\nwhoami", "npm exec dev",
                "npm run dev -- --host 0.0.0.0", "npm run dev -- --port 99999", "npm run preinstall",
                "node -e alert()", "node ../server.js", "cargo build --config /etc/x", "python -c pass",
                "python -m http.server 0", "git push --force", "git reset --hard", "git -C ../x pull"] {
        assert!(Recipe::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn build_destination_questions_stay_out_of_automatic_local_routing() {
    for input in ["compila el proyecto", "compila localmente", "lleva a compilar a la nube", "¿compilo?"] {
        assert_eq!(super::routing::direct_tool(input), None, "{input}");
    }
    assert_eq!(super::routing::direct_tool("git status"), Some("git_status o git"));
    assert_eq!(super::routing::direct_tool("git switch build"), Some(TOOL));
    assert_eq!(super::routing::direct_tool("pnpm build"), None);
}

#[test]
fn git_command_strings_do_not_accept_file_lists_or_extra_options() {
    for input in ["git switch feature/topic", "git pull", "git merge feature/topic"] {
        assert_eq!(Recipe::parse(input).unwrap().kind, Kind::Git, "{input}");
    }
    for input in ["git merge --abort", "git merge a b", "git merge refs/heads/topic", "git merge topic;git",
                  "git add .", "git commit -am all", "git push", "git push --force", "git checkout -b new", "git switch --detach main",
                  "git switch ../other", "git pull --rebase", "git pull origin main", "git -C ../other pull",
                  "git reset --hard", "git fetch https://evil.example/repo", "git switch main; git pull"] {
        assert!(Recipe::parse(input).is_err(), "{input}");
    }
}

#[test]
fn file_arguments_cannot_be_attached_to_unrelated_processes_or_used_as_flags() {
    use serde_json::json;
    for args in [
        json!({"command":"git pull", "paths":["one"]}),
        json!({"command":"git switch main", "message":"test"}),
        json!({"command":"node server.js", "paths":["one"]}),
        json!({"command":"git add", "paths":["one"], "force":true}),
        json!({"command":"git commit", "message":"all"}),
        json!({"command":"git add", "paths":[]}),
    ] {
        assert!(Recipe::from_args(&args).is_err(), "{args}");
    }
}

#[test]
fn npm_approval_is_bound_to_a_local_manifest_and_the_actual_script() {
    let root = std::env::temp_dir().join(format!("aether-recipe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let manifest = root.join("package.json");
    let recipe = Recipe::parse("npm run dev").unwrap();
    assert!(recipe.fingerprint(&root).is_err());
    std::fs::write(&manifest, r#"{"scripts":{"start":"node server.js"}}"#).unwrap();
    assert!(recipe.fingerprint(&root).is_err());
    std::fs::write(&manifest, r#"{"scripts":{"dev":"vite"}}"#).unwrap();
    let first = recipe.fingerprint(&root).unwrap();
    std::fs::write(&manifest, r#"{"scripts":{"dev":"vite --port 3000"}}"#).unwrap();
    assert_ne!(first, recipe.fingerprint(&root).unwrap());
    std::fs::remove_file(manifest).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn the_model_reads_the_last_whole_lines_without_colours_or_keys() {
    assert_eq!(last_lines("vite v5\r\n\r\n\u{1b}[31merror\u{1b}[0m: \"falta\" index.html\r\n"), "vite v5\nerror: 'falta' index.html");
    // A colour in the middle does not hide a key.
    let shown = last_lines("token ghp_abcdefghij\u{1b}[1mklmnopqrstuvwxyz0123\nlisto\n");
    assert!(!shown.contains("abcdefghij") && !shown.contains("klmnopqrst") && shown.ends_with("\nlisto"), "{shown}");
    // A full tail starts anywhere: what is left of its first line may be half a key, which nothing would recognise.
    let full = format!("mitad-de-una-clave\n{}", "0123456\n".repeat(TAIL_BYTES / 8));
    let kept = last_lines(&full);
    assert_eq!(kept.lines().count(), OUTPUT_LINES);
    assert!(!last_lines(&format!("mitad-de-una-clave\nfin{}", " ".repeat(TAIL_BYTES))).contains("mitad"));
    assert_eq!(last_lines("  \n\n"), "");
}

fn running(registry: &Registry, kind: Kind, label: &str) -> Arc<Running> {
    registry.register(kind, label.to_owned(), None).unwrap()
}

#[test]
fn stop_the_server_addresses_only_the_owned_server_not_a_build_or_an_os_pid() {
    let registry = Registry::default();
    let build = running(&registry, Kind::Build, "cargo build");
    let server = running(&registry, Kind::Server, "npm run dev");
    let list = registry.control("qué procesos están activos?").unwrap();
    assert!(list.contains("p1") && list.contains("p2") && list.contains("npm run dev"));
    for input in ["no mates el servidor", "dile que mate el servidor", "¿qué significa mata el servidor?",
                  "mata el servidor y cambia de rama", "si falla, mata el servidor", "mata el servidor de otro proyecto"] {
        assert!(registry.control(input).is_none(), "{input}");
    }
    assert!(registry.control("/kill 123").unwrap().contains("p"));
    assert!(!server.stopping() && !build.stopping());
    let reply = registry.control("Mata el servidor, por favor.").unwrap();
    assert!(reply.contains("p2"), "{reply}");
    assert!(server.stopping() && !build.stopping());
    drop(server);
    assert!(!registry.list().contains("p2"));
    assert!(registry.control("mata el servidor").unwrap().contains("No hay"));
    assert!(!build.stopping());
}

#[test]
fn ambiguous_server_stop_requires_an_exact_live_id_and_never_reuses_it() {
    let registry = Registry::default();
    let a = running(&registry, Kind::Server, "npm start");
    let b = running(&registry, Kind::Server, "cargo run");
    let reply = registry.control("mata el servidor").unwrap();
    assert!(reply.contains("/kill p1") && reply.contains("/kill p2"), "{reply}");
    assert!(!a.stopping() && !b.stopping());
    registry.control("/kill p2").unwrap();
    assert!(b.stopping() && !a.stopping());
    drop(b);
    let c = running(&registry, Kind::Server, "dotnet run");
    registry.control("mata el proceso p2").unwrap();
    assert!(!a.stopping() && !c.stopping());
    assert!(registry.list().contains("p3"));
    registry.shutdown();
    assert!(a.stopping() && c.stopping());
    assert!(registry.register(Kind::Build, "cargo build".into(), None).is_err());
}

#[test]
fn a_separate_chat_backend_cannot_stop_another_backends_work() {
    let first = Registry::default();
    let second = Registry::default();
    let task = running(&first, Kind::Git, "git pull --ff-only");
    assert!(second.control("/kill p1").unwrap().contains("No hay"));
    assert!(!task.stopping());
    assert!(first.control("/processes p1").unwrap().contains("git pull"));
    assert!(first.control("cancela el proceso p1").unwrap().contains("p1"));
    assert!(task.stopping());
}
