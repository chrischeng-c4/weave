//! The cost of a compressed static file on the server, without a network and
//! without a browser. `docs/operations/static-cost.md` says how to run it.
//!
//! It uses only the public API, so one source builds before and after a change.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING};
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;

/// The user and system CPU time of this process, and the largest memory that it
/// had, in bytes.
#[cfg(unix)]
fn usage() -> (Duration, u64) {
    // SAFETY: `rusage` is plain data, and `getrusage` fills it.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut usage), 0);
        usage
    };
    let time = |time: libc::timeval| {
        Duration::from_secs(time.tv_sec as u64) + Duration::from_micros(time.tv_usec as u64)
    };
    // macOS gives bytes, the other systems give kilobytes.
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    (
        time(usage.ru_utime) + time(usage.ru_stime),
        usage.ru_maxrss as u64 * unit,
    )
}

#[cfg(not(unix))]
fn usage() -> (Duration, u64) {
    panic!("the measurement needs a Unix");
}

struct Options {
    /// The folder of a built browser package, with `<name>_bg.wasm`.
    package_dir: PathBuf,
    package: String,
    /// `wasm`, `package-js`, `surface-css`, `surface-js` or `none`.
    file: String,
    encoding: String,
    /// The requests after the first, one after the other.
    requests: u32,
    /// The requests at the same time on a new server.
    together: u32,
}

fn options() -> Option<Options> {
    let mut options = Options {
        package_dir: PathBuf::new(),
        package: "surface_showcase".to_owned(),
        file: "wasm".to_owned(),
        encoding: "br".to_owned(),
        requests: 50,
        together: 50,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("the option has a value");
        match arg.as_str() {
            "--package-dir" => options.package_dir = value().into(),
            "--package" => options.package = value(),
            "--file" => options.file = value(),
            "--encoding" => options.encoding = value(),
            "--requests" => options.requests = value().parse().expect("a number"),
            "--together" => options.together = value().parse().expect("a number"),
            // Cargo gives it to each benchmark.
            "--bench" => {}
            other => panic!("unknown option {other}"),
        }
    }
    (!options.package_dir.as_os_str().is_empty()).then_some(options)
}

/// The length of the body and the encoding of the answer.
async fn get(router: Router, path: String, encoding: String) -> (usize, String) {
    let request = Request::get(path)
        .header(ACCEPT_ENCODING, encoding)
        .body(Body::empty())
        .expect("a request");
    let response = router.oneshot(request).await.expect("an answer");
    assert!(response.status().is_success(), "{}", response.status());
    let used = response
        .headers()
        .get(CONTENT_ENCODING)
        .map_or("identity", |value| value.to_str().expect("text"))
        .to_owned();
    let body = response.into_body().collect().await.expect("a body");
    (body.to_bytes().len(), used)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or_default()
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn main() {
    let Some(options) = options() else {
        // `cargo bench` without options has nothing to serve.
        println!("static_cost: give --package-dir <folder of a built package>");
        return;
    };
    let path = match options.file.as_str() {
        "wasm" => format!("/_weave/{}_bg.wasm", options.package),
        "package-js" => format!("/_weave/{}.js", options.package),
        "surface-css" => weave_surface::css_href(""),
        "surface-js" => weave_surface::elements_js_href(""),
        other => panic!("unknown file {other}"),
    };
    let router = || {
        weave::App::new()
            .package(&options.package)
            .package_dir(&options.package_dir)
            .merge(weave_surface::assets_router())
            .into_router()
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("a runtime");
    // The first request of one server, then the requests after it.
    let server = router();
    let ask = || get(server.clone(), path.clone(), options.encoding.clone());
    let (cpu_start, _) = usage();
    let start = Instant::now();
    let (length, used) = runtime.block_on(ask());
    let first = start.elapsed();
    let (cpu_first, _) = usage();
    let times: Vec<f64> = (0..options.requests)
        .map(|_| {
            let start = Instant::now();
            runtime.block_on(ask());
            milliseconds(start.elapsed())
        })
        .collect();
    let (cpu_after, _) = usage();

    // Many first requests at the same time, on a new server.
    let fresh = router();
    let (cpu_before, _) = usage();
    let start = Instant::now();
    runtime.block_on(async {
        let asks: Vec<_> = (0..options.together)
            .map(|_| tokio::spawn(get(fresh.clone(), path.clone(), options.encoding.clone())))
            .collect();
        for ask in asks {
            ask.await.expect("a task");
        }
    });
    let together = start.elapsed();
    let (cpu_end, memory) = usage();

    println!(
        "file={} encoding={used} bytes={length} first_ms={:.2} first_cpu_ms={:.2} \
         next_ms={:.3} next_cpu_ms={:.3} together_ms={:.2} together_cpu_ms={:.2} max_rss_mb={:.1}",
        options.file,
        milliseconds(first),
        milliseconds(cpu_first - cpu_start),
        median(times),
        milliseconds(cpu_after - cpu_first) / f64::from(options.requests.max(1)),
        milliseconds(together),
        milliseconds(cpu_end - cpu_before),
        memory as f64 / 1_048_576.0,
    );
}
