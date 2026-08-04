use anyhow::Context;
use carry_daemon::{DaemonState, index, ipc, store::Store};
use clap::{Parser, Subcommand};
use directories::BaseDirs;
use std::{path::PathBuf, sync::Arc};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "carryd", version, about = "Persistent Carry session daemon")]
struct Args {
    #[arg(long)]
    data_dir: Option<PathBuf>,
    #[arg(long)]
    socket: Option<PathBuf>,
    #[arg(long, default_value = "~/work")]
    work_root: String,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print discovered repositories as JSON without modifying the database.
    Discover,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "carry=info".into()))
        .compact()
        .init();

    let args = Args::parse();
    let base_dirs = BaseDirs::new().context("unable to locate application support directory")?;
    let data_dir = args
        .data_dir
        .unwrap_or_else(|| base_dirs.data_dir().join("Carry"));
    std::fs::create_dir_all(&data_dir)?;

    let work_root = expand_tilde(&args.work_root);
    if matches!(args.command, Some(Command::Discover)) {
        let discovered = index::discover_work_units(&work_root)?;
        println!("{}", serde_json::to_string_pretty(&discovered)?);
        return Ok(());
    }

    let store = Store::open(data_dir.join("carry.sqlite3"))?;
    let needs_initial_index = store.load_work_units()?.is_empty();

    let state = Arc::new(DaemonState::new(store, data_dir.join("journals"))?);
    state.restore_after_login().await?;
    if needs_initial_index {
        let indexing_state = state.clone();
        tokio::spawn(async move {
            match tokio::task::spawn_blocking(move || index::discover_work_units(&work_root)).await
            {
                Ok(Ok(discovered)) => indexing_state.merge_work_units(discovered),
                Ok(Err(error)) => tracing::warn!(%error, "initial work-unit index failed"),
                Err(error) => tracing::warn!(%error, "initial work-unit index task failed"),
            }
        });
    }
    let socket_path = args.socket.unwrap_or_else(|| data_dir.join("carryd.sock"));
    ipc::serve(state, &socket_path).await
}

fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(path)
}
