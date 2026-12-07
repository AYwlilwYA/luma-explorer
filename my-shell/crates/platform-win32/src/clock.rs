//! Zero-polling minute-boundary clock alignment helpers.

/// Computes exact milliseconds remaining until the next `:00.000` minute boundary.
/// Guarantees a minimum floor of 50ms to prevent tight timer re-arm loops right on the boundary.
#[inline]
pub const fn ms_until_next_minute(second: u16, millisecond: u16) -> u32 {
    let sec = if second >= 60 { 59 } else { second } as u32;
    let ms = if millisecond >= 1000 { 999 } else { millisecond } as u32;
    let elapsed_ms = sec * 1000 + ms;
    let remaining = 60_000u32.saturating_sub(elapsed_ms);
    if remaining < 50 { 50 } else { remaining }
}

/// Formats `(hour, minute)` as `HH:MM`.
pub fn format_hhmm(hour: u8, minute: u8) -> String {
    format!("{:02}:{:02}", hour % 24, minute % 60)
}


/// Pure Gregorian calendar grid for the Stage F Topbar Clock Popover (zero external crates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarMonthGrid {
    pub year: i32,
    pub month: u32,
    pub today: u32,
    /// Monday = 0 .. Sunday = 6
    pub today_weekday_mon0: u32,
    /// Monday = 0 .. Sunday = 6 for day 1 of this month
    pub first_weekday_mon0: u32,
    pub days_in_month: u32,
    pub header_text: String,
}

pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

pub const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Sakamoto's algorithm returning Monday = 0 .. Sunday = 6.
pub const fn weekday_mon0(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let m = if month < 1 { 1 } else if month > 12 { 12 } else { month };
    let y = if m < 3 { year - 1 } else { year };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + day as i32).rem_euclid(7) as u32;
    (sun0 + 6) % 7
}

pub fn weekday_zh_label(mon0: u32) -> &'static str {
    match mon0 % 7 {
        0 => "周一",
        1 => "周二",
        2 => "周三",
        3 => "周四",
        4 => "周五",
        5 => "周六",
        _ => "周日",
    }
}

pub fn build_calendar_month_grid(year: i32, month: u32, day: u32) -> CalendarMonthGrid {
    let m = month.clamp(1, 12);
    let dim = days_in_month(year, m);
    let d = day.clamp(1, dim);
    let wd = weekday_mon0(year, m, d);
    let first_wd = weekday_mon0(year, m, 1);
    CalendarMonthGrid {
        year,
        month: m,
        today: d,
        today_weekday_mon0: wd,
        first_weekday_mon0: first_wd,
        days_in_month: dim,
        header_text: format!("{year}年{m}月{d}日 · {}", weekday_zh_label(wd)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minute_alignment_exact_math() {
        assert_eq!(ms_until_next_minute(0, 0), 60_000);
        assert_eq!(ms_until_next_minute(30, 500), 29_500);
        assert_eq!(ms_until_next_minute(59, 980), 50);
        assert_eq!(format_hhmm(9, 5), "09:05");
        assert_eq!(format_hhmm(18, 42), "18:42");
    }

    #[test]
    fn calendar_grid_and_leap_year_math() {
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2026));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        // 2026-11-30 is Monday (0)
        let g = build_calendar_month_grid(2026, 11, 30);
        assert_eq!(g.days_in_month, 30);
        assert_eq!(g.today_weekday_mon0, 0);
        assert_eq!(g.first_weekday_mon0, 6); // 2026-11-01 is Sunday (6)
        assert_eq!(g.header_text, "2026年11月30日 · 周一");
    }
}
