//! `new_version`: whether a newer version of the app is there (ADR 0026).

#[cfg(target_arch = "wasm32")]
mod browser;

use weave_reactive::{ReadSignal, signal};

/// Where the server says its version.
#[cfg(any(feature = "ssr", target_arch = "wasm32"))]
pub(crate) const PATH: &str = "/_weave/version.txt";

/// `false` on the server and at the start. It becomes `true` when the server
/// of the page has another version than the page, and it stays `true`. See
/// `App::version`; without it, nothing asks and it stays `false`.
///
/// Weave never loads the page again by itself.
pub fn new_version() -> ReadSignal<bool> {
    let (new, set_new) = signal(false);
    // Each call has its own signal, so an island that hydrates later agrees
    // with the server, which wrote `false`.
    #[cfg(target_arch = "wasm32")]
    browser::join(set_new);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = set_new;
    new
}

/// Whether `text` can be a version: 1 to 64 characters that are safe in an
/// HTML attribute and in a file.
#[cfg(any(test, feature = "ssr", target_arch = "wasm32"))]
pub(crate) fn valid(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-+:".contains(&byte))
}

/// The version in an answer of the server, or `None` when it does not count.
#[cfg(any(test, target_arch = "wasm32"))]
fn read_answer<'a>(
    status: u16,
    content_type: Option<&str>,
    redirected: bool,
    body: &'a str,
) -> Option<&'a str> {
    let kind = content_type?.split(';').next()?.trim();
    let text = body.trim_ascii();
    let counts =
        status == 200 && !redirected && kind.eq_ignore_ascii_case("text/plain") && valid(text);
    counts.then_some(text)
}

/// How long after a question the next one is due on a page that stays visible.
#[cfg(any(test, target_arch = "wasm32"))]
const EVERY: i64 = 5 * 60_000;
/// How old the last question must be for a page that becomes visible to ask.
#[cfg(any(test, target_arch = "wasm32"))]
const SHOWN: i64 = 60_000;
/// The time between the answers that confirm another version.
#[cfg(any(test, target_arch = "wasm32"))]
const CONFIRM: i64 = 30_000;
/// How many answers in a row with another version make it certain.
#[cfg(any(test, target_arch = "wasm32"))]
const ANSWERS: u8 = 3;

/// The rules of one page: when to ask, and what the answers mean. Times are in
/// milliseconds.
#[cfg(any(test, target_arch = "wasm32"))]
struct Watch {
    current: String,
    asked_at: i64,
    /// A question is on its way.
    asking: bool,
    /// Another version, and how many answers in a row had it.
    other: Option<(String, u8)>,
}

#[cfg(any(test, target_arch = "wasm32"))]
impl Watch {
    fn new(current: String, now: i64) -> Self {
        Self {
            current,
            asked_at: now,
            asking: false,
            other: None,
        }
    }

    /// Whether a new version is certain. It stays so.
    fn certain(&self) -> bool {
        self.other
            .as_ref()
            .is_some_and(|(_, count)| *count >= ANSWERS)
    }

    /// How long until the next question, while the page is visible. `shown`
    /// says that it has just become visible. `None` while a question waits for
    /// its answer, and when a new version is certain.
    fn wait(&self, now: i64, shown: bool) -> Option<i64> {
        if self.asking || self.certain() {
            return None;
        }
        let confirming = self.other.is_some();
        let limit = match (confirming, shown) {
            (true, _) => CONFIRM,
            (false, true) => SHOWN,
            (false, false) => EVERY,
        };
        let past = now - self.asked_at;
        // A clock that went back must not stop the questions.
        if past < 0 || past >= limit {
            Some(0)
        } else if confirming {
            Some(CONFIRM - past)
        } else {
            Some(EVERY - past)
        }
    }

    /// A question goes to the server now.
    fn ask(&mut self, now: i64) {
        self.asked_at = now;
        self.asking = true;
    }

