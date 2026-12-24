//! The cost of a page on the server, without a network and without a browser.
//! `docs/operations/render-cost.md` says how to run it and how to read it.

#[path = "../tests/render_cost/counter.rs"]
mod counter;
#[path = "../tests/render_cost/pages.rs"]
mod pages;

use std::hint::black_box;

/// The user CPU time of this process in microseconds. The load of the machine
/// changes it much less than the time on a clock.
#[cfg(unix)]
fn user_time() -> u64 {
    // SAFETY: `rusage` is plain data, and `getrusage` fills it.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut usage), 0);
        usage
    };
    usage.ru_utime.tv_sec as u64 * 1_000_000 + usage.ru_utime.tv_usec as u64
}

#[cfg(not(unix))]
fn user_time() -> u64 {
    panic!("the time needs a Unix: give `--runs 0` for the counts only");
}

/// The user CPU time of one call of `work`, in microseconds. It repeats the
/// work until it has used enough time to measure.
fn time_of(mut work: impl FnMut()) -> f64 {
    const ENOUGH: u64 = 300_000;
    let start = user_time();
    let mut calls = 0_u32;
    loop {
        for _ in 0..8 {
            work();
        }
        calls += 8;
        let used = user_time() - start;
        if used >= ENOUGH {
            return used as f64 / f64::from(calls);
        }
    }
}

struct Options {
    /// Only this page.
    page: Option<String>,
    /// The number of runs for the time.
    runs: usize,
    /// Only do this number of requests, for a profiler.
    requests: Option<u32>,
}

fn options() -> Options {
    let mut options = Options {
        page: None,
        runs: 5,
        requests: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("the option has a value");
        match arg.as_str() {
            "--page" => options.page = Some(value()),
            "--runs" => options.runs = value().parse().expect("a number"),
            "--requests" => options.requests = Some(value().parse().expect("a number")),
            // Cargo gives it to each benchmark.
            "--bench" => {}
            other => panic!("unknown option {other}"),
        }
    }
    options
}

fn main() {
    let options = options();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let router = pages::router();
    let request = |path: &str| runtime.block_on(pages::get(router.clone(), path));
    let wanted = pages::PAGES
        .iter()
        .filter(|(name, _, _)| options.page.as_deref().is_none_or(|page| page == *name));
    if let Some(requests) = options.requests {
        for (_, path, _) in wanted {
            for _ in 0..requests {
                black_box(request(path));
            }
        }
        return;
    }
    println!(
        "page      part      allocations        bytes   user µs: median (min, max) of {} runs",
        options.runs
    );
    for (name, path, build) in wanted {
        // The first request makes what the process keeps.
        let length = request(path).len();
        let (built, view) = counter::count(build);
        let (rendered, html) = counter::count(|| weave_view::render(pages::layout(view)));
        black_box(html.html);
        let (whole, body) = counter::count(|| request(path));
        black_box(body);
        let mut times: Vec<f64> = (0..options.runs)
            .map(|_| {
                time_of(|| {
                    black_box(request(path));
                })
            })
            .collect();
        times.sort_by(f64::total_cmp);
        for (part, cost) in [("build", built), ("render", rendered), ("request", whole)] {
            print!(
                "{name:<9} {part:<9} {:>11} {:>12}",
                cost.allocations, cost.bytes
            );
            if part == "request" && !times.is_empty() {
                let (low, high) = (times[0], times[times.len() - 1]);
                let median = times[times.len() / 2];
                print!("   {median:.1} ({low:.1}, {high:.1}), {length} bytes of body");
            }
            println!();
        }
    }
}
