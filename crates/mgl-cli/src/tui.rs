//! The TUI is an optional client of the exact mgl binary that launched it.
use super::*;
use std::io::IsTerminal;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};

#[derive(Args)]
pub(super) struct Options {
    /// Save downloads here (default ~/Downloads/MGL).
    #[arg(long)]
    downloads: Option<PathBuf>,
    /// Leave execution to a separate mgl run --watch process.
    #[arg(long)]
    external_worker: bool,
}

// Drop the private staging directory before entering curses. Isolated mode ignores
// PYTHONPATH, user site packages and the caller's working directory.
const BOOT: &str = r#"
import sys, pathlib
root = pathlib.Path(sys.argv.pop(1))
sys.path.insert(0, str(root))
try:
    if sys.version_info < (3, 10):
        sys.exit('mgl tui requires Python 3.10 or later with curses.')
    try:
        import terminal, launch
    except ImportError:
        sys.exit('Install Python 3.10+ with curses to use mgl tui.')
finally:
    sys.path.pop(0)
    for name in ('terminal.py', 'engine.py', 'launch.py'):
        (root / name).unlink()
    root.rmdir()
launch.launch()
"#;

pub(super) fn run(cli: &Cli, options: &Options) -> std::io::Result<ExitCode> {
    if cli.json {
        println!(
            "{}",
            json!({"error":"invalid_input","message":"The TUI is interactive. Omit --json."})
        );
        return Ok(ExitCode::from(2));
    }
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("mgl tui needs an interactive terminal. For scripts use mgl --json.");
        return Ok(ExitCode::from(2));
    }
    let dir = tempfile::Builder::new()
        .prefix("mgl-tui-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    for (name, contents) in [
        (
            "terminal.py",
            include_bytes!("../../../ui/terminal.py").as_slice(),
        ),
        (
            "engine.py",
            include_bytes!("../../../ui/engine.py").as_slice(),
        ),
        (
            "launch.py",
            include_bytes!("../../../ui/__main__.py").as_slice(),
        ),
    ] {
        std::fs::write(dir.path().join(name), contents)?;
    }
    let mut python = std::process::Command::new("python3");
    python
        .args(["-I", "-B", "-c", BOOT])
        .arg(dir.path())
        .arg("--bin")
        .arg(std::env::current_exe()?)
        .arg("--state-dir")
        .arg(std::path::absolute(&cli.state_dir)?);
    if let Some(path) = &options.downloads {
        python.arg("--downloads").arg(std::path::absolute(path)?);
    }
    if options.external_worker {
        python.arg("--external-worker");
    }
    // Keep the controlling terminal and signal delivery with the foreground process.
    Err(python.exec())
}
