//! What one change costs in a desktop app with many tabs, with no window.
//! `docs/operations/desktop-cost.md` says how to run it and how to read it.

#[path = "../tests/desktop_cost/app.rs"]
mod app;
#[path = "../../weave/tests/render_cost/counter.rs"]
mod counter;

use std::hint::black_box;
use std::rc::Rc;
use std::time::{Duration, Instant};

use app::{Change, Placement, Probe, draw, open, row_of_tabs};
use surface_app::{Application, Runtime};
use weave_desktop::{Sender, WeaveApp};

const TOTALS: [usize; 2] = [27, 100];
const PLACEMENTS: [Placement; 2] = [Placement::Spread, Placement::One];
const CHANGES: [Change; 4] = [
    Change::Nothing,
    Change::HiddenTitle,
    Change::ShownTitle,
    Change::Grid,
];
/// The turns that the cases take, and the samples of a case in each.
const ROUNDS: usize = 5;
const SAMPLES: usize = 200;
const WARM_UP: usize = 20;

/// The times of one case, one for each sample.
#[derive(Default)]
struct Times {
    wake: Vec<Duration>,
    view_function: Vec<Duration>,
    /// `Application::view` without the view function, of the same call.
    own: Vec<Duration>,
    flush: Vec<Duration>,
    whole: Vec<Duration>,
    layout: Vec<Duration>,
}

struct Case {
    total: usize,
    placement: Placement,
    change: Change,
    probe: Rc<Probe>,
    /// For the parts that a runtime does not give alone.
    alone: WeaveApp,
    alone_sender: Sender<(Change, u32)>,
    runtime: Runtime<WeaveApp>,
    sender: Sender<(Change, u32)>,
    serial: u32,
    times: Times,
}

impl Case {
    fn new(total: usize, placement: Placement, change: Change) -> Self {
        let probe = Rc::new(Probe::default());
        let (alone, alone_sender) = app::app(total, placement, &probe);
        let (runtime, sender) = open(total, placement, &probe);
        Self {
            total,
            placement,
            change,
            probe,
            alone,
            alone_sender,
            runtime,
            sender,
            serial: 0,
            times: Times::default(),
        }
    }

    fn send(&mut self, alone: bool) {
        self.serial += 1;
        let sender = if alone {
            &self.alone_sender
        } else {
            &self.sender
        };
        assert!(sender.send((self.change, self.serial)));
    }

    fn sample(&mut self, keep: bool) {
        self.send(true);
        let (wake, ()) = time(|| Application::wake(&mut self.alone));
        let (view, built) = time(|| self.alone.view());
        drop(black_box(built));
        // The view function also reads the clock twice.
        let own = view.saturating_sub(self.probe.time.get());

        self.send(false);
        let (whole, result) = time(|| self.runtime.wake());
        result.expect("a view");
        let (layout, ()) = time(|| draw(&mut self.runtime));
        let (flush, result) = time(|| self.runtime.flush());
        result.expect("a view");
        let view_function = self.probe.time.get();
        draw(&mut self.runtime);

        if keep {
            let times = &mut self.times;
            times.wake.push(wake);
            times.own.push(own);
            times.whole.push(whole);
            times.layout.push(layout);
            times.view_function.push(view_function);
            times.flush.push(flush);
        }
    }
}

fn time<T>(work: impl FnOnce() -> T) -> (Duration, T) {
    let start = Instant::now();
    let result = black_box(work());
    (start.elapsed(), result)
}

/// The median of what the two clock reads of `time` cost.
fn clock_cost() -> Duration {
    let mut times: Vec<Duration> = (0..10_000).map(|_| time(|| ()).0).collect();
    at(&mut times, 0.5)
}

fn at(times: &mut [Duration], part: f64) -> Duration {
    times.sort_unstable();
    times[((times.len() - 1) as f64 * part).round() as usize]
}

/// The median and the 99th percentile in microseconds, with the clock taken off.
fn pair(times: &mut [Duration], clock: Duration) -> String {
    let us = |time: Duration| time.saturating_sub(clock).as_secs_f64() * 1e6;
    format!("{:>7.1} {:>7.1}", us(at(times, 0.5)), us(at(times, 0.99)))
}

fn name(case: &Case) -> String {
    format!(
        "{:>4} {:<7} {:<12}",
        case.total,
        format!("{:?}", case.placement).to_lowercase(),
        format!("{:?}", case.change)
    )
}

fn times(cases: &mut [Case]) {
    let clock = clock_cost();
    println!(
        "\nTime in µs, median and 99th percentile of {} samples. The two clock reads cost \
         {} ns, taken off.",
        ROUNDS * SAMPLES,
        clock.as_nanos()
    );
    println!(
        "tabs placed  change      {:>15} {:>15} {:>15} {:>15} {:>15} {:>15}",
        "wake", "view function", "weave-desktop", "elements", "Runtime::wake", "layout"
    );
    for case in cases {
        let times = &mut case.times;
        let desktop = at(&mut times.own.clone(), 0.5);
        let mut elements: Vec<Duration> = times
            .flush
            .iter()
            .zip(&times.view_function)
            // The view function also reads the clock twice.
            .map(|(flush, function)| flush.saturating_sub(*function + desktop + clock))
            .collect();
        let columns = [
            pair(&mut times.wake, clock),
            pair(&mut times.view_function, clock),
            pair(&mut times.own, clock),
            pair(&mut elements, clock),
            pair(&mut times.whole, clock),
            pair(&mut times.layout, clock),
        ];
        println!("{} {}", name(case), columns.join(" "));
    }
}

