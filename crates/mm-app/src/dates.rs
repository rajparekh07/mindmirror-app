//! When notes were edited, as Notes shows it: the list grouped by how long ago (Today, Yesterday,
//! Previous 7 Days, Previous 30 Days, then each earlier month of this year, then each earlier
//! year), and the date and time at the top of the open note ("23 December 2026 at 11:52").
//!
//! Days are the local calendar's, in the [`Clock`]'s time zone. The date line follows the
//! system's way of writing dates ([`DateStyle`]): day or month first, and a 12- or 24-hour
//! clock, as macOS's Language & Region settings say. Month names stay English, as the rest of
//! the window is. No Rune here.

use std::time::SystemTime;

use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// What "now" is, and the time zone that days are counted in.
#[derive(Clone, Debug)]
pub struct Clock {
    now: ZonedDateTime,
    /// Headless renders and tests: the time never moves, so the pictures don't change by day.
    fixed: bool,
    /// How the date line is written.
    style: DateStyle,
}

/// How dates and times are written: "23 December 2026 at 11:52" (day first, 24-hour),
/// "December 23, 2026 at 11:52 AM" (month first, 12-hour), or the other two mixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateStyle {
    pub month_first: bool,
    pub h24: bool,
}

impl Default for DateStyle {
    /// Day first and a 24-hour clock: how most of the world writes them, and what headless
    /// renders use.
    fn default() -> Self {
        DateStyle {
            month_first: false,
            h24: true,
        }
    }
}

/// Regions whose dates put the month first.
const MONTH_FIRST: &[&str] = &[
    "US", "PH", "FM", "MH", "PW", "AS", "GU", "MP", "PR", "UM", "VI",
];
/// Regions whose clocks are 12-hour by default.
const TWELVE_HOUR: &[&str] = &[
    "US", "CA", "AU", "NZ", "IN", "PH", "PK", "BD", "EG", "SA", "JO", "MY", "CO", "SV", "HN", "NI",
    "AS", "GU", "MP", "PR", "UM", "VI", "FM", "MH", "PW", "KR", "TW", "HK", "MO",
    // Latin America as a whole ("es_419"), written as a three-digit area code.
    "419",
];

