//! A server has no host: nothing runs and nothing is kept.

use std::cell::Cell;
use std::future::Ready;
use std::rc::Rc;

use weave_async::testing::{TestClock, kept};
use weave_async::{debounce, interval, load, timeout, write, write_each};
use weave_reactive::{ScopeSlot, scope, scope_slot, signal};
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

fn dialog((): ()) -> View {
    let held = Rc::new(());
    let (sends, tells) = (Rc::clone(&held), Rc::clone(&held));
    let save = write(move |_: u32, _| -> Ready<Result<u32, u32>> {
        panic!("no write on the server: {sends:?}")
    })
    .time_limit(secs(1))
    .on_done(move |_, _| panic!("no result on the server: {tells:?}"));
    let each = write_each(
        |_: &u32| -> u32 { panic!("no key on the server") },
        |_: u32, _| -> Ready<Result<u32, u32>> { panic!("no write on the server") },
    )
    .time_limit(secs(1))
    .on_done(|_, _| panic!("no result on the server"));
    assert_eq!(Rc::strong_count(&held), 1, "the functions are dropped");
    assert!(!save.run(1));
    assert!(!each.run(1));
    save.cancel();
    each.cancel(&1);
    assert_eq!(each.running(&1), None);
    assert_eq!(each.progress(&1), None);
    assert_eq!(save.progress().get_untracked(), None);
    let (value, error, running) = (save.value(), save.error(), save.running());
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
fn render_of_a_write_calls_no_function_and_keeps_nothing() {
    for _ in 0..1000 {
        let html = render(island("dialog", (), dialog)).html;
        assert!(html.contains("None None false"), "{html}");
    }
    assert_eq!(kept(), 0);
}

/// A key that closes its dialog when it is dropped, after `armed` is set.
#[derive(Clone)]
struct Closes(u32, Rc<Cell<bool>>, ScopeSlot);

impl PartialEq for Closes {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Drop for Closes {
    fn drop(&mut self) {
        if self.1.get() {
            self.2.clear();
        }
    }
}

/// Changes the key of a load whose key signal is in the same dialog. The
/// function of the key, or the drop of the old key, closes the dialog.
fn a_key_that_closes_the_dialog(by_function: bool) {
    let ((), owner) = scope(|| {
        let (dialog, armed) = (scope_slot(), Rc::new(Cell::new(false)));
        let arm = Rc::clone(&armed);
        let runs = Rc::new(Cell::new(0));
        let count = Rc::clone(&runs);
        let select = dialog
            .enter(|| {
                let (selected, select) = signal(1);
                load(
                    move || {
                        count.set(count.get() + 1);
                        let key = selected.get();
                        if by_function && key == 2 {
                            dialog.clear();
                        }
                        Some(Closes(key, Rc::clone(&armed), dialog))
                    },
                    |_, _| -> Ready<Result<u32, u32>> { panic!("no request on the server") },
                );
                select
            })
            .unwrap();
        arm.set(!by_function);
        select.set(2);
        assert_eq!(runs.get(), 2, "it does not look again: the scope is gone");
    });
    owner.dispose();
    assert_eq!(kept(), 0);
}

#[test]
fn the_drop_of_an_old_key_can_end_the_scope() {
    a_key_that_closes_the_dialog(false);
}

#[test]
fn the_function_of_the_key_can_end_the_scope() {
    a_key_that_closes_the_dialog(true);
}
