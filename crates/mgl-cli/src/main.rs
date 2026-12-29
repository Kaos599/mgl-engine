mod search;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod tui;
use clap::{Args, CommandFactory, Parser, Subcommand};
use mgl_engine::{
    CancellationToken, Engine, Error, Id, Request, Result, Schedule, State, http, torrent,
};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    name = "maglev",
    version,
    about = "Maglev • HTTP and BitTorrent downloads, indexer search and media detection."
)]
struct Cli {
    /// Private local queue directory. Use the same directory for every client.
    #[arg(long, env = "MGL_STATE_DIR", default_value = ".mgl", global = true)]
    state_dir: PathBuf,
    /// Write a single machine-readable JSON result.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Args)]
struct Common {
    /// Commit to the queue without starting a worker.
    #[arg(long)]
    enqueue: bool,
    #[arg(long, default_value_t = 0)]
    priority: i32,
    /// Earliest start time in Unix seconds.
    #[arg(long, default_value_t = 0)]
    not_before: u64,
    /// Per-transfer bytes per second. Zero means unlimited.
    #[arg(long, default_value_t = 0)]
    limit: u32,
}
#[derive(Subcommand)]
enum Command {
    /// Open the Maglev terminal finder and download manager.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[command(visible_alias = "ui")]
    Tui(tui::Options),
    /// Print the machine-readable CLI contract, parameters, and exit codes.
    Describe,
    /// Inspect or change persisted terminal defaults. CLI search uses its own explicit options.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    Preferences(tui::Changes),
    /// Classify a media URL and optional Content-Type locally without a network request.
    Sniff {
        url: String,
        #[arg(long)]
        mime: Option<String>,
    },
    /// List built-in indexers, supported categories and default settings.
    Indexers {
        /// Include adult-only providers in the list.
        #[arg(long)]
        adult: bool,
    },
    /// Search configured indexes. Use --select TOKEN to download a match.
    Search(Box<search::Args>),
    /// Download an HTTP(S) URL to a new file.
    Download {
        url: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long,default_value_t=4,value_parser=clap::value_parser!(u32).range(1..=32))]
        segments: u32,
        #[arg(long)]
        sha256: Option<String>,
        #[arg(short = 'H', long)]
        header: Vec<String>,
        #[arg(long)]
        proxy: Option<String>,
        #[command(flatten)]
        common: Common,
    },
    /// Add a .torrent file or magnet to its own destination directory.
    Add {
        source: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, value_delimiter = ',')]
        files: Option<Vec<usize>>,
        #[arg(long, value_delimiter = ',')]
        first: Vec<usize>,
        #[arg(long)]
        sequential: bool,
        /// Upload after completion until cancelled or a seed limit is met.
        #[arg(long)]
        seed: bool,
        /// Stop at this uploaded-to-verified ratio for the current run. Zero means unlimited.
        #[arg(long, requires = "seed", default_value_t = 0.0)]
        seed_ratio_limit: f64,
        /// Stop after this many active seeding minutes in the current run. Zero means unlimited.
        #[arg(long, requires = "seed", default_value_t = 0)]
        seed_time_limit_mins: u32,
        #[arg(long)]
        private: bool,
        #[arg(long)]
        no_dht: bool,
        /// Disable tracker announcements for this transfer.
        #[arg(long)]
        no_trackers: bool,
        /// Do not use HTTP web seeds for pieces.
        #[arg(long)]
        no_web_seeds: bool,
        /// Initial peer socket address. Repeat for additional peers.
        #[arg(long, conflicts_with = "private")]
        peer: Vec<std::net::SocketAddr>,
        /// Address and port for incoming peer connections.
        #[arg(long)]
        listen: Option<std::net::SocketAddr>,
        #[arg(long)]
        upload_limit: Option<u32>,
        #[command(flatten)]
        common: Common,
    },
    /// Recover interrupted work and drain ready jobs.
    Run {
        #[arg(long)]
        watch: bool,
    },
    #[command(visible_alias = "transfers")]
    /// List transfers with stable job IDs and current state.
    List,
    /// Read a job snapshot, including progress and worker activity.
    Status { id: Id },
    /// Request a resumable stop.
    Pause { id: Id },
    /// Resume a job and drain the queue unless --enqueue is set.
    Resume {
        id: Id,
        #[arg(long)]
        enqueue: bool,
    },
    /// Cancel a transfer permanently.
    Cancel { id: Id },
    /// Forget a stopped job without deleting published files.
    Remove { id: Id },
    /// Verify a completed job after stopping the worker.
    Verify { id: Id },
    /// Summarize queue activity and totals.
    Stats,
    #[command(visible_alias = "settings")]
    /// Read or patch the shared queue configuration.
    Config {
        #[arg(long)]
        parallelism: Option<u16>,
        #[arg(long)]
        download_bps: Option<u32>,
        #[arg(long)]
        upload_bps: Option<u32>,
        #[arg(long)]
        offline: Option<bool>,
    },
}
async fn drive(e: &Engine, watch: bool) -> Result<bool> {
    let stop = CancellationToken::new();
    let token = stop.clone();
    let handler = tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            if let Ok(mut term) = signal(SignalKind::terminate()) {
                tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{}}
                token.cancel();
                return;
            }
        }
        if tokio::signal::ctrl_c().await.is_ok() {
            token.cancel();
        }
    });
    let result = e.run(stop.clone(), watch).await;
    handler.abort();
    result?;
    Ok(stop.is_cancelled())
}
fn default_file(url: &url::Url) -> PathBuf {
    let name = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("");
    if name.is_empty()
        || name.starts_with('.')
        || name.contains([':', '/', '\\'])
        || name.len() > 200
    {
        "download.bin".into()
    } else {
        name.into()
    }
}
fn sniff(url: &str, mime: Option<&str>) -> Result<Value> {
    use mgl_engine::sniffer::{by_mime, page, whole};
    let parsed = url::Url::parse(url).map_err(|_| Error::InvalidInput)?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return Err(Error::InvalidInput);
    }
    let mime = mime
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let item = by_mime(url, &mime)
        .or_else(|| page(url, None))
        .or_else(|| whole(url, &mime));
    Ok(match item {
        Some(v) => json!({"kind": format!("{:?}", v.kind), "extension":v.extension,
            "stream":v.stream.map(|s| format!("{s:?}").to_ascii_uppercase()), "installer":v.installer}),
        None => json!({"kind":"Unknown", "extension":null, "stream":null,"installer":false}),
    })
}

