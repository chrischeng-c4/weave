//! The state and the view. Nothing here knows about a window.

use std::thread;
use std::time::Duration;

use surface::{Align, Node, Role, Style};
use surface_app::{CloseDecision, Key, Modifiers, Shortcut, View};
use surface_material::{ButtonKind, Theme, typography};
use weave_desktop::{Action, WeaveApp, action};
use weave_reactive::signal;

// Outside macOS, `main` does not call this function. It is still compiled and tested.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn app(wake: impl Fn() + Send + Sync + 'static) -> WeaveApp {
    WeaveApp::new(wake, |cx| {
        cx.title("Weave desktop");
        let theme = Theme::light();
        let (clicks, set_clicks) = signal(0u32);
        let (working, set_working) = signal(false);
        let (sum, set_sum) = signal(None::<u64>);
        // A thread returns data. Only this function, on the UI thread, writes it.
        let done = cx.sender(move |value: u64| {
            set_sum.set(Some(value));
            set_working.set(false);
        });

        // The `a` key does what the first button does.
        cx.shortcuts(move || {
            vec![Shortcut::new(
                Key::Character("a".into()),
                Modifiers::default(),
                action(move || set_clicks.update(|n| *n += 1)),
            )]
        });
        // The window does not close while the background work runs.
        cx.close_requested(move || {
            if working.get() {
                CloseDecision::Cancel
            } else {
                CloseDecision::Allow
            }
        });

        move || {
            let count = action(move || set_clicks.update(|n| *n += 1));
            let done = done.clone();
            let start = action(move || {
                set_working.set(true);
                set_sum.set(None);
                let done = done.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(1));
                    done.send((1..=10_000_000u64).sum());
                });
            });
            let result = match sum.get() {
                Some(value) => format!("背景工作結果：{value}"),
                None if working.get() => "計算中……".to_owned(),
                None => "尚未開始背景工作".to_owned(),
            };

            View::new(
                Node::new(Role::Window, "Weave desktop").styled(
                    Style::column()
                        .align(Align::Center)
                        .padding(24.)
                        .gap(16.)
                        .background(theme.colors.surface),
                ),
            )
            .children([
                text(&theme, "count", format!("點擊次數：{}", clicks.get())),
                theme.button_with("add", "按一下", ButtonKind::Filled, false, count),
                text(&theme, "result", result),
                theme.button_with(
                    "start",
                    "開始背景工作",
                    ButtonKind::Tonal,
                    working.get(),
                    start,
                ),
            ])
        }
    })
}

fn text(theme: &Theme, id: &str, content: String) -> View<Action> {
    View::new(
        Node::new(Role::Text, content.clone())
            .id(id)
            .text(content)
            .styled(
                Style::column()
                    .with_text_style(typography::BODY_LARGE)
                    .foreground(theme.colors.on_surface),
            ),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use surface_app::{Key, KeyPress, Modifiers, Runtime};
    use weave_desktop::testing::Harness;

    /// Longer than the background work, with room for a slow machine.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn open() -> Harness {
        Harness::open(480., 320., |wake| super::app(move || wake.wake()))
    }

    fn text(harness: &Harness, id: &str) -> String {
        let dom = harness.runtime().dom();
        let node = dom
            .by_id(id)
            .unwrap_or_else(|| panic!("no node with the id {id:?}"));
        dom.get(node)
            .expect("the node is in the DOM")
            .text_value()
            .expect("the node has a text")
            .to_owned()
    }

    #[test]
    fn the_window_does_not_close_while_the_background_work_runs() {
        let mut harness = open();
        harness.runtime_mut().activate("start").unwrap();
        assert!(!harness.runtime_mut().request_close().unwrap());

        harness.wait("result", PATIENCE, |harness| {
            text(harness, "result").ends_with("50000005000000")
        });

        assert!(harness.runtime_mut().request_close().unwrap());
    }

    #[test]
    fn the_a_key_counts_a_click() {
        let mut harness = open();
        let press = KeyPress::new(Key::Character("a".into()), Modifiers::default());

        assert!(harness.runtime_mut().shortcut(&press).unwrap());

        assert_eq!(text(&harness, "count"), "點擊次數：1");
    }

    // No window: build the first view and read its semantic snapshot.
    #[test]
    fn first_view_has_the_counter_the_result_and_both_buttons() {
        let runtime = Runtime::new(super::app(|| {})).expect("the first view builds");
        let dom = runtime.snapshot().dom;
        let node = |id: &str| {
            dom.nodes
                .iter()
                .find(|node| node.stable_id() == Some(id))
                .unwrap_or_else(|| panic!("no node with the id {id:?}"))
        };

        assert_eq!(node("count").text_value(), Some("點擊次數：0"));
        assert_eq!(node("result").text_value(), Some("尚未開始背景工作"));
        node("add");
        node("start");
    }
}