impl DateStyle {
    /// The style for `locale` ("en_US", "en-GB", "et_EE.UTF-8", "en_US@rg=gbzzzz",
    /// "en-US-u-hc-h23"), with the 12/24-hour choice made in settings (`force_24h`) winning over
    /// the locale's own. A locale with no region gets the default.
    ///
    /// The region is the first two-letter (or three-digit, as in "es-419") piece after the
    /// language, before any extension
    /// (`-u-…`, `-x-…`), or the `rg` keyword when there is one. An hour-cycle keyword (`-u-hc-h23`,
    /// `@hours=h12`) picks the clock over the region's own.
    pub fn for_locale(locale: &str, force_24h: Option<bool>) -> DateStyle {
        let (base, icu) = locale.split_once('@').unwrap_or((locale, ""));
        let base = base.split('.').next().unwrap_or(base);
        let mut parts = base.split(['_', '-']);
        let lang = parts.next().unwrap_or_default().to_ascii_lowercase();
        // Subtags up to the first extension, and the Unicode extension's keywords after it.
        let mut region = None;
        let mut keywords: Vec<(String, String)> = Vec::new();
        let mut in_u = None::<bool>;
        let mut key: Option<String> = None;
        for p in parts {
            // Everything after `-x-` is private use, even what looks like another extension.
            if p.eq_ignore_ascii_case("x") {
                break;
            }
            if p.len() == 1 {
                in_u = Some(p.eq_ignore_ascii_case("u"));
                key = None;
                continue;
            }
            match in_u {
                None => {
                    let letters = p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic());
                    let area = p.len() == 3 && p.chars().all(|c| c.is_ascii_digit());
                    if region.is_none() && (letters || area) {
                        region = Some(p.to_ascii_uppercase());
                    }
                }
                Some(true) if p.len() == 2 => key = Some(p.to_ascii_lowercase()),
                Some(true) => {
                    if let Some(k) = key.take() {
                        keywords.push((k, p.to_ascii_lowercase()));
                    }
                }
                Some(false) => {} // another extension: nothing of ours
            }
        }
        // ICU's keywords: en_US@rg=gbzzzz;hours=h23.
        for kv in icu.split(';') {
            if let Some((k, v)) = kv.split_once('=') {
                let k = match k.trim().to_ascii_lowercase().as_str() {
                    "hours" => "hc".to_owned(),
                    other => other.to_owned(),
                };
                keywords.push((k, v.trim().to_ascii_lowercase()));
            }
        }
        let keyword = |k: &str| {
            keywords
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        // macOS's "Region" set apart from the language: en_US@rg=gbzzzz is English, written as in
        // Great Britain.
        if let Some(rg) = keyword("rg")
            .filter(|rg| rg.len() >= 2 && rg.is_char_boundary(2))
            .filter(|rg| rg[..2].chars().all(|c| c.is_ascii_alphabetic()))
        {
            region = Some(rg[..2].to_ascii_uppercase());
        }
        let hour_cycle = match keyword("hc") {
            Some("h11" | "h12") => Some(false),
            Some("h23" | "h24") => Some(true),
            _ => None,
        };
        let h24 = |region_default: bool| force_24h.or(hour_cycle).unwrap_or(region_default);
        let Some(region) = region else {
            return DateStyle {
                h24: h24(true),
                ..DateStyle::default()
            };
        };
        let r = region.as_str();
        // Canada writes long dates month first in English ("December 23, 2026"); French Canada
        // writes the day first and uses a 24-hour clock.
        let french_canada = r == "CA" && lang == "fr";
        let english_canada = r == "CA" && !french_canada;
        DateStyle {
            month_first: MONTH_FIRST.contains(&r) || english_canada,
            h24: h24(!TWELVE_HOUR.contains(&r) || french_canada),
        }
    }

    /// The system's style, read once per run. On macOS that's the Language & Region settings
    /// (the locale and the "24-hour time" switch); elsewhere the locale in the environment.
    pub fn system() -> DateStyle {
        static STYLE: std::sync::OnceLock<DateStyle> = std::sync::OnceLock::new();
        *STYLE.get_or_init(read_system)
    }

    /// `at` as the line at the top of a note.
    fn line(self, at: &ZonedDateTime) -> String {
        let date = if self.month_first {
            "%B %-d, %Y"
        } else {
            "%-d %B %Y"
        };
        let time = if self.h24 { "%H:%M" } else { "%-I:%M %p" };
        at.strftime(&format!("{date} at {time}")).to_string()
    }
}

fn read_system() -> DateStyle {
    if cfg!(target_os = "macos") {
        read_mac()
    } else {
        read_env()
    }
}

/// macOS: the global defaults Language & Region writes. `defaults` ships with every Mac. Built
/// on every platform, so the checks here cover it, but only called on a Mac.
fn read_mac() -> DateStyle {
    let read = |key: &str| -> Option<String> {
        let out = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", key])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let on = |key: &str| read(key).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let force = if on("AppleICUForce24HourTime") {
        Some(true)
    } else if on("AppleICUForce12HourTime") {
        Some(false)
    } else {
        None
    };
    let locale = read("AppleLocale").unwrap_or_default();
    DateStyle::for_locale(&locale, force)
}

/// Elsewhere: the locale in the environment.
fn read_env() -> DateStyle {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .unwrap_or_default();
    DateStyle::for_locale(&locale, None)
}

impl Clock {
    /// The real time, in the system's time zone.
    pub fn live() -> Clock {
        Clock {
            now: ZonedDateTime::now(),
            fixed: false,
            style: DateStyle::system(),
        }
    }

    /// A clock stopped at `now`.
    pub fn fixed(now: ZonedDateTime) -> Clock {
        Clock {
            now,
            fixed: true,
            style: DateStyle::default(),
        }
    }

