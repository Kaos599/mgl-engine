use mgl_http::{Request, download};
use tokio_util::sync::CancellationToken;

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<(), mgl_http::Error> {
    let mut args = std::env::args().skip(1);
    let request = Request {
        url: args.next().expect("URL"),
        output: args.next().expect("output path").into(),
        sha256: args.next(),
        segments: 4,
        ..Default::default()
    };
    download(request, CancellationToken::new(), |_| {}).await
}
