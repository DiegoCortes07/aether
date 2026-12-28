use std::io;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = aether_node::cli(&args, io::stdin().lock(), io::stdout().lock());
    std::process::exit(status);
}
