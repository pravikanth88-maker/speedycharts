//! Calendar dates from Unix time, without a date library.

/// A calendar date (proleptic Gregorian).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u32, // 1..=12
    pub day: u32,   // 1..=31
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

impl Date {
    /// Date of a Unix timestamp (seconds) shifted by `offset_secs` (e.g. +19800 for IST).
    pub fn from_unix(secs: i64, offset_secs: i64) -> Self {
        civil_from_days((secs + offset_secs).div_euclid(86_400))
    }

    pub fn month_name(&self) -> &'static str {
        MONTHS[(self.month as usize - 1).min(11)]
    }

    /// e.g. "17 Dec 2026"
    pub fn long(&self) -> String {
        format!("{} {} {}", self.day, self.month_name(), self.year)
    }
}

/// Local time of day as "HH:MM".
pub fn hhmm(secs: i64, offset_secs: i64) -> String {
    let t = (secs + offset_secs).rem_euclid(86_400);
    format!("{:02}:{:02}", t / 3600, (t / 60) % 60)
}

/// Days since 1970-01-01 of a calendar date (Howard Hinnant's days_from_civil).
/// Months and days outside their range roll over (month 13 is January next year).
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let (mut y, mut m) = (year as i64, month as i64);
    y += (m - 1).div_euclid(12);
    m = (m - 1).rem_euclid(12) + 1;
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Howard Hinnant's days-from-civil inverse: days since 1970-01-01 → date.
pub fn civil_from_days(z: i64) -> Date {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    Date {
        year: (if m <= 2 { y + 1 } else { y }) as i32,
        month: m,
        day: d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(
            civil_from_days(0),
            Date {
                year: 1970,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            Date::from_unix(951_782_400, 0),
            Date {
                year: 2000,
                month: 2,
                day: 29
            }
        );
        assert_eq!(
            Date::from_unix(-86_400, 0),
            Date {
                year: 1969,
                month: 12,
                day: 31
            }
        );
        for days in [-800_000i64, -1, 0, 59, 10_957, 20_804, 800_000] {
            let d = civil_from_days(days);
            assert_eq!(days_from_civil(d.year, d.month, d.day), days);
        }
        assert_eq!(days_from_civil(2025, 13, 1), days_from_civil(2026, 1, 1));
        assert_eq!(hhmm(1_797_532_200 + 9 * 3600 + 15 * 60, 19_800), "09:15");
        // 2026-12-17 18:30 UTC is already 18 Dec in IST.
        assert_eq!(
            Date::from_unix(1_797_532_200, 19_800),
            Date {
                year: 2026,
                month: 12,
                day: 18
            }
        );
    }
}
