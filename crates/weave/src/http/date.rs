//! The header `Retry-After`: seconds or a date.

use std::time::Duration;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The time to wait. `now` is the time since 1970.
pub(super) fn retry_after(value: &str, now: Duration) -> Option<Duration> {
    let value = value.trim();
    let seconds = number(value).or_else(|| {
        let date = date(value, now)?;
        Some(date.saturating_sub(now.as_secs()))
    })?;
    Some(Duration::from_secs(seconds))
}

/// Only digits: `parse` also takes a `+`.
fn number(text: &str) -> Option<u64> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// The seconds since 1970 of a date (RFC 9110, 5.6.7). A server sends
/// `Sun, 06 Nov 1994 08:49:37 GMT`. An old one can send
/// `Sunday, 06-Nov-94 08:49:37 GMT` or `Sun Nov  6 08:49:37 1994`. The name of
/// the day is not checked.
fn date(text: &str, now: Duration) -> Option<u64> {
    let (day, name, year, time) = if let Some((_, text)) = text.split_once(", ") {
        let (date, time) = text.strip_suffix(" GMT")?.rsplit_once(' ')?;
        let is_old = date.contains('-');
        let parts: Vec<_> = date.split(if is_old { '-' } else { ' ' }).collect();
        let [day, name, year] = parts[..] else {
            return None;
        };
        let year = number(year)?;
        let year = if is_old { full_year(year, now)? } else { year };
        (day, name, year, time)
    } else {
        let parts: Vec<_> = text.split_ascii_whitespace().collect();
        let [_, name, day, time, year] = parts[..] else {
            return None;
        };
        (day, name, number(year)?, time)
    };
    let day = number(day)?;
    let month = MONTHS.iter().position(|month| *month == name)?;
    let mut time = time.split(':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    if time.next().is_some() || !(1970..=9999).contains(&year) {
        return None;
    }
    // 60 is a leap second.
    let in_range = hour < 24 && minute < 60 && second <= 60;
    if !in_range || day == 0 || day > days_of(year, month) {
        return None;
    }
    let years: u64 = (1970..year)
        .map(|year| 365 + u64::from(is_leap(year)))
        .sum();
    let months: u64 = (0..month).map(|month| days_of(year, month)).sum();
    let days = years + months + day - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

/// The year of two digits: more than 50 years ahead means the past.
fn full_year(year: u64, now: Duration) -> Option<u64> {
    if year >= 100 {
        return None;
    }
    // The mean year of the calendar. Near a new year it can be one off.
    let this = 1970 + now.as_secs() / 31_556_952;
    let full = this / 100 * 100 + year;
    Some(if full > this + 50 { full - 100 } else { full })
}

fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

/// `month` counts from 0.
fn days_of(year: u64, month: usize) -> u64 {
    match month {
        1 => 28 + u64::from(is_leap(year)),
        3 | 5 | 8 | 10 => 30,
        _ => 31,
    }
}
