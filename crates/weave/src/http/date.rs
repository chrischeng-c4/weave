//! The header `Retry-After`: seconds or a date.

use std::time::Duration;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The time to wait. `now` is the time since 1970.
pub(super) fn retry_after(value: &str, now: Duration) -> Option<Duration> {
    let value = value.trim();
    let seconds = number(value).or_else(|| {
        let date = date(value)?;
        Some(date.saturating_sub(now.as_secs()))
    })?;
    Some(Duration::from_secs(seconds))
}

/// Only digits: `parse` also takes a `+`.
fn number(text: &str) -> Option<u64> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// The seconds since 1970 of a date such as `Sun, 06 Nov 1994 08:49:37 GMT`,
/// the only form that a server may send (RFC 9110, 5.6.7). The name of the day
/// is not checked.
fn date(text: &str) -> Option<u64> {
    let (_, text) = text.split_once(", ")?;
    let mut parts = text.split(' ');
    let day = number(parts.next()?)?;
    let name = parts.next()?;
    let month = MONTHS.iter().position(|month| *month == name)?;
    let year = number(parts.next()?).filter(|year| (1970..=9999).contains(year))?;
    let mut time = parts.next()?.split(':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let ends = time.next().is_none() && parts.next() == Some("GMT") && parts.next().is_none();
    // 60 is a leap second.
    let in_range = hour < 24 && minute < 60 && second <= 60;
    if !ends || !in_range || day == 0 || day > days_of(year, month) {
        return None;
    }
    let years: u64 = (1970..year)
        .map(|year| 365 + u64::from(is_leap(year)))
        .sum();
    let months: u64 = (0..month).map(|month| days_of(year, month)).sum();
    let days = years + months + day - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60 + second)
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
