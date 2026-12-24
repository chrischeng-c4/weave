use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::date::retry_after;
use super::multipart::{Data, Part};
use super::{
    Body, File, HttpError, Multipart, Request, Response, header_lines, is_good, read_answer,
    with_type,
};
use crate::testing::{Calls, TestClock};
use crate::{Cancel, Progress, load, signal, write};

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
        Request::put("/tasks/1").multipart(Multipart::new().text("a", "b")),
        Request::patch("/tasks/1"),
        Request::delete("/tasks/1"),
    ] {
        for progress in [false, true] {
            let (request, cancel) = (request.clone(), Cancel::default());
            let answer = if progress {
                request.send_with_progress(&cancel).await
            } else {
                request.send(&cancel).await
            };
            let error = answer.unwrap_err();
            assert!(matches!(error, HttpError::Network(_)), "{error:?}");
        }
    }
}

#[tokio::test]
async fn a_body_that_cannot_be_json_is_an_error_of_send() {
    let body = std::collections::HashMap::from([((1, 2), 3)]);
    let request = Request::post("/tasks").json(&body);
    let cancel = Cancel::default();
    let error = request.clone().send(&cancel).await.unwrap_err();
    assert!(matches!(error, HttpError::Decode(_)), "{error:?}");
    let error = request.send_with_progress(&cancel).await.unwrap_err();
    assert!(matches!(error, HttpError::Decode(_)), "{error:?}");
}

#[test]
fn each_method_has_its_name() {
    let names = [
        Request::get("/x"),
        Request::post("/x"),
        Request::put("/x"),
        Request::patch("/x"),
        Request::delete("/x"),
    ]
    .map(|request| request.method);
    assert_eq!(names, ["GET", "POST", "PUT", "PATCH", "DELETE"]);
}

fn photo() -> File {
    File::new("tea.png", "image/png", vec![0, 255, 7])
}

#[test]
fn a_form_keeps_the_order_and_the_names_of_its_parts() {
    let form = Multipart::new()
        .text("note", "茶")
        .file("photo", photo())
        .text("note", "")
        .file("photo", File::new("", "", []));
    assert_eq!(
        form.parts,
        [
            ("note".to_owned(), Part::Text("茶".to_owned())),
            ("photo".to_owned(), Part::File(photo())),
            ("note".to_owned(), Part::Text(String::new())),
            ("photo".to_owned(), Part::File(File::new("", "", []))),
        ]
    );
    assert_eq!(Multipart::default(), Multipart::new());
}

#[test]
fn a_file_says_its_name_type_and_size_and_its_debug_hides_the_content() {
    let file = photo();
    assert_eq!(file.file_name(), "tea.png");
    assert_eq!(file.content_type(), "image/png");
    assert_eq!(file.size(), 3);
    assert_eq!(
        format!("{file:?}"),
        r#"File { file_name: "tea.png", content_type: "image/png", size: 3 }"#
    );
    assert_eq!(file, photo());
    assert_ne!(file, File::new("tea.png", "image/png", vec![0, 255, 8]));
}

#[test]
fn a_clone_of_a_file_shares_the_bytes() {
    let file = photo();
    let Data::Bytes(bytes) = &file.data;
    let clone = file.clone();
    let Data::Bytes(other) = &clone.data;
    assert!(std::sync::Arc::ptr_eq(bytes, other));
}

#[test]
fn the_last_body_of_a_request_counts() {
    let form = || Multipart::new().file("photo", photo());
    let request = Request::put("/x").json(&1).multipart(form());
    assert_eq!(request.body, Some(Ok(Body::Multipart(form()))));
    let request = Request::put("/x").multipart(form()).json(&1);
    assert_eq!(request.body, Some(Ok(Body::Json("1".to_owned()))));
}

#[test]
fn the_app_sets_the_type_of_json_but_not_of_a_form() {
    let own = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let headers = || vec![own("Content-Type", "text/x"), own("x-app", "yes")];
    let json = Body::Json("1".to_owned());
    assert_eq!(
        with_type(Some(&json), headers()),
        [
            own("content-type", "application/json"),
            own("Content-Type", "text/x"),
            own("x-app", "yes")
        ]
    );
    let form = Body::Multipart(Multipart::new());
    assert_eq!(with_type(Some(&form), headers()), [own("x-app", "yes")]);
    assert_eq!(with_type(None, headers()), headers());
}

#[test]
fn the_headers_of_an_answer_are_read_from_one_text() {
    let own = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    assert_eq!(header_lines(""), []);
    assert_eq!(
        header_lines(
            "content-disposition: attachment; filename=\"a: b.pdf\"\r\n\
             x-empty: \r\nx-many: one, two\r\n"
        ),
        [
            own("content-disposition", "attachment; filename=\"a: b.pdf\""),
            own("x-empty", ""),
            own("x-many", "one, two"),
        ]
    );
}

