//! The progress of a write with the test clock (ADR 0030, decisions 11 to 15).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weave_async::testing::{Call, Calls, TestClock, kept};
use weave_async::{Cancel, Failure, Progress, Write, WriteEach, load, write, write_each};
use weave_reactive::{effect, scope, scope_slot};

use crate::{Answer, next, secs, with_clock};

type Api = Calls<&'static str, Answer>;
type Save = Write<&'static str, u32, &'static str>;
type Each = WriteEach<&'static str, &'static str, u32, &'static str>;

const fn sent(sent: u64) -> Progress {
    Progress { sent, total: 10 }
}

fn report(call: &Call<&'static str, Answer>, bytes: u64) {
    call.cancel.report_progress(sent(bytes));
}

fn progress(save: Save) -> Option<Progress> {
    save.progress().get_untracked()
}

fn each(api: &Api) -> Each {
    write_each(|key: &&'static str| *key, api.function())
}

/// How a run ends, apart from the end of its scope.
#[derive(Clone, Copy, Debug)]
enum End {
    Answer,
    Error,
    Limit,
    Cancel,
}

const ENDS: [End; 4] = [End::Answer, End::Error, End::Limit, End::Cancel];

#[test]
fn a_write_shows_the_last_report_until_the_run_is_over() {
    with_clock(|clock, api: &Api| {
        for end in ENDS {
            let save = write(api.function());
            let seen = Rc::new(Cell::new(false));
            let told = Rc::clone(&seen);
            save.on_done(move |_, _| {
                assert_eq!(progress(save), None, "the run is over");
                told.set(true);
            });
            assert_eq!(progress(save), None);
            save.run("one");
            assert_eq!(progress(save), None, "no report yet");
            let call = next(api);
            for bytes in [0, 4, 10] {
                report(&call, bytes);
                assert_eq!(progress(save), Some(sent(bytes)));
            }
            clock.run_due();
            assert_eq!(progress(save), Some(sent(10)), "the server still works");
            let cancel = call.cancel.clone();
            match end {
                End::Answer => call.answer(Ok(1)),
                End::Error => call.answer(Err("full")),
                End::Limit => clock.advance(secs(60)),
                End::Cancel => save.cancel(),
            }
            clock.run_due();
            assert_eq!(progress(save), None, "{end:?}");
            assert_eq!(seen.get(), !matches!(end, End::Cancel));

            // A late report is not one of the next run.
            cancel.report_progress(sent(5));
            assert_eq!(progress(save), None, "{end:?}");
            save.run("two");
            cancel.report_progress(sent(6));
            assert_eq!(progress(save), None, "{end:?}");
            let call = next(api);
            report(&call, 1);
            cancel.report_progress(sent(7));
            assert_eq!(progress(save), Some(sent(1)), "{end:?}");
            save.cancel();
        }
    });
}

#[test]
fn a_report_after_the_end_of_the_scope_does_nothing() {
    with_clock(|clock, api: &Api| {
        for end in [End::Answer, End::Error, End::Limit] {
            let dialog = scope_slot();
            let before = kept();
            dialog.enter(|| {
                write(api.function()).run("one");
                each(api).run("two");
            });
            let calls = [next(api), next(api)];
            for call in &calls {
                report(call, 1);
            }
            dialog.clear();
            for call in &calls {
                report(call, 2);
                assert!(!call.cancel.is_cancelled(), "the write goes on");
            }
            let cancels = calls.each_ref().map(|call| call.cancel.clone());
            for call in calls {
                match end {
                    End::Answer => call.answer(Ok(1)),
                    End::Error => call.answer(Err("full")),
                    End::Limit | End::Cancel => {}
                }
            }
            clock.advance(secs(60));
            for cancel in cancels {
                cancel.report_progress(sent(3));
            }
            assert_eq!(kept(), before, "nothing is left");
        }
    });
}

#[test]
fn a_reader_sees_the_start_each_report_and_the_end_as_one_change_each() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&seen);
        effect(move || {
            let state = (save.running().get(), save.progress().get());
            into.borrow_mut().push(state);
        });
        save.run("one");
        let call = next(api);
        report(&call, 3);
        report(&call, 3);
        report(&call, 10);
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(
            *seen.borrow(),
            [
                (false, None),
                (true, None),
                (true, Some(sent(3))),
                (true, Some(sent(10))),
                (false, None),
            ],
            "an equal report changes nothing"
        );
    });
}

/// Counts the runs of an effect with `read`.
fn reads(read: impl Fn() + 'static) -> Rc<Cell<u32>> {
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    effect(move || {
        read();
        count.set(count.get() + 1);
    });
    runs
}

#[test]
fn a_report_does_not_run_the_readers_of_the_other_facts() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        let many = each(api);
        save.run("one");
        many.run("two");
        let running = reads(move || {
            save.value().get();
            save.error().get();
            save.running().get();
            let _ = many.running(&"two");
        });
        let calls = [next(api), next(api)];
        for call in &calls {
            report(call, 1);
        }
        assert_eq!(running.get(), 1);
        // A run without a report changes no progress.
        let quiet = reads(move || {
            let _ = many.progress(&"two");
        });
        many.run("three");
        next(api).answer(Ok(1));
        clock.run_due();
        assert_eq!(quiet.get(), 1);
    });
}