    /// Takes the answer to the question; `None` is no answer. `true` when a new
    /// version is certain.
    fn answer(&mut self, answer: Option<&str>) -> bool {
        self.asking = false;
        if !self.certain() {
            match answer {
                None => {}
                Some(version) if version == self.current => self.other = None,
                Some(version) => match &mut self.other {
                    Some((other, count)) if other == version => *count += 1,
                    other => *other = Some((version.to_owned(), 1)),
                },
            }
        }
        self.certain()
    }
}

#[cfg(test)]
mod tests {
    use super::{Watch, read_answer, valid};

    const MINUTE: i64 = 60_000;
    const HALF: i64 = 30_000;

    fn watch() -> Watch {
        Watch::new("v1".to_owned(), 0)
    }

    /// Asks when the watch says so, and gives the answer. The result is the
    /// time of the question and whether the new version is certain.
    fn step(watch: &mut Watch, now: i64, answer: Option<&str>) -> (i64, bool) {
        let at = now + watch.wait(now, false).expect("a next question");
        assert_eq!(watch.wait(at, false), Some(0), "it is due");
        watch.ask(at);
        (at, watch.answer(answer))
    }

    #[test]
    fn a_visible_page_asks_every_five_minutes() {
        let mut watch = watch();
        assert_eq!(watch.wait(0, false), Some(5 * MINUTE));
        assert_eq!(watch.wait(2 * MINUTE, false), Some(3 * MINUTE));
        let (at, new) = step(&mut watch, 0, Some("v1"));
        assert_eq!((at, new), (5 * MINUTE, false));
        assert_eq!(watch.wait(at, false), Some(5 * MINUTE));
    }

    #[test]
    fn a_page_that_becomes_visible_asks_at_once_only_after_one_minute() {
        let watch = watch();
        assert_eq!(watch.wait(MINUTE - 1, true), Some(4 * MINUTE + 1));
        assert_eq!(watch.wait(MINUTE, true), Some(0));
    }

    #[test]
    fn there_is_no_second_question_while_one_waits() {
        let mut watch = watch();
        watch.ask(MINUTE);
        assert_eq!(watch.wait(20 * MINUTE, true), None);
        assert_eq!(watch.wait(20 * MINUTE, false), None);
    }

    #[test]
    fn three_answers_in_a_row_with_the_same_other_version_are_a_new_version() {
        let mut watch = watch();
        let (first, new) = step(&mut watch, 0, Some("v2"));
        assert!(!new);
        assert_eq!(watch.wait(first, false), Some(HALF));
        let (second, new) = step(&mut watch, first, Some("v2"));
        assert_eq!((second, new), (first + HALF, false));
        let (third, new) = step(&mut watch, second, Some("v2"));
        assert_eq!((third, new), (second + HALF, true));
    }

    #[test]
    fn it_stays_true_and_does_not_ask_again() {
        let mut watch = watch();
        let mut at = 0;
        for _ in 0..3 {
            (at, _) = step(&mut watch, at, Some("v2"));
        }
        assert_eq!(watch.wait(at + 60 * MINUTE, true), None);
        assert_eq!(watch.wait(at + 60 * MINUTE, false), None);
        assert!(watch.answer(Some("v1")), "still true");
    }

    #[test]
    fn a_short_mix_of_two_versions_is_not_a_new_version() {
        let mut watch = watch();
        let mut at = 0;
        for answer in ["v2", "v2", "v1", "v2", "v2", "v1"] {
            let new;
            (at, new) = step(&mut watch, at, Some(answer));
            assert!(!new, "{answer}");
        }
        assert_eq!(watch.wait(at, false), Some(5 * MINUTE));
    }

