mod config;
mod delivery;
mod plugins;
mod runner;
mod runs;
mod server;
mod update;

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use config::{Bot, Registry, Squad};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const VERSION: &str = env!("CARGO_PKG_VERSION");
fn home() -> Result<PathBuf> {
    let path = PathBuf::from(env::var_os("HOME").context("HOME not set")?);
    Ok(path.canonicalize().unwrap_or(path))
}
fn xdg(key: &str, def: &str) -> Result<PathBuf> {
    Ok(env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(home()?.join(def))
        .join("righty"))
}
fn state() -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let path = xdg("XDG_STATE_HOME", ".local/state")?;
    for dir in ["workers", "runs"] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path.join(dir))?;
    }
    Ok(path)
}
fn data() -> Result<PathBuf> {
    xdg("XDG_DATA_HOME", ".local/share")
}
fn default_config() -> Result<PathBuf> {
    let path = home()?.join(".config/righty/bots.toml");
    Ok(path.canonicalize().unwrap_or(path))
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
fn digest(body: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(body))
}
fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    let dir = path.parent().context("invalid path")?;
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes.as_ref())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn save(path: &Path, v: &V) -> Result<()> {
    write(path, serde_json::to_vec_pretty(v)?)
}
fn read(path: &Path) -> Result<V> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn lockfile(path: &Path) -> Result<File> {
    fs::create_dir_all(path.parent().context("missing lock parent")?)?;
    Ok(File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?)
}
fn get<'a>(obj: &'a V, k: &str) -> Result<&'a str> {
    obj[k]
        .as_str()
        .with_context(|| format!("missing string: {k}"))
}
fn number(obj: &V, k: &str) -> Result<usize> {
    obj[k]
        .as_u64()
        .map(|n| n as usize)
        .with_context(|| format!("invalid {k}"))
}
fn print_json(v: &V) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}
fn uuid(id: &str) -> Result<&str> {
    ensure!(Uuid::parse_str(id)?.to_string() == id, "invalid ID");
    Ok(id)
}
fn merge(mut a: V, b: V) -> V {
    if let (Some(a), V::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b)
    }
    a
}
fn input() -> Result<V> {
    Ok(serde_json::from_reader(std::io::stdin())?)
}

#[derive(Parser)]
#[command(name = "righty", version, about = "Get the right agent for the job.")]
struct Cli {
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Install the executable, initialize configuration and sync Codex plugins
    Install,
    /// Register or refresh the local Codex marketplace
    Sync,
    /// Remove Righty plugins and the managed executable, keeping settings and history
    Uninstall,
    /// List configured bots and squads
    List,
    /// Inspect CLI availability and plugin registration
    Doctor,
    /// Show the installed version
    Version,
    /// Show worker diagnostics
    Status { id: Option<String> },
    /// Check for or install a signed release
    Update {
        #[arg(long)]
        check: bool,
    },
    /// Restore the previous executable and refresh plugins
    Rollback,
    #[command(hide = true)]
    AutoUpdate,
    /// Serve an MCP plugin over stdio
    Serve { key: String },
    #[command(hide = true)]
    RunWrite { key: String },
    #[command(hide = true)]
    RunParallel { key: String },
}

async fn signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM");
    tokio::select! {_ = term.recv()=>{},_ = tokio::signal::ctrl_c()=>{}}
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let args = Cli::parse();
    let cfg = std::path::absolute(args.config.unwrap_or(default_config()?))?;
    let cfg = cfg.canonicalize().unwrap_or(cfg);
    if matches!(
        args.command,
        Action::Serve { .. } | Action::List | Action::Status { .. } | Action::Doctor
    ) {
        update::executable()?;
        update::schedule(&cfg);
    }
    match args.command {
        Action::Version => println!("righty {VERSION}"),
        Action::Install => update::install(&cfg)?,
        Action::Sync => plugins::sync(&cfg)?,
        Action::Uninstall => update::uninstall()?,
        Action::Doctor => plugins::doctor(&cfg)?,
        Action::List => {
            let c = Registry::load(&cfg)?;
            for (id, b) in c.bots {
                println!(
                    "@{} ({id})  {}  {} {}",
                    b.name, b.provider, b.model, b.effort
                )
            }
            for (id, s) in c.squads {
                println!("@{} ({id})  {}", s.name, s.members.join(", "))
            }
        }
        Action::Update { check } => update::update(&cfg, check, false)?,
        Action::AutoUpdate => update::update(&cfg, false, true)?,
        Action::Rollback => update::rollback(&cfg)?,
        Action::Status { id } => print_json(&runner::status(id.as_deref())?)?,
        Action::Serve { key } => {
            server::serve(cfg, key).await?;
        }
        Action::RunWrite { ref key } | Action::RunParallel { ref key } => {
            let _guard = update::activity()?;
            let body = input()?;
            let reg = Registry::load(&cfg)?;
            let cwd = env::current_dir()?;
            let run = async {
                if matches!(args.command, Action::RunParallel { .. }) {
                    ensure!(get(&body, "squad")? == key, "invalid batch");
                    runs::host(&cfg, &reg, &cwd, &body, None).await
                } else {
                    let bot = reg.bot(key)?;
                    ensure!(
                        bot.sandbox.as_deref() != Some("read-only"),
                        "choose a write-capable bot"
                    );
                    if let Some(a) = body.get("assignment") {
                        runs::host(&cfg, &reg, &cwd, a, Some(key)).await
                    } else {
                        Ok(runner::run(
                            key,
                            bot,
                            &cwd,
                            get(&body, "task")?,
                            body["context"].as_str().unwrap_or(""),
                            Uuid::new_v4(),
                        )
                        .await)
                    }
                }
            };
            let result = tokio::select! {r=run=>r?,_=signal()=>json!({"status":"interrupted"})};
            print_json(&result)?;
            if !matches!(
                result["status"].as_str(),
                Some("completed" | "ready" | "revising")
            ) {
                bail!("assignment did not complete")
            }
        }
    }
    Ok(())
}
