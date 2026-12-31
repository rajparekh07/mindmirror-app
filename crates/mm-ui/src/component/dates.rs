//! Checks that a string is a date, a time or a date and time, for DateTimeInput's bounds.

use crate::error::Cx;
use crate::read::Obj;
use crate::value::{DynString, dyn_string};

pub(super) fn date_bound(cx: &mut Cx, o: &mut Obj, key: &'static str) -> Option<DynString> {
    let v = o.get(key)?;
    let at = o.at(key);
    let d = dyn_string(cx, &at, key, v)?;
    if let DynString::Literal(s) = &d
        && !(is_date(s) || is_time(s) || is_date_time(s))
    {
        cx.invalid(
            at,
            format!(
                "\"{key}\" must be a date (2026-12-22), a time (14:30) or a date and time (2026-12-22T14:30:00Z); got \"{s}\"."
            ),
        );
        return None;
    }
    Some(d)
}

fn digits(s: &str, n: usize) -> Option<u32> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// `YYYY-MM-DD`.
pub(crate) fn is_date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return false;
    };
    digits(y, 4).is_some()
        && matches!(digits(m, 2), Some(1..=12))
        && matches!(digits(d, 2), Some(1..=31))
}

/// `HH:MM`, `HH:MM:SS`, optional fraction, optional `Z` or `+HH:MM`.
pub(crate) fn is_time(s: &str) -> bool {
    let (clock, zone) = if let Some(c) = s.strip_suffix(['Z', 'z']) {
        (c, None)
    } else if let Some(i) = s.rfind(['+', '-']) {
        (&s[..i], Some(&s[i + 1..]))
    } else {
        (s, None)
    };
    if let Some(z) = zone {
        let zp: Vec<&str> = z.split(':').collect();
        let [zh, zm] = zp.as_slice() else {
            return false;
        };
        if !matches!(digits(zh, 2), Some(0..=23)) || !matches!(digits(zm, 2), Some(0..=59)) {
            return false;
        }
    }
    let (clock, frac) = match clock.split_once('.') {
        Some((c, f)) => (c, Some(f)),
        None => (clock, None),
    };
    if let Some(f) = frac
        && (f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let parts: Vec<&str> = clock.split(':').collect();
    match parts.as_slice() {
        [h, m] => matches!(digits(h, 2), Some(0..=23)) && matches!(digits(m, 2), Some(0..=59)),
        [h, m, sec] => {
            matches!(digits(h, 2), Some(0..=23))
                && matches!(digits(m, 2), Some(0..=59))
                && matches!(digits(sec, 2), Some(0..=60))
        }
        _ => false,
    }
}

pub(crate) fn is_date_time(s: &str) -> bool {
    match s.split_once(['T', 't', ' ']) {
        Some((d, t)) => is_date(d) && is_time(t),
        None => false,
    }
}
