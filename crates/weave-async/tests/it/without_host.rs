//! A server has no host: nothing runs and nothing is kept.

use std::rc::Rc;

use weave_async::testing::{TestClock, kept};
use weave_async::{debounce, interval, timeout};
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
