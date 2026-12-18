//! strata-core: the daemon that will own projects, windows, tabs, agents,
//! notifications and the lock state.
//!
//! This is a placeholder so the flake and home-manager module have a real
//! unit to run. The daemon itself is #3.

fn main() {
    if std::env::args().any(|arg| arg == "--version" || arg == "-V") {
        println!("strata-core {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    eprintln!(
        "strata-core {} (placeholder) started",
        env!("CARGO_PKG_VERSION")
    );

    // Nothing to do yet. SIGTERM's default action ends the process, which is
    // what `systemctl --user stop` sends, so no signal handling is needed.
    loop {
        std::thread::park();
    }
}
