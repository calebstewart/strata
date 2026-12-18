//! strata: command-line client for strata-core.
//!
//! Placeholder: commands such as `strata project open` arrive with the daemon
//! in #3.

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V" | "version") => {
            println!("strata {}", env!("CARGO_PKG_VERSION"));
        }
        _ => {
            eprintln!("usage: strata --version");
            eprintln!(
                "(no other commands yet; see https://github.com/calebstewart/strata/issues/3)"
            );
            std::process::exit(2);
        }
    }
}
