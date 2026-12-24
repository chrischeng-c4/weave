use std::ffi::OsString;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

use super::*;

/// The bytes 0 to 31, the key of the known answers.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OTHER: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";
/// Seven days, the default life.
const WEEK: u64 = 604_800;
const NOW: u64 = 1_700_000_000;
const SESSION: &str = "__Host-session";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Login {
    user: String,
}

fn ada() -> Login {
    Login {
        user: "ada".to_owned(),
    }
}

fn key(text: &str) -> SigningKey {
    SigningKey::from_base64(text).expect("a key")
}

fn sessions() -> Sessions {
    Sessions::new(key(KEY))
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// The `name=value` pair of a cookie.
fn pair(cookie: &Cookie) -> String {
    let header = cookie.header().expect("a valid cookie");
    header.split(';').next().expect("a pair").to_owned()
}

fn value_of(cookie: &Cookie) -> String {
    pair(cookie).split_once('=').expect("a value").1.to_owned()
}

fn request(bytes: &[u8]) -> Option<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.append(COOKIE, HeaderValue::from_bytes(bytes).ok()?);
    Some(headers)
}

fn cookies(text: &str) -> HeaderMap {
    request(text.as_bytes()).expect("a header value")
}

fn read(sessions: &Sessions, cookie_header: &str, now: u64) -> Option<Login> {
    sessions.read_at(&cookies(cookie_header), at(now))
}

fn started(sessions: &Sessions, now: u64) -> String {
    pair(&sessions.start_at(&ada(), at(now)).expect("a session"))
}

/// A token with a right signature for any expiry text and value.
fn forged(purpose: &str, name: &str, expiry: &str, value: &[u8]) -> String {
    let mac = signature(&key(KEY), purpose, name, expiry, value);
    format!(
        "{name}=v1.{expiry}.{}.{}",
        URL_SAFE_NO_PAD.encode(value),
        URL_SAFE_NO_PAD.encode(mac)
    )
}

#[test]
fn the_session_has_the_known_answer() {
    let cookie = sessions().start_at(&ada(), at(NOW)).expect("a session");
    assert_eq!(
        cookie.header().as_deref(),
        Ok("__Host-session=v1.1700604800.eyJ1c2VyIjoiYWRhIn0.\
            owQEbtnwsYml1nETZ-qlUbXa7SbC1XgoSVBQEpFhxyk; \
            Path=/; Max-Age=604800; HttpOnly; Secure; SameSite=Lax")
    );
}

#[test]
fn the_signed_cookie_has_the_known_answer() {
    let cookie = sessions()
        .sign_at(Cookie::new("theme", "dark"), at(NOW))
        .expect("a cookie");
    assert_eq!(
        pair(&cookie),
        "theme=v1.1700604800.ZGFyaw.S4zezRy_FUER3zmDk5jeEGcccxcZ6-gFfooAsphZbV0"
    );
}

#[test]
fn bytes_cannot_move_between_the_parts() {
    let key = key(KEY);
    let parts: [(&str, &str, &str, &[u8]); 9] = [
        ("session", "ab", "12", b"cd"),
        ("sessiona", "b", "12", b"cd"),
        ("sessio", "nab", "12", b"cd"),
        ("session", "a", "b12", b"cd"),
        ("session", "ab1", "2", b"cd"),
        ("session", "ab", "1", b"2cd"),
        ("session", "ab", "12c", b"d"),
        ("session", "ab", "12cd", b""),
        ("session", "", "ab12", b"cd"),
    ];
    let mut seen: Vec<[u8; 32]> = Vec::new();
    for (purpose, name, expiry, value) in parts {
        let mac = signature(&key, purpose, name, expiry, value);
        assert!(!seen.contains(&mac), "{purpose} {name} {expiry} {value:?}");
        seen.push(mac);
    }
}

#[test]
fn a_change_of_any_byte_is_not_read() {
    let sessions = sessions();
    let good = started(&sessions, NOW).into_bytes();
    let start = SESSION.len() + 1;
    for index in 0..good.len() {
        for byte in 0..=255_u8 {
            if byte == good[index] {
                continue;
            }
            let mut bad = good.clone();
            bad[index] = byte;
            // HTTP refuses some bytes before weave sees them.
            let Some(headers) = request(&bad) else {
                continue;
            };
            let read: Option<Login> = sessions.read_at(&headers, at(NOW));
            assert_eq!(read, None, "byte {index} (value from {start}) as {byte}");
        }
    }
    assert_eq!(
        read(&sessions, std::str::from_utf8(&good).unwrap(), NOW),
        Some(ada())
    );
}

