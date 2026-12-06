//! `appproxyd` reads a static list of app definitions and reports what it
//! found. Serving the applications is not implemented in this version.

mod config;

use clap::{Parser, Subcommand};
use config::{Config, ConfigError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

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
    /// Serve the applications. Not implemented in this version.
    Serve {
        /// The configuration file to read.
        #[arg(short, long, default_value = "application.yml")]
        config: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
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
        Command::Serve { .. } => {
            eprintln!("error: serve is not implemented in this version");
            ExitCode::from(3)
        }
    }
}

fn check(path: &Path) -> Result<String, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| ConfigError::Unreadable(path.display().to_string()))?;
    let config = Config::from_yaml(&text)?;
    Ok(config.report(&path.display().to_string()))
}
