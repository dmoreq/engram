//! Entry point: parse the CLI, hand it to [`service::execute`], and map the
//! outcome to stdout/stderr and the exit code. Panic-free boundary: a panic
//! aborts with exit 6, never partial stdout.
#![forbid(unsafe_code)]

use std::io::{self, Write};

use engram::{cli, error, journal, mcp, service, walk};

use clap::Parser;
use error::EgError;

fn main() {
    let cli = cli::Cli::parse();
    let root_arg = cli.root.clone();
    let no_journal = cli.no_journal;
    // The MCP server is a protocol loop, not a one-shot command; it journals
    // each tool call itself. Doctor and usage read (not write) the journal.
    let journaled = !no_journal
        && !matches!(
            cli.cmd,
            cli::Cmd::Doctor { .. }
                | cli::Cmd::Usage { .. }
                | cli::Cmd::Session { .. }
                | cli::Cmd::Mcp { .. }
                | cli::Cmd::Dashboard { .. }
        );
    let started = std::time::Instant::now();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(cli, no_journal, journaled)
    }));
    let latency_us = started.elapsed().as_micros() as u64;
    let exit = exit_code_of(result, root_arg.as_deref(), latency_us, journaled);
    std::process::exit(exit);
}

fn write_stream(stream: &mut impl Write, text: &str) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

/// Map the run outcome to an exit code. Closed stderr never panics with exit 101;
/// closed stdout maps to exit 0 only when the command itself succeeded.
fn exit_code_of(
    result: std::thread::Result<Result<i32, EgError>>,
    root_arg: Option<&std::path::Path>,
    latency_us: u64,
    journaled: bool,
) -> i32 {
    match result {
        Ok(Ok(code)) => code,
        Ok(Err(e)) => {
            let mut err = io::stderr().lock();
            let _ = writeln!(err, "{e}");
            let _ = err.flush();
            e.exit_code()
        }
        Err(_) => {
            if journaled {
                let root = walk::discover_root(root_arg).ok();
                journal::finalize(root.as_deref(), 6, latency_us);
            }
            let mut err = io::stderr().lock();
            let _ = writeln!(err, "eg: internal: unexpected panic — no output written");
            let _ = err.flush();
            6
        }
    }
}

/// Execute one command and write its output. Always flush stderr first so an
/// ambiguous query (exit 2) piped into an early-closing reader keeps its error
/// code and diagnostics.
fn run(cli: cli::Cli, no_journal: bool, journaled: bool) -> Result<i32, EgError> {
    let (root, cmd) = (cli.root, cli.cmd);
    if let cli::Cmd::Mcp { compact } = cmd {
        mcp::serve(root.as_deref(), no_journal, compact)?;
        return Ok(0);
    }
    if let cli::Cmd::Dashboard {
        local,
        refresh_ms,
        no_color,
        recap,
        lang,
        theme,
    } = cmd
    {
        let parsed_lang = match lang.as_deref() {
            Some(s) => Some(engram::dashboard::Lang::parse(s).ok_or_else(|| {
                EgError::Usage(format!("invalid --lang '{s}': expected en or vi"))
            })?),
            None => None,
        };
        let parsed_theme = match theme.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
            None | Some("auto") => engram::dashboard::ThemeMode::Auto,
            Some("dark") => engram::dashboard::ThemeMode::Dark,
            Some("light") => engram::dashboard::ThemeMode::Light,
            Some(other) => {
                return Err(EgError::Usage(format!(
                    "invalid --theme '{other}': expected dark or light"
                )))
            }
        };
        let opts = engram::dashboard::DashboardOpts {
            root: root.as_deref(),
            local,
            refresh_ms,
            no_color,
            recap,
            lang: parsed_lang,
            theme: parsed_theme,
        };
        return engram::dashboard::run_dashboard(&opts).map(|()| 0);
    }
    let exec = service::execute(&cmd, root.as_deref(), service::Surface::Cli, journaled);
    {
        let mut err = io::stderr().lock();
        let _ = write_stream(&mut err, &exec.stderr);
    }
    let mut out = io::stdout().lock();
    match write_stream(&mut out, &exec.stdout) {
        Ok(()) => Ok(exec.exit_code),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(exec.exit_code),
        Err(e) => Err(EgError::Internal(format!("stdout write failed: {e}"))),
    }
}
