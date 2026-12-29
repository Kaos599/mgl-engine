//! Run in a fresh working directory with one HTTP(S) URL or torrent source.
use mgl_engine::{CancellationToken, Engine, Request, Schedule, State, http, torrent};
use std::{error::Error, path::PathBuf};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let source = std::env::args()
        .nth(1)
        .ok_or("supply a URL, .torrent path or magnet")?;
    let engine = Engine::open(".client-state")?;
    let request = if source.starts_with("magnet:") || source.ends_with(".torrent") {
        Request::Torrent {
            source,
            output: PathBuf::from("payload"),
            options: torrent::Options::default(),
        }
    } else {
        Request::Http(http::Request {
            url: source,
            output: "payload.bin".into(),
            segments: 4,
            ..Default::default()
        })
    };
    let id = engine.enqueue(request, Schedule::default())?;
    engine.run(CancellationToken::new(), false).await?;
    let job = engine.status(id)?;
    if job.state != State::Complete {
        return Err(format!("Job {id} stopped at {:?} ({:?})", job.state, job.error).into());
    }
    engine.verify(id).await?;
    println!(
        "Verified {} bytes in {}",
        job.downloaded,
        job.output.display()
    );
    Ok(())
}
