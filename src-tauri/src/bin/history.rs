#[path = "../history_cli.rs"]
mod history_cli;

fn main() {
    let raw: Vec<_> = std::env::args_os().skip(1).collect();
    if raw.len() == 1 && raw[0] == "--compute-smoke" {
        println!("aether-compute-smoke/v1 agent-radar-history");
        return;
    }
    let args = raw.into_iter().map(|arg| arg.into_string()).collect::<Result<Vec<_>, _>>();
    let result = args.map_err(|_| "invalid arguments; use --help".to_owned()).and_then(history_cli::execute);
    match result {
        Ok(output) => print!("{output}"),
        Err(error) => {
            eprintln!("{}", serde_json::json!({"state":"unavailable","error":error}));
            std::process::exit(2);
        }
    }
}
