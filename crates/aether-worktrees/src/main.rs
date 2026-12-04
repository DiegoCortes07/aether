fn main() {
    let mut args = std::env::args_os();
    let executable = args.next().unwrap_or_default();
    let shim_args: Vec<_> = args.collect();
    if let Some(code) = aether_worktrees::shim::dispatch(&executable, &shim_args) {
        std::process::exit(code);
    }
    let args: Vec<String> = shim_args.into_iter().map(|arg| arg.into_string().unwrap()).collect();
    std::process::exit(aether_worktrees::cli::run(&args));
}