    #[test]
    fn the_version_of_the_page_starts_the_count_again() {
        let mut watch = watch();
        let mut at = 0;
        for answer in ["v2", "v2", "v1", "v2", "v2"] {
            let new;
            (at, new) = step(&mut watch, at, Some(answer));
            assert!(!new, "{answer}");
        }
        assert!(step(&mut watch, at, Some("v2")).1);
    }

    #[test]
    fn a_third_version_starts_the_count_with_itself() {
        let mut watch = watch();
        let mut at = 0;
        for answer in ["v2", "v2", "v3", "v3"] {
            let new;
            (at, new) = step(&mut watch, at, Some(answer));
            assert!(!new, "{answer}");
        }
        assert!(step(&mut watch, at, Some("v3")).1);
    }

    #[test]
    fn no_answer_changes_nothing() {
        let mut watch = watch();
        let (at, _) = step(&mut watch, 0, Some("v2"));
        let (at, new) = step(&mut watch, at, None);
        assert!(!new);
        assert_eq!(watch.wait(at, false), Some(HALF));
        let (at, _) = step(&mut watch, at, Some("v2"));
        assert!(step(&mut watch, at, Some("v2")).1);
    }

    #[test]
    fn no_answer_alone_never_counts() {
        let mut watch = watch();
        let mut at = 0;
        for _ in 0..5 {
            let new;
            (at, new) = step(&mut watch, at, None);
            assert!(!new);
            assert_eq!(watch.wait(at, false), Some(5 * MINUTE));
        }
    }

    #[test]
    fn a_page_that_was_hidden_for_long_asks_at_once_and_keeps_the_count() {
        let mut watch = watch();
        let (at, _) = step(&mut watch, 0, Some("v2"));
        let back = at + 600 * MINUTE;
        assert_eq!(watch.wait(back, true), Some(0));
        watch.ask(back);
        assert!(!watch.answer(Some("v2")));
        // The third one still waits for its 30 seconds.
        assert_eq!(watch.wait(back + 1, true), Some(HALF - 1));
        assert!(step(&mut watch, back, Some("v2")).1);
    }

    #[test]
    fn during_the_count_a_page_that_becomes_visible_waits_the_30_seconds() {
        let mut watch = watch();
        let (at, _) = step(&mut watch, 0, Some("v2"));
        assert_eq!(watch.wait(at + HALF - 1, true), Some(1));
        assert_eq!(watch.wait(at + HALF, true), Some(0));
    }

    #[test]
    fn a_clock_that_went_back_does_not_stop_the_questions() {
        let watch = Watch::new("v1".to_owned(), 60 * MINUTE);
        assert_eq!(watch.wait(0, false), Some(0));
    }

    #[test]
    fn only_a_short_plain_text_with_status_200_counts() {
        let plain = Some("text/plain; charset=utf-8");
        assert_eq!(read_answer(200, plain, false, "v2"), Some("v2"));
        assert_eq!(
            read_answer(200, Some("TEXT/Plain"), false, "v2\n"),
            Some("v2")
        );
        assert_eq!(read_answer(200, plain, true, "v2"), None, "a redirect");
        for status in [201, 204, 301, 404, 500, 502] {
            assert_eq!(read_answer(status, plain, false, "v2"), None, "{status}");
        }
        for content_type in [None, Some("text/html"), Some("text/plainx"), Some("")] {
            assert_eq!(read_answer(200, content_type, false, "v2"), None);
        }
        for body in ["", "  \n", "two words", "<html>", "v2\nv3", &"a".repeat(65)] {
            assert_eq!(read_answer(200, plain, false, body), None, "{body:?}");
        }
    }

    #[test]
    fn a_version_has_1_to_64_safe_characters() {
        for text in ["a", "2026-12-20.3", "1.2.3+build_4:5", &"a".repeat(64)] {
            assert!(valid(text), "{text}");
        }
        for text in ["", " a", "a b", "a\n", "é", "a/b", "a\"b", &"a".repeat(65)] {
            assert!(!valid(text), "{text:?}");
        }
    }
}