#[test]
fn an_answer_with_the_status_of_an_error_is_one_with_its_text() {
    let headers = || vec![("retry-after".to_owned(), "7".to_owned())];
    let read =
        |status, headers, body: &[u8]| read_answer(status, headers, body.to_vec(), Duration::ZERO);
    let good = read(200, headers(), &[255]).unwrap();
    assert_eq!(
        good,
        Response::new(200, [255]).with_header("retry-after", "7")
    );
    for (headers, retry_after) in [
        (headers(), Some(Duration::from_secs(7))),
        (Vec::new(), None),
    ] {
        assert_eq!(
            read(503, headers, b"\xef\xbb\xbffull \xff"),
            Err(HttpError::Status {
                status: 503,
                body: "full \u{fffd}".to_owned(),
                retry_after,
            })
        );
    }
}

#[test]
fn an_answer_gives_its_bytes_unchanged() {
    let pdf = [b'%', b'P', 0, 255, 254, b'\n'];
    let answer = Response::new(200, pdf);
    assert_eq!(answer.bytes(), pdf);
    assert_eq!(answer.text(), "%P\0\u{fffd}\u{fffd}\n");
    assert_eq!(answer.text(), "%P\0\u{fffd}\u{fffd}\n", "a second time");
    // A text that was read does not change what the answer is.
    assert_eq!(answer, Response::new(200, pdf));
    assert_eq!(answer.clone().into_bytes(), pdf);
    assert_ne!(answer, Response::new(201, pdf));
    assert_ne!(answer, Response::new(200, "%P"));
    assert_eq!(Response::new(204, "").bytes(), b"");
}

#[test]
fn the_text_has_no_byte_order_mark_but_the_bytes_do() {
    let answer = Response::new(200, "\u{feff}[1]");
    assert_eq!(answer.text(), "[1]");
    assert_eq!(answer.json::<Vec<u8>>().unwrap(), [1]);
    assert_eq!(answer.bytes(), "\u{feff}[1]".as_bytes());
    let broken = Response::new(200, *b"\xef\xbb\xbf\xff");
    assert_eq!(broken.text(), "\u{fffd}");
}

#[test]
fn an_answer_gives_a_header_in_any_case_of_its_name() {
    let answer = Response::new(200, "a,b")
        .with_header("Content-Type", "text/csv")
        .with_header("content-disposition", "attachment")
        .with_header("x-page", "1")
        .with_header("X-Page", "2");
    assert_eq!(answer.header("content-type"), Some("text/csv"));
    assert_eq!(answer.header("Content-Disposition"), Some("attachment"));
    assert_eq!(answer.header("x-page"), Some("2"), "the last value");
    assert_eq!(answer.header("etag"), None);
    assert_ne!(answer, Response::new(200, "a,b"));
}

#[test]
fn the_debug_of_an_answer_has_the_text_or_the_size() {
    let answer = Response::new(200, "hi").with_header("etag", "7");
    assert_eq!(
        format!("{answer:?}"),
        r#"Response { status: 200, headers: [("etag", "7")], text: "hi" }"#
    );
    assert_eq!(
        format!("{:?}", Response::new(200, [255, 0])),
        "Response { status: 200, headers: [], size: 2 }"
    );
}

#[test]
#[should_panic(expected = "a `Response` has a status from 200 to 299, not 404")]
fn an_answer_with_the_status_of_an_error_cannot_be_made() {
    let _ = Response::new(404, "");
}

#[test]
fn a_test_answers_a_download_and_another_key_cancels_it() {
    let clock = TestClock::install();
    let calls = Calls::<u32, Result<Response, HttpError>>::new();
    let (month, set_month) = signal(Some(1));
    let report = load(move || month.get(), calls.function());
    clock.run_due();
    let first = calls.next().unwrap();
    set_month.set(Some(2));
    assert!(first.cancel.is_cancelled());
    first.answer(Ok(Response::new(200, "old")));
    clock.run_due();
    assert_eq!(report.value().get(), None, "nobody waits for the first");
    let pdf = || Response::new(200, [255, 0]).with_header("content-type", "application/pdf");
    calls.next().unwrap().answer(Ok(pdf()));
    clock.run_due();
    assert_eq!(report.value().get(), Some(pdf()));
}

#[test]
fn a_test_gets_the_file_of_an_upload_and_the_cancel_stops_it() {
    let clock = TestClock::install();
    let calls = Calls::<File, Result<Response, HttpError>>::new();
    let upload = write(calls.function());
    assert!(upload.run(photo()));
    clock.run_due();
    let call = calls.next().unwrap();
    assert_eq!(call.input, photo());
    assert!(!call.cancel.is_cancelled());
    let half = Progress { sent: 2, total: 4 };
    call.cancel.report_progress(half);
    assert_eq!(upload.progress().get(), Some(half));
    upload.cancel();
    assert_eq!(upload.progress().get(), None);
    assert!(call.cancel.is_cancelled());
    clock.run_due();
    assert!(!upload.running().get());
    assert_eq!(upload.value().get(), None);
    assert_eq!(upload.error().get(), None);
}
