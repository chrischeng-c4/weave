//! What one change costs in a desktop app: the allocations stay below a
//! limit, and an app at rest is not woken. No test here depends on a time.
//! See `docs/operations/desktop-cost.md`.

mod app;
#[path = "../../../weave/tests/render_cost/counter.rs"]
mod counter;
mod idle;

use std::rc::Rc;

use app::{Change, Placement, Probe, draw, open};

/// The allocations of one `Runtime::wake` that changes nothing, which builds
/// the view, and of the `Application::wake` in it, with 100 tabs.
fn costs(placement: Placement) -> (u64, u64) {
    let probe = Rc::new(Probe::default());
    let (mut runtime, sender) = open(100, placement, &probe);
    // The first change makes what the app keeps.
    assert!(sender.send((Change::Nothing, 0)));
    runtime.wake().expect("a view");
    draw(&mut runtime);
    assert!(sender.send((Change::Nothing, 1)));
    let (whole, _) = counter::count(|| runtime.wake().expect("a view"));
    draw(&mut runtime);

    let (mut alone, sender) = app::app(100, placement, &probe);
    assert!(sender.send((Change::Nothing, 0)));
    surface_app::Application::wake(&mut alone);
    assert!(sender.send((Change::Nothing, 1)));
    let (wake, ()) = counter::count(|| surface_app::Application::wake(&mut alone));
    println!(
        "{placement:?}: {} allocations ({} bytes) in a wake that changes nothing, \
         {} ({} bytes) of them before the build",
        whole.allocations, whole.bytes, wake.allocations, wake.bytes
    );
    (whole.allocations, wake.allocations)
}

/// The most allocations of each, with room. The numbers of today are in
/// `docs/operations/desktop-cost.md`.
const LIMITS: [(Placement, u64, u64); 2] =
    [(Placement::Spread, 1_100, 3), (Placement::One, 3_100, 3)];

#[test]
fn a_wake_and_a_build_with_100_tabs_stay_below_the_limits() {
    let mut over = Vec::new();
    for (placement, whole_limit, wake_limit) in LIMITS {
        let (whole, wake) = costs(placement);
        if whole > whole_limit {
            over.push((placement, "the whole wake", whole, whole_limit));
        }
        if wake > wake_limit {
            over.push((placement, "Application::wake", wake, wake_limit));
        }
    }
    assert_eq!(over, [], "(tabs, part, allocations, limit)");
}

#[test]
fn a_count_of_allocations_is_the_same_each_time() {
    assert_eq!(costs(Placement::Spread), costs(Placement::Spread));
}

/// The benchmark names each change. This checks that it does what it says.
#[test]
fn each_change_changes_what_it_says() {
    for placement in [Placement::Spread, Placement::One] {
        let probe = Rc::new(Probe::default());
        let (mut runtime, sender) = open(27, placement, &probe);
        let mut after = |change| {
            assert!(sender.send((change, 1)));
            runtime.wake().expect("a view");
            draw(&mut runtime);
            seen(&runtime)
        };
        let start = after(Change::Nothing);
        let hidden = after(Change::HiddenTitle);
        let shown = after(Change::ShownTitle);
        let grid = after(Change::Grid);

        // In `One`, the hidden tab is in the row, and the row cuts it off.
        assert_eq!(
            hidden.titles == start.titles,
            placement == Placement::Spread
        );
        assert!(shown.titles.contains("claude · step 1"));
        assert_eq!(hidden.grid, start.grid);
        assert_ne!(grid.grid, shown.grid);
    }
}

#[derive(PartialEq)]
struct Seen {
    /// The names of all elements.
    titles: String,
    grid: String,
}

fn seen(runtime: &surface_app::Runtime<weave_desktop::WeaveApp>) -> Seen {
    let nodes = runtime.snapshot().dom.nodes;
    let titles = nodes
        .iter()
        .map(|node| node.name())
        .collect::<Vec<_>>()
        .join("\n");
    let dom = runtime.dom();
    let id = dom.by_id("terminal-grid-0").expect("the grid");
    let grid = dom.get(id).expect("it is in the DOM");
    let grid = grid.cell_grid_value().expect("a grid").text();
    Seen { titles, grid }
}
