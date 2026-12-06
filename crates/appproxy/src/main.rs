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
            Command::Check { config } => match check(&config) {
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

fn read(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| ConfigError::Unreadable(path.display().to_string()))?;
    Config::from_yaml(&text)
}

fn check(path: &Path) -> Result<String, ConfigError> {
    let config = read(path)?;
    Ok(config.report(&path.display().to_string()))
}

async fn run(path: &Path) -> Result<(), String> {
    let config = Arc::new(read(path).map_err(|error| error.to_string())?);
    let state = AppState::from_config(config.clone()).map_err(|error| error.to_string())?;
    let report = state.recover().await;
    println!(
        "recovered {} instances and {} shared containers; {} are gone; {} belong to unknown definitions",
        report.adopted.len(),
        report.adopted_shared.len(),
        report.gone.len(),
        report.unknown.len()
    );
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