async fn execute(cli: Cli) -> Result<(Value, u8)> {
    if matches!(cli.command, Command::Describe) {
        let mut app = Cli::command();
        app.build();
        let commands: Vec<_> = app.get_subcommands()
            .filter(|c| c.get_name() != "help")
            .map(|command| {
                let arguments: Vec<_> = command.get_arguments()
                    .filter(|arg| arg.get_id() != "help")
                    .map(|arg| json!({
                        "name": arg.get_id().as_str(),
                        "flag": arg.get_long().map(|s| format!("--{s}")),
                        "short": arg.get_short().map(|s| format!("-{s}")),
                        "position": arg.get_index(),
                        "repeatable": matches!(arg.get_action(), clap::ArgAction::Append),
                        "defaults": arg.get_default_values().iter().filter_map(|v| v.to_str()).collect::<Vec<_>>(),
                        "choices": arg.get_possible_values().iter().map(|v| v.get_name()).collect::<Vec<_>>(),
                        "required": arg.is_required_set(),
                        "value": arg.get_action().takes_values(),
                        "description": arg.get_help().map(ToString::to_string)
                    })).collect();
                json!({
                    "name": command.get_name(),
                    "aliases": command.get_visible_aliases().collect::<Vec<_>>(),
                    "arguments": arguments,
                    "interactive": command.get_name() == "tui",
                    "description": command.get_about().map(ToString::to_string)
                })
            }).collect();
        let contract = json!({
            "schema": 1, "name": "maglev", "version": env!("CARGO_PKG_VERSION"),
            "commands": commands,
            "exit_codes": {
                "0": "success", "1": "failed", "2": "invalid input", "3": "missing",
                "4": "busy, conflict or invalid state", "130": "interrupted"
            },
            "workflow": ["search","search --select TOKEN --enqueue","run","list","verify ID"]
        });
        return Ok((contract, 0));
    }
    if let Command::Sniff { ref url, ref mime } = cli.command {
        return Ok((sniff(url, mime.as_deref())?, 0));
    }
    if let Command::Indexers { adult } = cli.command {
        return Ok((
            json!(
                mgl_engine::search::PROVIDERS
                    .iter()
                    .filter(|p| adult || !p.adult)
                    .collect::<Vec<_>>()
            ),
            0,
        ));
    }
    let e = Engine::open(&cli.state_dir)?;
    let mut code = 0;
    let (id, enqueue) = match cli.command {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        Command::Preferences(args) => {
            return tui::preferences(&cli.state_dir, args).map(|v| (v, 0));
        }
        Command::Describe | Command::Indexers { .. } | Command::Sniff { .. } => unreachable!(),
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        Command::Tui(_) => unreachable!(),
        Command::Search(args) => match search::execute(*args, &e).await? {
            search::Outcome::Report(value, code) => return Ok((value, code)),
            search::Outcome::Job(id, enqueue) => (id, enqueue),
        },
        Command::Download {
            url,
            output,
            sha256,
            segments,
            header,
            proxy,
            common,
        } => {
            let parsed = url::Url::parse(&url).map_err(|_| Error::InvalidInput)?;
            if !matches!(parsed.scheme(), "http" | "https")
                || sha256
                    .as_ref()
                    .is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err(Error::InvalidInput);
            }
            let mut headers = std::collections::BTreeMap::new();
            for line in header {
                let (k, v) = line.split_once(':').ok_or(Error::InvalidInput)?;
                headers.insert(k.trim().to_owned(), v.trim().to_owned());
            }
            let req = http::Request {
                url,
                output: output.unwrap_or_else(|| default_file(&parsed)),
                segments,
                sha256,
                headers,
                proxy,
                limit_bps: common.limit.into(),
                ..Default::default()
            };
            let id = e.enqueue(
                Request::Http(req),
                Schedule {
                    priority: common.priority,
                    not_before: common.not_before,
                },
            )?;
            (id, common.enqueue)
        }
        Command::Add {
            source,
            output,
            files,
            first,
            sequential,
            seed,
            seed_ratio_limit,
            seed_time_limit_mins,
            private,
            no_dht,
            no_trackers,
            no_web_seeds,
            peer,
            listen,
            upload_limit,
            common,
        } => {
            let options = torrent::Options {
                only_files: files,
                priority: first,
                sequential,
                seed,
                seed_ratio_limit,
                seed_time_limit_mins,
                private,
                disable_dht: no_dht,
                disable_trackers: no_trackers,
                disable_web_seeds: no_web_seeds,
                initial_peers: peer,
                listen,
                download_bps: common.limit,
                upload_bps: upload_limit.unwrap_or_default(),
                ..Default::default()
            };
            let output = output.unwrap_or_else(|| {
                if source.to_ascii_lowercase().starts_with("magnet:")
                    || source.contains("://")
                    || source.len() == 40
                {
                    "torrent-download".into()
                } else {
                    PathBuf::from(&source).with_extension("download")
                }
            });
            let id = e.enqueue(
                Request::Torrent {
                    source,
                    output,
                    options,
                },
                Schedule {
                    priority: common.priority,
                    not_before: common.not_before,
                },
            )?;
            (id, common.enqueue)
        }
        Command::Run { watch } => {
            let interrupted = drive(&e, watch).await?;
            let stats = e.stats()?;
            return Ok((
                json!(stats),
                if interrupted {
                    130
                } else if stats.failed > 0 {
                    1
                } else {
                    0
                },
            ));
        }
        Command::List => return Ok((json!(e.list()?), 0)),
        Command::Status { id } => return Ok((json!(e.status(id)?), 0)),
        Command::Stats => return Ok((json!(e.stats()?), 0)),
        Command::Config {
            parallelism,
            download_bps,
            upload_bps,
            offline,
        } => {
            let c = if parallelism.is_none()
                && download_bps.is_none()
                && upload_bps.is_none()
                && offline.is_none()
            {
                e.config()?
            } else {
                e.update_config(mgl_engine::ConfigPatch {
                    parallelism,
                    download_bps,
                    upload_bps,
                    offline,
                })?
            };
            return Ok((json!(c), 0));
        }
        Command::Pause { id } => {
            e.pause(id)?;
            (id, true)
        }
        Command::Resume { id, enqueue } => {
            e.resume(id)?;
            (id, enqueue)
        }
        Command::Cancel { id } => {
            e.cancel(id)?;
            (id, true)
        }
        Command::Remove { id } => {
            e.remove(id)?;
            return Ok((json!({"removed":id}), 0));
        }
        Command::Verify { id } => {
            e.verify(id).await?;
            return Ok((json!({"verified":id}), 0));
        }
    };
    if !enqueue {
        if !cli.json {
            let _ = writeln!(io::stderr(), "Job {id} queued");
        }
        match drive(&e, false).await {
            Ok(true) => code = 130,
            Ok(false) | Err(Error::Busy) => {}
            Err(e) => return Err(e),
        }
    }
    let job = e.status(id)?;
    if job.state == State::Failed {
        code = 1
    }
    Ok((json!(job), code))
}