    /// The clock headless renders use: 23 December 2026, 11:52 UTC.
    pub fn scene() -> Clock {
        let now = jiff::Timestamp::from_second(1_798_026_720)
            .map(|t| ZonedDateTime::new(t, TimeZone::UTC))
            .unwrap_or_else(|_| ZonedDateTime::now());
        Clock::fixed(now)
    }

    /// The same clock, writing dates in `style`.
    #[cfg(test)]
    pub fn styled(mut self, style: DateStyle) -> Clock {
        self.style = style;
        self
    }

    pub fn is_fixed(&self) -> bool {
        self.fixed
    }

    /// Now, as a system time.
    pub fn wall(&self) -> SystemTime {
        if self.fixed {
            SystemTime::try_from(&self.now).unwrap_or_else(|_| SystemTime::now())
        } else {
            SystemTime::now()
        }
    }

    fn zoned(&self, t: SystemTime) -> Option<ZonedDateTime> {
        let ts = jiff::Timestamp::try_from(t).ok()?;
        Some(ZonedDateTime::new(ts, self.now.time_zone().clone()))
    }

    /// The list group a note edited at `t` goes under.
    pub fn group(&self, t: SystemTime) -> Group {
        let Some(at) = self.zoned(t) else {
            return Group::Today;
        };
        group_of(self.now.date(), at.date())
    }

    /// The line at the top of a note edited at `t`: "23 December 2026 at 11:52".
    pub fn edited_line(&self, t: SystemTime) -> String {
        match self.zoned(t) {
            Some(at) => self.style.line(&at),
            None => String::new(),
        }
    }
}

/// A heading in the notes list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Today,
    Yesterday,
    /// 2 to 7 days ago.
    Week,
    /// 8 to 30 days ago.
    Month,
    /// Earlier this year: the month's number, 1 to 12.
    InMonth(i8),
    /// An earlier year.
    InYear(i16),
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl Group {
    /// The heading's text.
    pub fn label(self) -> String {
        match self {
            Group::Today => "Today".into(),
            Group::Yesterday => "Yesterday".into(),
            Group::Week => "Previous 7 Days".into(),
            Group::Month => "Previous 30 Days".into(),
            Group::InMonth(m) => MONTHS
                .get(usize::try_from(m - 1).unwrap_or(0))
                .copied()
                .unwrap_or("Earlier")
                .into(),
            Group::InYear(y) => y.to_string(),
        }
    }

    /// The heading's key in the list, `group-<...>`.
    pub fn key(self) -> String {
        match self {
            Group::Today => "group-today".into(),
            Group::Yesterday => "group-yesterday".into(),
            Group::Week => "group-week".into(),
            Group::Month => "group-month".into(),
            Group::InMonth(m) => format!("group-month-{m}"),
            Group::InYear(y) => format!("group-year-{y}"),
        }
    }
}

