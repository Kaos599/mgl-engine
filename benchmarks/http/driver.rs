//! Compare the two protocol drivers with the same runtime and polling schedule.
//! The baseline constructor is made public in a temporary checkout.
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<_> = std::env::args().collect();
    let dir = Path::new(&args[3]);
    let handle = tokio::runtime::Handle::current();
    let options =
        serde_json::json!({"name":"result.bin","segments":args[4].parse::<u32>().unwrap()})
            .to_string();
    macro_rules! transfer {
        ($driver:expr) => {{
            let d = $driver;
            // Both drivers write directly to a local volume, without a SAF copy.
            d.set_target_snapshot(-1, Default::default());
            let start = Instant::now();
            d.add(&args[2], &options).unwrap();
            loop {
                match d.snapshots()[0]["state"].as_str().unwrap() {
                    "finished" => break,
                    "queued" | "downloading" | "resolving" | "verifying" => {}
                    other => panic!("unexpected state {other}: {:?}", d.snapshots()),
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            d.shutdown();
            println!("{}", start.elapsed().as_nanos());
        }};
    }
    match args[1].as_str() {
        "maglev" => transfer!(maglev_core::http_dl::Downloads::build(
            handle,
            None,
            dir,
            dir,
            None,
            vec![]
        )),
        "mgl" => transfer!(mgl_http::http_dl::Downloads::new(
            handle,
            Arc::default(),
            dir,
            dir,
            None,
            vec![]
        )),
        _ => panic!("unknown driver"),
    }
}
