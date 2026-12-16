//! Shared UTC civil-date math (Howard Hinnant's algorithms).
//!
//! Used by audit timestamp rendering and by memory time-bound parsing. The
//! module is crate-private: it is an implementation detail, not a public API.

/// Days since 1970-01-01 for a civil date. `month` is 1-12 and `day` is 1-31;
/// callers validate the calendar before calling this.
#[allow(dead_code)]
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = i64::from(month) + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
