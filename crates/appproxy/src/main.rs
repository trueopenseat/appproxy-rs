//! appproxyd reads a configuration file, reports what it defines, and serves
//! the applications it lists.

use appproxy::config::{Config, ConfigError};
use appproxy::state::AppState;
use appproxy::{serve, server};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    name = "appproxyd",
    version,
    about = "Serves containerised data applications to signed-in users, one instance per user."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Read a configuration file and report what it defines.
    Check {
        /// The configuration file to read.
        #[arg(short, long, default_value = "application.yml")]
        config: PathBuf,
        /// Print the report as JSON instead of lines of text.
        #[arg(long)]
        json: bool,
    },
    /// Serve the applications the configuration file lists.
    Serve {
        /// The configuration file to read.
        #[arg(short, long, default_value = "application.yml")]
        config: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("error: cannot start the runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async move {
        match cli.command {
            Command::Check { config, json } => match check(&config, json) {
                Ok(report) => {
                    print!("{report}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::FAILURE
                }
            },
            Command::Serve { config } => match run(&config).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::FAILURE
                }
            },
        }
    })
}

/// Read a configuration file, with the keys of it this version does not know.
fn read(path: &Path) -> Result<(Config, Vec<String>), ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| ConfigError::Unreadable(path.display().to_string()))?;
    Config::parse(&text)
}

/// Say which keys of the file this version does not read. A key that is not
/// read is ignored, so this is a warning and not an error.
fn warn(unknown: &[String]) {
    for key in unknown {
        eprintln!("warning: unknown key {key}");
    }
}

fn check(path: &Path, json: bool) -> Result<String, ConfigError> {
    let (config, unknown) = read(path)?;
    warn(&unknown);
    let path = path.display().to_string();
    Ok(if json {
        config.report_json(&path)
    } else {
        config.report(&path)
    })
}

async fn run(path: &Path) -> Result<(), String> {
    let (config, unknown) = read(path).map_err(|error| error.to_string())?;
    warn(&unknown);
    let config = Arc::new(config);
    let state = AppState::from_config(config.clone()).map_err(|error| error.to_string())?;
    let report = state.recover().await;
    println!(
        "recovered {} instances and {} shared containers; {} are gone; {} belong to unknown definitions",
        report.adopted.len(),
        report.adopted_shared.len(),
        report.gone.len(),
        report.unknown.len()
    );
    if !report.unknown.is_empty() {
        println!(
            "{} containers belong to definitions that are gone; an administrator stops them from /admin or /api/unknown",
            report.unknown.len()
        );
    }
    let listen = config.listen();
    let mut server = serve(state.clone(), &listen)
        .await
        .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
    println!("appproxyd listening on http://{}", server.addr);
    if state.open {
        eprintln!(
            "warning: no users and no OpenID Connect provider are configured; every request is the user anonymous"
        );
    }
    server::wait_for_shutdown().await;
    server.stop();
    let stopped = state.engine.shutdown().await;
    println!("stopped {stopped} instances");
    Ok(())
}
