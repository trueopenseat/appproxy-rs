//! appproxy-operator watches the AppProxy resources of a namespace and makes
//! what they describe true.

use appproxy_operator::{KubeClient, reconcile_all};
use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    name = "appproxy-operator",
    version,
    about = "Deploys appproxy servers from AppProxy resources."
)]
struct Cli {
    /// The namespace to watch. Defaults to the namespace of the pod.
    #[arg(long)]
    namespace: Option<String>,
    /// The API server. Defaults to the one of the cluster.
    #[arg(long)]
    base_url: Option<String>,
    /// A file to read the bearer token from.
    #[arg(long)]
    token_file: Option<PathBuf>,
    /// The certificate authority that signs the certificate of the API server.
    #[arg(long)]
    ca_file: Option<PathBuf>,
    /// How long to wait between passes, in seconds.
    #[arg(long, default_value_t = 30)]
    interval: u64,
    /// Make one pass and stop. Exits 1 when a resource could not be made true.
    #[arg(long)]
    once: bool,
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
    runtime.block_on(run(cli))
}

async fn run(cli: Cli) -> ExitCode {
    let client = match (&cli.base_url, &cli.token_file, &cli.ca_file) {
        (Some(base_url), token_file, ca_file) => {
            KubeClient::new(base_url, None, token_file.clone(), ca_file.as_deref())
        }
        _ => match KubeClient::in_cluster() {
            Some(client) => Ok(client),
            None => Err("no API server: give --base-url, or run inside a cluster".to_string()),
        },
    };
    let client = match client {
        Ok(client) => client,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    let namespace = cli
        .namespace
        .clone()
        .or_else(KubeClient::namespace_of_pod)
        .unwrap_or_else(|| "default".to_string());
    println!("watching {namespace}");

    let mut refused;
    loop {
        refused = match reconcile_all(&client, &namespace).await {
            Ok(report) => {
                for what in &report.created {
                    println!("created {what}");
                }
                for what in &report.updated {
                    println!("updated {what}");
                }
                for (name, error) in &report.failed {
                    eprintln!("error: {name}: {error}");
                }
                if report.is_quiet() {
                    println!("nothing to do");
                }
                report.failed.len()
            }
            Err(error) => {
                eprintln!("error: {error}");
                1
            }
        };
        if cli.once {
            break;
        }
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = tokio::time::sleep(Duration::from_secs(cli.interval.max(1))) => {}
        }
    }
    if refused == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
