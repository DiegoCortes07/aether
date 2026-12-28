fn main() {
    let mut args = std::env::args_os();
    let executable = args.next().unwrap_or_default();
    let shim_args: Vec<_> = args.collect();
    if shim_args.len() == 1 && shim_args[0] == "--compute-smoke" {
        println!("aether-compute-smoke/v1 aether-worktrees");
        return;
    }
    if let Some(code) = aether_worktrees::shim::dispatch(&executable, &shim_args) {
        std::process::exit(code);
    }
    let args: Vec<String> = shim_args.into_iter().map(|arg| arg.into_string().unwrap()).collect();
    std::process::exit(aether_worktrees::cli::run(&args));
}