#[test]
fn each_key_has_its_own_progress() {
    with_clock(|clock, api: &Api| {
        for end in ENDS {
            let upload = each(api);
            assert_eq!(upload.progress(&"a"), None);
            upload.run("a");
            upload.run("b");
            let (a, b) = (next(api), next(api));
            report(&b, 1);
            assert_eq!(upload.progress(&"a"), None);
            report(&a, 2);
            report(&b, 3);
            report(&b, 3);
            assert_eq!(upload.progress(&"a"), Some(sent(2)));
            assert_eq!(upload.progress(&"b"), Some(sent(3)));
            let cancel = a.cancel.clone();
            match end {
                End::Answer => a.answer(Ok(1)),
                End::Error => a.answer(Err("full")),
                End::Limit => {
                    // `b` starts again, so that only `a` is over its limit.
                    clock.advance(secs(1));
                    upload.cancel(&"b");
                    upload.run("b");
                    report(&next(api), 3);
                    clock.advance(secs(59));
                }
                End::Cancel => upload.cancel(&"a"),
            }
            clock.run_due();
            assert_eq!(upload.progress(&"a"), None, "{end:?}");
            assert_eq!(upload.progress(&"b"), Some(sent(3)), "{end:?}");
            upload.run("a");
            cancel.report_progress(sent(9));
            assert_eq!(upload.progress(&"a"), None, "{end:?}: a late report");
            report(&next(api), 4);
            assert_eq!(upload.progress(&"a"), Some(sent(4)));
            upload.cancel(&"a");
            upload.cancel(&"b");
        }
    });
}

#[test]
fn a_reader_of_one_key_follows_its_reports() {
    with_clock(|_, api: &Api| {
        let upload = each(api);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&seen);
        effect(move || into.borrow_mut().push(upload.progress(&"a")));
        upload.run("a");
        let call = next(api);
        for bytes in [1, 1, 2] {
            report(&call, bytes);
        }
        upload.cancel(&"a");
        assert_eq!(
            *seen.borrow(),
            [None, Some(sent(1)), Some(sent(2)), None],
            "an equal report changes nothing"
        );
    });
}

#[test]
fn a_report_of_the_function_itself_counts_from_the_start() {
    with_clock(|_, api: &Api| {
        let start = |api: &Api| {
            let function = api.function();
            move |input, cancel: Cancel| {
                cancel.report_progress(sent(0));
                cancel.report_progress(sent(1));
                function(input, cancel)
            }
        };
        let save = write(start(api));
        save.run("one");
        assert_eq!(progress(save), Some(sent(1)));
        let upload = write_each(|key: &&'static str| *key, start(api));
        upload.run("a");
        assert_eq!(upload.progress(&"a"), Some(sent(1)));
        assert_eq!(upload.progress(&"b"), None);
    });
}

#[test]
fn a_function_that_reports_and_cancels_its_own_run_leaves_no_progress() {
    with_clock(|_, api: &Api| {
        let own = Rc::new(Cell::new(None::<Save>));
        let (inner, function) = (Rc::clone(&own), api.function());
        let save = write(move |input, cancel: Cancel| {
            let late = cancel.clone();
            cancel.on_cancel(move || late.report_progress(sent(2)));
            cancel.report_progress(sent(1));
            inner.get().unwrap().cancel();
            cancel.report_progress(sent(3));
            function(input, cancel)
        });
        own.set(Some(save));
        assert!(save.run("one"));
        assert_eq!(progress(save), None);
        assert!(!save.running().get_untracked());
        own.set(None);
    });
}

#[test]
fn a_report_of_a_function_of_on_cancel_does_nothing() {
    with_clock(|clock, api: &Api| {
        let save = write(api.function());
        for limit in [true, false] {
            save.run("one");
            let call = next(api);
            let late = call.cancel.clone();
            call.cancel.on_cancel(move || late.report_progress(sent(2)));
            report(&call, 1);
            if limit {
                clock.advance(secs(60));
                let error = save.error().get_untracked();
                assert_eq!(error, Some(Failure::TimedOut));
            } else {
                save.cancel();
            }
            assert_eq!(progress(save), None);
        }
    });
}

#[test]
fn a_reader_of_the_progress_can_cancel_the_write_or_end_its_scope() {
    with_clock(|clock, api: &Api| {
        for close in [false, true] {
            let dialog = scope_slot();
            let save = dialog.enter(|| write(api.function())).unwrap();
            effect(move || {
                if save.progress().get().is_none_or(|now| now.sent < 2) {
                    return;
                }
                if close {
                    dialog.clear();
                } else {
                    save.cancel();
                }
            });
            save.run("one");
            let call = next(api);
            report(&call, 1);
            assert!(save.running().get_untracked());
            report(&call, 2);
            assert_eq!(call.cancel.is_cancelled(), !close);
            report(&call, 3);
            call.answer(Ok(1));
            clock.run_due();
        }
    });
}

#[test]
fn a_report_of_a_load_does_nothing() {
    with_clock(|clock, api: &Api| {
        let list = load(|| Some("list"), api.function());
        clock.run_due();
        let call = next(api);
        report(&call, 1);
        call.answer(Ok(1));
        clock.run_due();
        assert_eq!(list.value().get_untracked(), Some(1));
    });
}

#[test]
fn a_cancel_that_the_app_keeps_does_not_keep_the_write() {
    let clock = TestClock::install();
    let held = Rc::new(());
    for end in [true, false] {
        let api = Api::new();
        let (function, send) = (api.function(), Rc::clone(&held));
        let (save, owner) = scope(|| {
            write(move |input, cancel| {
                let _send = &send;
                function(input, cancel)
            })
        });
        save.run("one");
        let call = next(&api);
        report(&call, 1);
        let cancel = call.cancel.clone();
        if end {
            call.answer(Ok(1));
            clock.run_due();
        }
        owner.dispose();
        cancel.report_progress(sent(2));
        let left = if end { 1 } else { 2 };
        assert_eq!(Rc::strong_count(&held), left);
        if !end {
            // The end of an app drops the run that nobody ends.
            drop(clock);
            cancel.report_progress(sent(3));
            assert_eq!(Rc::strong_count(&held), 1);
            return;
        }
    }
}