#[test]
fn text_that_is_not_a_token_is_not_read() {
    let sessions = sessions();
    let good = started(&sessions, NOW);
    for length in 0..good.len() {
        assert_eq!(read(&sessions, &good[..length], NOW), None, "{length}");
    }
    let long = "a".repeat(100_000);
    let digits = "9".repeat(60);
    for value in [
        "",
        ".",
        "...",
        "v1...",
        "v1.1.2.3.4",
        "v1.1700604800.!!!.???",
        "v1.1700604800.eyJ9.eyJ9",
        "v2.1700604800.eyJ9.eyJ9",
        &long,
        &format!("v1.{digits}.eyJ9.{long}"),
        &format!("v1.{long}.{long}.{long}"),
    ] {
        assert_eq!(read(&sessions, &format!("{SESSION}={value}"), NOW), None);
    }
    let bytes = [SESSION.as_bytes(), b"=v1.\xff\xfe.\xff.\xff"].concat();
    let headers = request(&bytes).expect("a header value");
    assert_eq!(sessions.read_at::<Login>(&headers, at(NOW)), None);
}

#[test]
fn a_signed_text_that_makes_no_sense_is_not_read() {
    let sessions = sessions();
    let json = br#"{"user":"ada"}"#;
    let huge = "9".repeat(60);
    for expiry in ["", "-1", "soon", "1e30", huge.as_str()] {
        let token = forged("session", SESSION, expiry, json);
        assert_eq!(read(&sessions, &token, NOW), None, "{expiry}");
    }
    let token = forged("session", SESSION, &u64::MAX.to_string(), json);
    assert_eq!(read(&sessions, &token, NOW), Some(ada()));
    for value in [&b"not json"[..], b"\xff\xfe", b""] {
        let token = forged("session", SESSION, "1700604800", value);
        assert_eq!(read(&sessions, &token, NOW), None, "{value:?}");
    }
    let token = forged("cookie", "theme", "1700604800", b"\xff");
    assert_eq!(
        sessions.signed_cookie_at(&cookies(&token), "theme", at(NOW)),
        None
    );
}

