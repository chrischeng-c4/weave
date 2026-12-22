use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::date::retry_after;
use super::{HttpError, Request, Response, is_good};
use crate::Cancel;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Problem {
    message: String,
}

fn status(body: &str) -> HttpError {
    HttpError::Status {
        status: 429,
        body: body.to_owned(),
        retry_after: Some(Duration::from_secs(2)),
    }
}

/// Sun, 06 Nov 1994 08:49:37 GMT, the example of RFC 9110.
const EXAMPLE: u64 = 784_111_777;

#[test]
fn retry_after_reads_seconds_and_a_date() {
    let at = |value| retry_after(value, Duration::from_secs(EXAMPLE - 90));
    assert_eq!(at("120"), Some(Duration::from_secs(120)));
    assert_eq!(at(" 0 "), Some(Duration::ZERO));
    assert_eq!(
        at("Sun, 06 Nov 1994 08:49:37 GMT"),
        Some(Duration::from_secs(90))
    );
}

#[test]
fn retry_after_counts_the_days_of_each_month_and_of_a_leap_year() {
    for (date, seconds) in [
        ("Thu, 01 Jan 1970 00:00:00 GMT", 0),
        ("Tue, 29 Feb 2000 00:00:00 GMT", 951_782_400),
        ("Wed, 01 Mar 2000 00:00:00 GMT", 951_868_800),
        ("Thu, 31 Dec 2026 23:59:59 GMT", 1_798_761_599),
        ("Sun, 29 Feb 2032 12:00:00 GMT", 1_961_668_800),
        ("Mon, 01 Mar 2100 00:00:00 GMT", 4_107_542_400),
    ] {
        let left = retry_after(date, Duration::ZERO);
        assert_eq!(left, Some(Duration::from_secs(seconds)), "{date}");
    }
    let year: Vec<_> = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .into_iter()
    .map(|month| {
        let date = format!("Xxx, 01 {month} 1970 00:00:00 GMT");
        retry_after(&date, Duration::ZERO).unwrap().as_secs() / 86_400
    })
    .collect();
    assert_eq!(
        year,
        [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334]
    );
}

#[test]
fn a_date_that_is_over_is_zero_and_other_text_is_nothing() {
    let now = Duration::from_secs(EXAMPLE + 1);
    assert_eq!(
        retry_after("Sun, 06 Nov 1994 08:49:37 GMT", now),
        Some(Duration::ZERO)
    );
    for bad in [
        "",
        "soon",
        "-1",
        "+5",
        "1.5",
        "99999999999999999999999",
        "Sun, 06 Nov 1994 08:49:37",
        "Sun, 06 Nov 1994 08:49:37 CET",
        "Sun, 06 Nov 1994 08:49:37 GMT x",
        "Sun, 06 Nox 1994 08:49:37 GMT",
        "Sun, 00 Nov 1994 08:49:37 GMT",
        "Sun, 31 Nov 1994 08:49:37 GMT",
        "Tue, 29 Feb 2100 08:49:37 GMT",
        "Sun, 06 Nov 1969 08:49:37 GMT",
        "Sun, 06 Nov 1994 24:49:37 GMT",
        "Sun, 06 Nov 1994 08:60:37 GMT",
        "Sun, 06 Nov 1994 08:49:61 GMT",
        "Sun, 06 Nov 1994 08:49 GMT",
        "Sun, 06 Nov 1994 08:49:37:00 GMT",
        "Sun, aa Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-1994 08:49:37 GMT",
        "Sunday, 06-Nov-18446744073709551615 08:49:37 GMT",
        "Sun, 06 Nov 18446744073709551615 08:49:37 GMT",
        "Sun Nov  6 08:49:37 18446744073709551615",
        "Sun, 18446744073709551615 Nov 1994 08:49:37 GMT",
        "Sun, 06 Nov 1994 18446744073709551615:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37",
        "Sunday, 06-Nov-94-1 08:49:37 GMT",
        "Sunday, 31-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37",
        "Sun Nov  6 08:49:37 1994 GMT",
        "Sun Nov 31 08:49:37 1994",
    ] {
        assert_eq!(retry_after(bad, now), None, "{bad}");
    }
    // A leap second is a valid time.
    assert!(retry_after("Sat, 31 Dec 2016 23:59:60 GMT", now).is_some());
}