#[tokio::main(worker_threads = 4)]
async fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().collect();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if args.len() == 1
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stdout())
    {
        args.push("tui".into());
    }
    let cli = match Cli::try_parse_from(&args) {
        Ok(c) => c,
        Err(e)
            if e.use_stderr()
                && args
                    .iter()
                    .take_while(|s| *s != "--")
                    .any(|s| s == "--json") =>
        {
            return usage_error("Check arguments with maglev describe.");
        }
        Err(e) => e.exit(),
    };
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Command::Tui(options) = &cli.command {
        return tui::run(&cli, options).await.unwrap_or_else(|error| {
            let _ = writeln!(io::stderr(), "Maglev terminal error: {error}");
            ExitCode::FAILURE
        });
    }
    let compact = cli.json;
    let (value, code) = match execute(cli).await {
        Ok(result) => result,
        Err(e) => {
            let code = match e {
                Error::Missing => 3,
                Error::Busy | Error::Conflict | Error::InvalidState => 4,
                Error::InvalidInput => 2,
                _ => 1,
            };
            (json!({"error":e.code(),"message":e.to_string()}), code)
        }
    };
    emit(&value, code, compact)
}

fn usage_error(message: &str) -> ExitCode {
    emit(&json!({"error":"invalid_input","message":message}), 2, true)
}

// A pipeline may close its reader before the final record. Preserve an
// existing error code and never turn a failed write into a Rust panic.
fn emit(value: &Value, code: u8, compact: bool) -> ExitCode {
    let written = if compact {
        writeln!(io::stdout().lock(), "{value}")
    } else if code == 0 {
        writeln!(io::stdout().lock(), "{value:#}")
    } else {
        writeln!(io::stderr().lock(), "{value:#}")
    };
    if written.is_err() && code == 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::from(code)
    }
}
