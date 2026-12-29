//! Starting applications.
//!
//! Behind a trait so tests can record launches instead of running them.

use std::io;
use std::path::Path;
use std::process::Stdio;

pub trait Spawner: Send + Sync {
    /// Starts `argv` in `cwd` and returns its pid without waiting for it.
    fn spawn(&self, argv: &[String], cwd: &Path) -> io::Result<i64>;
}

/// Runs the command for real. The config's launcher prefix
/// (`systemd-run --user --scope`) is already part of `argv`, so the app gets
/// its own scope and survives a restart of strata-core.
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, argv: &[String], cwd: &Path) -> io::Result<i64> {
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Its own process group, so signals aimed at the daemon's group
            // do not reach it.
            .process_group(0)
            .spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("process exited immediately"))?;
        // Reap it when it exits, so it does not linger as a zombie.
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(i64::from(pid))
    }
}
