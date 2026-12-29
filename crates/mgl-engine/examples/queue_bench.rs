//! Measure synchronous durable writes, event fanout and reads on the chosen filesystem.
//! Run with cargo run -p mgl-engine --release --example queue_bench -- 1000
use mgl_engine::*;
use std::time::Instant;

fn main() -> Result<()> {
    let count: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1000".into())
        .parse()
        .map_err(|_| Error::InvalidInput)?;
    let root = tempfile::tempdir()?;
    let dir = root.path().join("queue");
    let engine = Engine::open(&dir)?;
    let start = Instant::now();
    for n in 0..count {
        let request = Request::Http(http::Request {
            url: "https://example.invalid/scheduled".into(),
            output: root.path().join(n.to_string()),
            ..Default::default()
        });
        engine.enqueue(
            request,
            Schedule {
                priority: (n % 5) as i32,
                not_before: 4_000_000_000,
            },
        )?;
    }
    let write = start.elapsed();
    let read = Instant::now();
    let rows = engine.list()?;
    let list = read.elapsed();
    assert_eq!(rows.len(), count);
    let mut samples = Vec::new();
    for notify in [false, true, true, false] {
        let mut events = notify.then(|| engine.subscribe());
        let before = Instant::now();
        for row in &rows {
            engine.pause(row.id)?;
            if let Some(ref mut e) = events {
                assert!(
                    matches!(e.try_recv(),Ok(Event::Changed(j)) if j.id==row.id && j.state==State::Paused)
                );
            }
        }
        samples
            .push(serde_json::json!({"subscribed":notify,"pause_us":before.elapsed().as_micros()}));
    }
    drop(engine);
    let open = Instant::now();
    let engine = Engine::open(&dir)?;
    assert_eq!(engine.stats()?.jobs, count);
    println!(
        "{}",
        serde_json::json!({"count":count,"enqueue_us":write.as_micros(),"list_us":list.as_micros(),"open_and_stats_us":open.elapsed().as_micros(),"events":samples})
    );
    Ok(())
}