#[test]
fn the_two_old_forms_of_a_date_are_read_too() {
    let now = Duration::from_secs(EXAMPLE - 60);
    for old in ["Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994"] {
        assert_eq!(retry_after(old, now), Some(Duration::from_mins(1)), "{old}");
    }
    // Two digits of a year more than 50 years ahead mean the past.
    let year = |text: &str, now: u64| {
        let date = format!("Friday, 01-Jan-{text} 00:00:00 GMT");
        retry_after(&date, Duration::from_secs(now)).unwrap()
    };
    // 2026-01-01.
    let now = 1_767_225_600;
    assert_eq!(year("27", now), Duration::from_hours(365 * 24));
    assert_eq!(year("26", now), Duration::ZERO);
    assert!(year("76", now) > Duration::ZERO, "50 years ahead");
    assert_eq!(year("77", now), Duration::ZERO, "1977");
}

#[test]
fn a_good_status_is_from_200_to_299() {
    for (status, good) in [
        (199, false),
        (200, true),
        (206, true),
        (299, true),
        (300, false),
    ] {
        assert_eq!(is_good(status), good, "{status}");
    }
}

#[test]
fn an_answer_gives_its_status_text_and_json() {
    let answer = Response::new(201, r#"{"message":"made"}"#.to_owned());
    assert_eq!(answer.status(), 201);
    assert_eq!(answer.text(), r#"{"message":"made"}"#);
    let made: Problem = answer.json().unwrap();
    assert_eq!(made.message, "made");
    for body in ["", "<p>", "{}"] {
        let answer = Response::new(200, body.to_owned());
        let error = answer.json::<Problem>().unwrap_err();
        assert!(matches!(error, HttpError::Decode(_)), "{body}: {error:?}");
    }
}

#[test]
fn an_error_reads_its_body_as_the_type_of_the_app() {
    let full = status(r#"{"message":"full"}"#);
    let message = "full".to_owned();
    assert_eq!(full.json(), Some(Problem { message }));
    assert_eq!(status("<p>").json::<Problem>(), None);
    assert_eq!(HttpError::Network("x".into()).json::<Problem>(), None);
    assert_eq!(HttpError::Decode("x".into()).json::<Problem>(), None);
}

#[test]
fn an_error_says_what_happened() {
    let texts = [
        HttpError::Network("refused".into()),
        status("full"),
        HttpError::Decode("line 1".into()),
    ]
    .map(|error| {
        let error: Box<dyn std::error::Error> = Box::new(error);
        error.to_string()
    });
    assert_eq!(
        texts,
        [
            "no answer: refused",
            "the server answered with the status 429",
            "not the expected JSON: line 1"
        ]
    );
}

#[tokio::test]
async fn outside_the_browser_send_gives_an_error() {
    for request in [
        Request::get("/tasks"),
        Request::post("/tasks").json(&1).header("x-app", "yes"),
        Request::patch("/tasks/1"),
        Request::delete("/tasks/1"),
    ] {
        let error = request.send(&Cancel::default()).await.unwrap_err();
        assert!(matches!(error, HttpError::Network(_)), "{error:?}");
    }
}

#[tokio::test]
async fn a_body_that_cannot_be_json_is_an_error_of_send() {
    let body = std::collections::HashMap::from([((1, 2), 3)]);
    let request = Request::post("/tasks").json(&body);
    let error = request.send(&Cancel::default()).await.unwrap_err();
    assert!(matches!(error, HttpError::Decode(_)), "{error:?}");
}
