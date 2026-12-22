//! The rex-annotate command. Its subcommands are still served by the Python CLI in bin/.

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version") | Some("-V") => println!("rex-annotate {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("rex-annotate (Rust): no commands yet; use bin/rex-annotate");
            std::process::exit(2);
        }
    }
}
