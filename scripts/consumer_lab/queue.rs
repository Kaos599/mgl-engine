use mgl_engine::{CancellationToken, Engine, Request, Schedule, State, http};
use std::path::PathBuf;

#[tokio::main(worker_threads = 2)]
async fn main() -> mgl_engine::Result<()> {
    let mut args = std::env::args().skip(1);
    let url = args.next().expect("URL");
    let output = PathBuf::from(args.next().expect("output path"));
    let state = output.parent().unwrap().join("state");
    let queue = Engine::open(&state)?;
    let request = Request::Http(http::Request {
        url,
        output,
        sha256: args.next(),
        segments: 4,
        ..Default::default()
    });
    let id = queue.enqueue(request, Schedule::default())?;
    assert_eq!(queue.status(id)?.state, State::Queued);
    drop(queue);
    let queue = Engine::open(&state)?;
    queue.run(CancellationToken::new(), false).await?;
    drop(queue);
    let queue = Engine::open(&state)?;
    let job = queue.status(id)?;
    assert_eq!(job.state, State::Complete);
    assert!(!job.active);
    queue.verify(id).await?;
    println!("Queue persisted the job, recovered it, completed and verified it after reopening");
    Ok(())
}