/// The allocations and bytes of each part of one change.
fn allocations(case: &mut Case) -> [counter::Cost; 5] {
    case.send(true);
    let (wake, ()) = counter::count(|| Application::wake(&mut case.alone));
    case.probe.counting.set(true);
    let (view, built) = counter::count(|| case.alone.view());
    drop(built);
    let function = case.probe.cost.take().expect("the view function ran");
    case.send(false);
    let (whole, result) = counter::count(|| case.runtime.wake());
    result.expect("a view");
    case.probe.counting.set(false);
    let (layout, ()) = counter::count(|| draw(&mut case.runtime));
    // `view` has the function and what `weave-desktop` adds to it.
    [wake, function, view, whole, layout]
}

fn counts(cases: &mut [Case]) {
    println!("\nAllocations (and KiB that they ask for) in a release build, of one change");
    println!(
        "tabs placed  change      {:>13} {:>16} {:>16} {:>16} {:>16} {:>16}",
        "wake", "view function", "weave-desktop", "elements", "Runtime::wake", "layout"
    );
    for case in cases {
        let [wake, function, view, whole, layout] = allocations(case);
        let again = allocations(case);
        assert_eq!(
            again.map(|cost| cost.allocations),
            [wake, function, view, whole, layout].map(|cost| cost.allocations),
            "the numbers are the same at each run"
        );
        let of = |count: u64, bytes: u64| format!("{count:>6} ({:>7.1})", bytes as f64 / 1024.);
        println!(
            "{} {} {} {} {} {} {}",
            name(case),
            of(wake.allocations, wake.bytes),
            of(function.allocations, function.bytes),
            of(
                view.allocations - function.allocations,
                view.bytes - function.bytes
            ),
            of(
                whole.allocations - view.allocations - wake.allocations,
                whole.bytes - view.bytes - wake.bytes
            ),
            of(whole.allocations, whole.bytes),
            of(layout.allocations, layout.bytes),
        );
    }
}

/// The elements of the tree, and those that a change did not touch.
fn elements(cases: &mut [Case]) {
    println!("\nElements and their names, IDs and texts: made again, and of them the same");
    println!("tabs placed  change          elements  same   strings  same");
    for case in cases {
        let before = tree(&case.runtime);
        case.send(false);
        case.runtime.wake().expect("a view");
        draw(&mut case.runtime);
        let after = tree(&case.runtime);
        assert_eq!(before.len(), after.len(), "no element comes or goes");
        let same = before.iter().zip(&after).filter(|(a, b)| a == b).count();
        let strings: usize = after.iter().map(|node| node.len()).sum();
        let same_strings: usize = before
            .iter()
            .zip(&after)
            .map(|(a, b)| a.iter().filter(|text| b.contains(text)).count())
            .sum();
        println!(
            "{} {:>8} {same:>5} {strings:>9} {same_strings:>5}",
            name(case),
            after.len(),
        );
    }
}

/// The name, ID and text of each element, and for the grid its letters.
fn tree(runtime: &Runtime<WeaveApp>) -> Vec<Vec<String>> {
    let nodes = runtime.snapshot().dom.nodes;
    nodes
        .iter()
        .map(|node| {
            let grid = node.cell_grid_value().map(|grid| grid.text());
            [
                Some(node.name()),
                node.stable_id(),
                node.text_value(),
                grid.as_deref(),
            ]
            .into_iter()
            .flatten()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect()
        })
        .collect()
}

fn main() {
    let mut cases = Vec::new();
    for total in TOTALS {
        for placement in PLACEMENTS {
            for change in CHANGES {
                cases.push(Case::new(total, placement, change));
            }
        }
    }
    for _ in 0..ROUNDS {
        for case in &mut cases {
            for n in 0..WARM_UP + SAMPLES {
                case.sample(n >= WARM_UP);
            }
        }
    }
    println!(
        "`View<Action>` is {} bytes, `surface::Node` is {}, a cell of the grid {}.",
        size_of::<surface_app::View<weave_desktop::Action>>(),
        size_of::<surface::Node>(),
        size_of::<surface::Cell>(),
    );
    times(&mut cases);
    counts(&mut cases);
    elements(&mut cases);
    println!("\nThe row of tabs: how many it has, and how many it does not cut off");
    for case in cases.iter().filter(|case| case.change == Change::Nothing) {
        let (tabs, fit) = row_of_tabs(&case.runtime);
        println!("{} {tabs:>4} {fit:>4}", name(case));
    }
}