#[test]
fn a_value_over_the_limit_is_not_read() {
    let sessions = sessions();
    let value = format!(r#"{{"user":"{}"}}"#, "a".repeat(4000));
    let token = forged("session", SESSION, "1700604800", value.as_bytes());
    assert!(token.len() > 4096);
    assert_eq!(read(&sessions, &token, NOW), None);
}

#[test]
fn a_cookie_and_a_session_are_not_each_other() {
    let sessions = sessions();
    let signed = sessions
        .sign_at(Cookie::new(SESSION, r#"{"user":"ada"}"#), at(NOW))
        .expect("a cookie");
    let headers = cookies(&pair(&signed));
    assert_eq!(sessions.read_at::<Login>(&headers, at(NOW)), None);
    assert!(
        sessions
            .signed_cookie_at(&headers, SESSION, at(NOW))
            .is_some()
    );

    let headers = cookies(&started(&sessions, NOW));
    assert_eq!(sessions.signed_cookie_at(&headers, SESSION, at(NOW)), None);
}

#[test]
fn a_value_under_another_name_is_not_read() {
    let sessions = sessions();
    let token = value_of(&sessions.start_at(&ada(), at(NOW)).expect("a session"));
    let admin = sessions.clone().name("admin");
    assert_eq!(read(&admin, &format!("__Host-admin={token}"), NOW), None);

    let signed = sessions
        .sign_at(Cookie::new("a", "1"), at(NOW))
        .expect("a cookie");
    let moved = cookies(&format!("b={}", value_of(&signed)));
    assert_eq!(sessions.signed_cookie_at(&moved, "b", at(NOW)), None);
}

#[test]
fn a_cookie_is_valid_before_its_expiry_only() {
    let sessions = sessions();
    let token = started(&sessions, NOW);
    assert_eq!(read(&sessions, &token, NOW), Some(ada()));
    assert_eq!(read(&sessions, &token, NOW + WEEK - 1), Some(ada()));
    assert_eq!(read(&sessions, &token, NOW + WEEK), None);
    assert_eq!(read(&sessions, &token, NOW + WEEK + 1), None);
    // A clock that is behind the one that signed.
    assert_eq!(read(&sessions, &token, 0), Some(ada()));
}

#[test]
fn a_clock_before_1970_signs_and_reads_nothing() {
    let sessions = sessions();
    let early = UNIX_EPOCH - Duration::from_secs(1);
    assert!(sessions.start_at(&ada(), early).is_err());
    assert!(sessions.sign_at(Cookie::new("a", "1"), early).is_err());
    let headers = cookies(&started(&sessions, NOW));
    assert_eq!(sessions.read_at::<Login>(&headers, early), None);
}

#[test]
fn max_age_sets_the_life_and_the_header() {
    let short = sessions().max_age(Duration::from_secs(60));
    let cookie = short.start_at(&ada(), at(NOW)).expect("a session");
    assert!(cookie.header().unwrap().contains("; Max-Age=60;"));
    assert_eq!(read(&short, &pair(&cookie), NOW + 59), Some(ada()));
    assert_eq!(read(&short, &pair(&cookie), NOW + 60), None);

    let none = sessions().max_age(Duration::ZERO);
    assert_eq!(read(&none, &started(&none, NOW), NOW), None);

    let long = sessions().max_age(Duration::MAX);
    assert_eq!(read(&long, &started(&long, NOW), NOW + WEEK), Some(ada()));

    let own = Cookie::new("a", "1").max_age(Duration::from_secs(5));
    let own = short.sign_at(own, at(NOW)).expect("a cookie");
    assert!(own.header().unwrap().contains("; Max-Age=5;"));
    let headers = cookies(&pair(&own));
    assert_eq!(
        short
            .signed_cookie_at(&headers, "a", at(NOW + 4))
            .as_deref(),
        Some("1")
    );
    assert_eq!(short.signed_cookie_at(&headers, "a", at(NOW + 5)), None);
}

#[test]
fn a_signed_cookie_keeps_any_text_and_its_attributes() {
    let sessions = sessions();
    let text = "a; b=c.d é\n";
    let cookie = Cookie::new("note", text).path("/x").script_readable();
    let cookie = sessions.sign_at(cookie, at(NOW)).expect("a cookie");
    let header = cookie.header().expect("a valid cookie");
    assert!(header.ends_with("; Path=/x; Max-Age=604800; Secure; SameSite=Lax"));
    let headers = cookies(&pair(&cookie));
    assert_eq!(
        sessions
            .signed_cookie_at(&headers, "note", at(NOW))
            .as_deref(),
        Some(text)
    );
}

#[test]
fn a_cookie_that_removes_stays_as_it_is() {
    let removed = sessions()
        .sign_at(Cookie::remove("a"), at(NOW))
        .expect("a cookie");
    assert_eq!(removed.header(), Cookie::remove("a").header());
}

#[test]
fn an_old_key_reads_until_it_is_removed() {
    let old = sessions();
    let token = started(&old, NOW);
    let both = Sessions::new(key(OTHER)).also_accept(key(KEY));
    assert_eq!(read(&both, &token, NOW), Some(ada()));
    let new = Sessions::new(key(OTHER));
    assert_eq!(read(&new, &token, NOW), None);
    // New cookies use the new key.
    let fresh = started(&both, NOW);
    assert_eq!(read(&new, &fresh, NOW), Some(ada()));
    assert_eq!(read(&old, &fresh, NOW), None);
}

#[test]
fn the_first_valid_cookie_counts() {
    let sessions = sessions();
    let grace = Login {
        user: "grace".to_owned(),
    };
    let first = started(&sessions, NOW);
    let second = pair(&sessions.start_at(&grace, at(NOW)).expect("a session"));
    let junk = format!("{SESSION}=junk");
    assert_eq!(
        read(&sessions, &format!("{junk}; {first}"), NOW),
        Some(ada())
    );
    assert_eq!(
        read(&sessions, &format!("{first}; {second}"), NOW),
        Some(ada())
    );
    let mut headers = cookies(&junk);
    headers.append(COOKIE, HeaderValue::from_str(&second).unwrap());
    assert_eq!(sessions.read_at(&headers, at(NOW)), Some(grace));
}

#[test]
fn an_expired_cookie_does_not_hide_a_later_one() {
    let sessions = sessions();
    let expired = started(&sessions, NOW - WEEK);
    let fresh = started(&sessions, NOW);
    assert_eq!(
        read(&sessions, &format!("{expired}; {fresh}"), NOW),
        Some(ada())
    );
    assert_eq!(read(&sessions, &format!("{expired}; {expired}"), NOW), None);

    let sign = |value: &str, now: u64| {
        let cookie = sessions.sign_at(Cookie::new("a", value), at(now));
        pair(&cookie.expect("a cookie"))
    };
    let (old, new) = (sign("old", NOW - WEEK), sign("new", NOW));
    let headers = cookies(&format!("{old}; {new}"));
    assert_eq!(
        sessions.signed_cookie_at(&headers, "a", at(NOW)).as_deref(),
        Some("new")
    );
    let headers = cookies(&format!("{old}; {old}"));
    assert_eq!(sessions.signed_cookie_at(&headers, "a", at(NOW)), None);
}

#[test]
fn a_session_of_another_type_does_not_hide_a_later_one() {
    let sessions = sessions();
    let number = pair(&sessions.start_at(&7_u32, at(NOW)).expect("a session"));
    let login = started(&sessions, NOW);
    assert_eq!(
        read(&sessions, &format!("{number}; {login}"), NOW),
        Some(ada())
    );
    assert_eq!(read(&sessions, &format!("{number}; {number}"), NOW), None);
}

#[test]
fn a_host_name_can_be_signed() {
    let sessions = sessions();
    let cookie = sessions
        .sign_at(Cookie::new("__Host-cart", "3"), at(NOW))
        .expect("a cookie");
    let header = cookie.header().expect("a valid cookie");
    assert!(header.contains("; Path=/; ") && header.contains("; Secure"));
    let headers = cookies(&pair(&cookie));
    assert_eq!(
        sessions
            .signed_cookie_at(&headers, "__Host-cart", at(NOW))
            .as_deref(),
        Some("3")
    );
}

#[test]
fn a_host_name_that_the_browser_drops_is_an_error() {
    for cookie in [
        Cookie::new("__Host-a", "1").not_secure(),
        Cookie::new("__Host-a", "1").path("/x"),
        // A browser reads the prefix in any case of letters.
        Cookie::new("__host-a", "1").path("/x"),
        Cookie::remove("__Host-a").not_secure(),
    ] {
        let result = sessions().sign_at(cookie, at(NOW));
        assert!(matches!(result, Err(SessionError::Cookie(_))), "{result:?}");
    }
    assert!(
        sessions()
            .sign_at(Cookie::remove("__Host-a"), at(NOW))
            .is_ok()
    );
    let other = Cookie::new("a", "1").not_secure().path("/x");
    assert!(sessions().sign_at(other, at(NOW)).is_ok());
}

#[test]
fn a_value_that_cannot_be_json_is_an_error() {
    struct Refused;
    impl Serialize for Refused {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("refused"))
        }
    }
    let error = sessions()
        .start_at(&Refused, at(NOW))
        .expect_err("no session");
    assert!(matches!(error, SessionError::Value(_)));
    assert!(error.to_string().contains("refused"));
}

#[test]
fn the_complete_cookie_has_at_most_4096_bytes() {
    let value = "a".repeat(2900);
    let length = |name: usize| {
        let sessions = sessions().name(&"n".repeat(name));
        sessions
            .start_at(&value, at(NOW))
            .map(|cookie| cookie.header().expect("a valid cookie").len())
    };
    let base = length(1).expect("it fits");
    let exact = 4096 - base + 1;
    assert_eq!(length(exact).ok(), Some(4096));
    assert!(matches!(length(exact + 1), Err(SessionError::TooLarge)));
    let big = "a".repeat(4096);
    let cookie = Cookie::new("a", &big);
    assert!(matches!(
        sessions().sign_at(cookie, at(NOW)),
        Err(SessionError::TooLarge)
    ));
}

#[test]
fn a_name_that_cannot_be_sent_is_an_error() {
    let sessions = sessions().name("a b");
    assert!(sessions.start_at(&ada(), at(NOW)).is_err());
    assert!(sessions_sign_bad_name().is_err());
}

fn sessions_sign_bad_name() -> Result<Cookie, SessionError> {
    sessions().sign_at(Cookie::new("a b", "1"), at(NOW))
}

#[test]
fn a_type_that_does_not_fit_reads_as_none() {
    let sessions = sessions();
    let cookie = sessions.start_at(&7_u32, at(NOW)).expect("a session");
    assert_eq!(read(&sessions, &pair(&cookie), NOW), None);
    let headers = cookies(&pair(&cookie));
    assert_eq!(sessions.read_at(&headers, at(NOW)), Some(7_u32));
}

#[test]
fn the_end_removes_the_cookie() {
    assert_eq!(
        sessions().end().header().as_deref(),
        Ok("__Host-session=; Path=/; Max-Age=0; \
            Expires=Thu, 01 Jan 1970 00:00:00 GMT; HttpOnly; Secure; SameSite=Lax")
    );
}

#[test]
fn the_name_and_plain_http() {
    let header = |sessions: Sessions| {
        let cookie = sessions.start_at(&ada(), at(NOW)).expect("a session");
        cookie.header().expect("a valid cookie")
    };
    assert!(header(sessions().name("admin")).starts_with("__Host-admin="));
    assert!(header(sessions().name("__Host-admin")).starts_with("__Host-admin="));
    let plain = header(sessions().not_secure());
    assert!(plain.starts_with("session="), "{plain}");
    assert!(!plain.contains("Secure"), "{plain}");
    assert!(plain.contains("; HttpOnly; SameSite=Lax"), "{plain}");
    for sessions in [
        sessions().name("__Host-a").not_secure(),
        sessions().not_secure().name("__Host-a"),
    ] {
        let end = sessions.end().header().expect("a valid cookie");
        assert!(end.starts_with("a=;") && !end.contains("Secure"), "{end}");
        let plain = header(sessions.clone());
        assert!(plain.starts_with("a="), "{plain}");
        let pair = plain.split(';').next().expect("a pair");
        assert_eq!(read(&sessions, pair, NOW), Some(ada()));
    }
}

#[test]
fn a_key_has_at_least_32_bytes() {
    let bytes = [7_u8; 33];
    for text in [
        STANDARD.encode(&bytes[..32]),
        STANDARD_NO_PAD.encode(&bytes[..32]),
        STANDARD.encode(bytes),
        format!("  {}\n", STANDARD.encode(bytes)),
    ] {
        assert!(SigningKey::from_base64(&text).is_ok(), "{text:?}");
    }
    for text in [
        String::new(),
        STANDARD.encode(&bytes[..31]),
        "not base64 at all, and long enough to be 32 bytes".to_owned(),
    ] {
        assert!(SigningKey::from_base64(&text).is_err(), "{text:?}");
    }
}

#[test]
fn an_error_of_a_key_names_the_variable_and_never_the_value() {
    let short = STANDARD.encode([7_u8; 16]);
    let broken = format!("{}!", STANDARD.encode([7_u8; 40]));
    for value in [&short, &broken] {
        let error = SigningKey::from_variable("APP_KEY", Some(OsString::from(value)))
            .expect_err("the key is refused");
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(text.contains("APP_KEY"), "{text}");
            assert!(!text.contains(&value[..8]), "{text}");
        }
        let error = SigningKey::from_base64(value).expect_err("refused");
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains(&value[..8]), "{text}");
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let value = OsString::from_vec(b"secretsecret\xff".to_vec());
        let error = SigningKey::from_variable("APP_KEY", Some(value)).expect_err("refused");
        assert!(!format!("{error} {error:?}").contains("secret"));
    }
    let error = SigningKey::from_env("WEAVE_TEST_NO_SUCH_KEY").expect_err("not set");
    assert!(error.to_string().contains("WEAVE_TEST_NO_SUCH_KEY"));
    let good = OsString::from(KEY);
    assert!(SigningKey::from_variable("APP_KEY", Some(good)).is_ok());
}

