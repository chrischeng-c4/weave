//! A server has no host: nothing runs and nothing is kept.

use std::cell::Cell;
use std::future::Ready;
use std::rc::Rc;

use weave_async::testing::{TestClock, kept};
use weave_async::{debounce, interval, load, timeout, write, write_each};
use weave_view::{View, island, render};

use crate::secs;

fn page((): ()) -> View {
    let notice = timeout(secs(0), |_| panic!("no timer on the server"));
    notice.pause();
    notice.resume();
    notice.restart();
    notice.cancel();
    interval(secs(1), |_| panic!("no timer on the server"));
    let save = debounce(secs(1), |(): ()| panic!("no timer on the server"));
    save.call(());
    save.flush();
    save.cancel();
    View::Text("done".into())
}

#[test]
fn an_island_that_is_rendered_many_times_keeps_nothing() {
    for _ in 0..1000 {
        let html = render(island("notice", (), page)).html;
        assert!(html.contains("done"));
    }
    assert_eq!(kept(), 0);
}

#[test]
fn a_function_and_a_value_are_dropped_at_once() {
    let held = Rc::new(());
    let (timer, value) = (Rc::clone(&held), Rc::clone(&held));
    timeout(secs(1), move |_| drop(timer.clone()));
    let save = debounce(secs(1), |_: Rc<()>| {});
    save.call(value);
    assert_eq!(Rc::strong_count(&held), 1);
    assert_eq!(kept(), 0);
}

#[test]
fn a_timer_without_a_host_stays_without_one() {
    let timer = timeout(secs(1), |_| panic!("made without a host"));
    let clock = TestClock::install();
    timer.restart();
    clock.advance(secs(5));
    assert_eq!(kept(), 0);
}

/// The HTML of a load on the server is the loading state.
fn list(key: Option<u32>) -> View {
    let asked = Rc::new(Cell::new(0));
    let count = Rc::clone(&asked);
    let tasks = load(
        move || {
            count.set(count.get() + 1);
            key
        },
        |_, _| -> Ready<Result<String, String>> { panic!("no request on the server") },
    )
    .time_limit(secs(1))
    .gather(secs(1))
    .retry(|_, _| panic!("no retry on the server"));
    tasks.reload();
    tasks.edit(|_| panic!("there is no value"));
    assert_eq!(asked.get(), 1, "the key runs one time");
    let (value, error, running) = (tasks.value(), tasks.error(), tasks.running());
    View::Text(
        format!(
            "{:?} {:?} {}",
            value.get_untracked(),
            error.get_untracked(),
            running.get_untracked()
        )
        .into(),
    )
}

#[test]
fn render_of_a_load_calls_no_function_and_writes_the_loading_state() {
    let html = render(island("list", Some(1), list)).html;
    assert!(html.contains("None None true"), "{html}");
    let html = render(island("list", None, list)).html;
    assert!(html.contains("None None false"), "{html}");
    assert_eq!(kept(), 0);
}

/// A write on the server never runs: `run` gives `false`, and no function is
/// called.
fn writes((): ()) -> View {
    let save = write(|_: u32, _| -> Ready<Result<u32, ()>> { panic!("no send on the server") })
        .time_limit(secs(1))
        .on_done(|_, _| panic!("no result on the server"));
    let each = write_each(
        |n: &u32| *n,
        |_: u32, _| -> Ready<Result<u32, ()>> { panic!("no send on the server") },
    )
    .time_limit(secs(1))
    .on_done(|_, _| panic!("no result on the server"));
    let ran = (save.run(1), each.run(1));
    save.cancel();
    each.cancel(&1);
    View::Text(
        format!(
            "{ran:?} {:?} {:?}",
            save.running().get_untracked(),
            each.running(&1)
        )
        .into(),
    )
}

#[test]
fn render_of_a_write_calls_no_function_and_run_gives_false() {
    let html = render(island("writes", (), writes)).html;
    assert!(html.contains("(false, false) false None"), "{html}");
    assert_eq!(kept(), 0);
}