/// The group for a note edited on `day`, seen on `today`. A day after today (a clock that was
/// wrong, a file from another time zone) counts as today.
fn group_of(today: Date, day: Date) -> Group {
    let days = today.duration_since(day).as_secs() / 86_400;
    match days {
        ..=0 => Group::Today,
        1 => Group::Yesterday,
        2..=7 => Group::Week,
        8..=30 => Group::Month,
        _ if day.year() == today.year() => Group::InMonth(day.month()),
        _ => Group::InYear(day.year()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn clock_at(y: i16, m: i8, d: i8, h: i8, min: i8) -> Clock {
        let now = date(y, m, d)
            .at(h, min, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .expect("a real time");
        Clock::fixed(now)
    }

    fn at(y: i16, m: i8, d: i8, h: i8, min: i8) -> SystemTime {
        let z = date(y, m, d)
            .at(h, min, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .expect("a real time");
        SystemTime::try_from(z).expect("in range")
    }

    #[test]
    fn notes_fall_into_notes_groups() {
        let c = clock_at(2026, 12, 23, 11, 52);
        assert_eq!(c.group(at(2026, 12, 23, 0, 1)), Group::Today);
        assert_eq!(c.group(at(2026, 12, 22, 23, 59)), Group::Yesterday);
        assert_eq!(c.group(at(2026, 12, 21, 9, 0)), Group::Week);
        assert_eq!(c.group(at(2026, 12, 16, 9, 0)), Group::Week);
        assert_eq!(c.group(at(2026, 12, 15, 9, 0)), Group::Month);
        assert_eq!(c.group(at(2026, 11, 23, 9, 0)), Group::Month);
        assert_eq!(c.group(at(2026, 11, 22, 9, 0)), Group::InMonth(11));
        assert_eq!(c.group(at(2026, 1, 2, 9, 0)), Group::InMonth(1));
        assert_eq!(c.group(at(2025, 12, 31, 9, 0)), Group::InYear(2025));
        assert_eq!(c.group(at(2023, 5, 5, 16, 41)), Group::InYear(2023));
    }

    #[test]
    fn early_january_counts_back_into_last_year_by_days_first() {
        let c = clock_at(2027, 1, 3, 8, 0);
        assert_eq!(c.group(at(2027, 1, 2, 8, 0)), Group::Yesterday);
        assert_eq!(c.group(at(2026, 12, 30, 8, 0)), Group::Week);
        assert_eq!(c.group(at(2026, 12, 10, 8, 0)), Group::Month);
        assert_eq!(c.group(at(2026, 11, 1, 8, 0)), Group::InYear(2026));
    }

    #[test]
    fn a_time_after_now_counts_as_today() {
        let c = clock_at(2026, 12, 23, 11, 52);
        assert_eq!(c.group(at(2027, 3, 1, 9, 0)), Group::Today);
    }

    #[test]
    fn days_follow_the_clocks_time_zone() {
        // 23:30 UTC on the 22nd is already the 23rd in Helsinki (UTC+2).
        let Ok(helsinki) = TimeZone::get("Europe/Helsinki") else {
            // No tz database on this machine: nothing to check.
            return;
        };
        let now = date(2026, 12, 23)
            .at(9, 0, 0, 0)
            .to_zoned_datetime(helsinki)
            .expect("a real time");
        let c = Clock::fixed(now);
        assert_eq!(c.group(at(2026, 12, 22, 23, 30)), Group::Today);
        assert_eq!(
            c.edited_line(at(2026, 12, 22, 23, 30)),
            "23 December 2026 at 01:30"
        );
    }

    #[test]
    fn the_edited_line_reads_as_notes_writes_it() {
        let c = clock_at(2026, 12, 23, 11, 52);
        assert_eq!(c.edited_line(at(2023, 5, 5, 16, 41)), "5 May 2023 at 16:41");
    }

    #[test]
    fn labels_and_keys() {
        assert_eq!(Group::Week.label(), "Previous 7 Days");
        assert_eq!(Group::Month.label(), "Previous 30 Days");
        assert_eq!(Group::InMonth(11).label(), "November");
        assert_eq!(Group::InYear(2023).label(), "2023");
        assert_eq!(Group::InMonth(11).key(), "group-month-11");
        assert_eq!(Group::Today.key(), "group-today");
    }

    #[test]
    fn the_date_line_follows_the_locale_and_the_clock_setting() {
        let c = Clock::scene();
        let line = |locale: &str, force: Option<bool>| {
            c.clone()
                .styled(DateStyle::for_locale(locale, force))
                .edited_line(c.wall())
        };
        assert_eq!(line("en_GB", None), "23 December 2026 at 11:52");
        assert_eq!(line("et_EE.UTF-8", None), "23 December 2026 at 11:52");
        assert_eq!(line("en_US", None), "December 23, 2026 at 11:52 AM");
        assert_eq!(line("en-US", Some(true)), "December 23, 2026 at 11:52");
        assert_eq!(line("en_GB", Some(false)), "23 December 2026 at 11:52 AM");
        assert_eq!(line("en_AU", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("fr_CA", None), "23 December 2026 at 11:52");
        // English Canada: month first, 12-hour.
        assert_eq!(line("en_CA", None), "December 23, 2026 at 11:52 AM");
        assert_eq!(
            line("en_US@rg=cazzzz", None),
            "December 23, 2026 at 11:52 AM"
        );
        assert_eq!(line("fr_FR@rg=cazzzz", None), "23 December 2026 at 11:52");
        // Korea and Taiwan: 12-hour, day first in this English line.
        assert_eq!(line("ko_KR", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("zh-Hant_TW", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("ko_KR", Some(true)), "23 December 2026 at 11:52");
        // Hong Kong: 12-hour, in Chinese and in English.
        assert_eq!(line("zh_Hant_HK", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("en_HK", None), "23 December 2026 at 11:52 AM");
        // Macau too.
        assert_eq!(line("zh_Hant_MO", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("pt-MO", None), "23 December 2026 at 11:52 AM");
        // Latin America as a whole: day first, 12-hour.
        assert_eq!(line("es-419", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("es_419.UTF-8", None), "23 December 2026 at 11:52 AM");
        // Other area codes name no country: the default.
        assert_eq!(line("en-001", None), "23 December 2026 at 11:52");
        // Private use stays private, even when it looks like another extension.
        assert_eq!(line("en-x-u-rg-uszzzz", None), "23 December 2026 at 11:52");
        assert_eq!(
            line("en-GB-x-foo-u-hc-h12", None),
            "23 December 2026 at 11:52"
        );
        // Extensions: the region comes before them, never from inside them.
        assert_eq!(line("en-u-ca-gregory", None), "23 December 2026 at 11:52");
        assert_eq!(
            line("en-GB-u-ca-gregory", None),
            "23 December 2026 at 11:52"
        );
        assert_eq!(line("en-x-us", None), "23 December 2026 at 11:52");
        assert_eq!(
            line("en-u-rg-uszzzz", None),
            "December 23, 2026 at 11:52 AM"
        );
        // An hour cycle in the locale beats the region's, and the Mac's switch beats both.
        assert_eq!(line("en-US-u-hc-h23", None), "December 23, 2026 at 11:52");
        assert_eq!(line("en-GB-u-hc-h12", None), "23 December 2026 at 11:52 AM");
        assert_eq!(line("en_US@hours=h23", None), "December 23, 2026 at 11:52");
        assert_eq!(
            line("en_GB@rg=uszzzz;hours=h23", None),
            "December 23, 2026 at 11:52"
        );
        assert_eq!(
            line("en-US-u-hc-h23", Some(false)),
            "December 23, 2026 at 11:52 AM"
        );
        assert_eq!(line("en-u-hc-h99", None), "23 December 2026 at 11:52");
        // macOS's Region apart from the language.
        assert_eq!(line("en_US@rg=gbzzzz", None), "23 December 2026 at 11:52");
        assert_eq!(
            line("en_GB@rg=uszzzz", None),
            "December 23, 2026 at 11:52 AM"
        );
        // No region: day first and 24-hour, unless the setting says 12.
        assert_eq!(line("", None), "23 December 2026 at 11:52");
        assert_eq!(line("C", Some(false)), "23 December 2026 at 11:52 AM");
        assert_eq!(line("@rg=é", None), "23 December 2026 at 11:52");
    }

    #[test]
    fn afternoon_in_twelve_hours_has_no_leading_zero() {
        let c = Clock::scene();
        let later = c.wall() + std::time::Duration::from_secs(2 * 3600 + 8 * 60);
        let us = c.styled(DateStyle::for_locale("en_US", None));
        assert_eq!(us.edited_line(later), "December 23, 2026 at 2:00 PM");
    }

    #[test]
    fn the_scene_clock_is_fixed_on_the_23rd() {
        let c = Clock::scene();
        assert!(c.is_fixed());
        assert_eq!(c.edited_line(c.wall()), "23 December 2026 at 11:52");
    }
}