#[test]
fn debug_hides_the_keys() {
    let secrets = ["AAECAw", "ICEiIy", "0, 1, 2, 3", "32, 33, 34"];
    let sessions = sessions().also_accept(key(OTHER));
    for text in [
        format!("{:?}", key(KEY)),
        format!("{sessions:?}"),
        format!("{sessions:#?}"),
    ] {
        for secret in secrets {
            assert!(!text.contains(secret), "{text}");
        }
    }
}

#[test]
fn two_random_keys_differ() {
    let one = Sessions::new(SigningKey::random());
    let two = Sessions::new(SigningKey::random());
    let token = started(&one, NOW);
    assert_eq!(read(&one, &token, NOW), Some(ada()));
    assert_eq!(read(&two, &token, NOW), None);
}

/// The session in the hashes of a frame is not the signature of a cookie.
#[test]
fn the_session_of_a_frame_is_signed_for_its_own_purpose() {
    let login = sessions().start(&ada()).expect("a cookie");
    let in_frame = sessions().frame_value(&cookies(&pair(&login)));
    let value = serde_json::to_vec(&ada()).expect("JSON");
    let of = |purpose: &str| signature(&key(KEY), purpose, SESSION, "", &value);
    assert_eq!(in_frame, Some(of("frame")));
    assert_ne!(in_frame, Some(of("session")));
}
