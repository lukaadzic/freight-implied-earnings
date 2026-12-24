//! Calendar dates as days since 1970-01-01, the only date math the pipeline needs.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(pub i32);

impl Date {
    pub fn from_ymd(y: i32, m: u32, d: u32) -> Date {
        // days_from_civil, Howard Hinnant
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as i32;
        Date(era * 146_097 + doe - 719_468)
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (yoe + era * 400 + i32::from(m <= 2), m, d)
    }

    /// `YYYY-MM-DD`, optionally followed by a time that is ignored.
    pub fn parse(s: &str) -> Option<Date> {
        let s = s.get(..10)?;
        let mut it = s.split('-');
        let y = it.next()?.parse().ok()?;
        let m = it.next()?.parse().ok()?;
        let d = it.next()?.parse().ok()?;
        ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| Date::from_ymd(y, m, d))
    }

    /// The date of a unix timestamp in seconds, after adding `offset` seconds.
    pub fn from_unix(seconds: i64, offset: i64) -> Date {
        Date((seconds + offset).div_euclid(86_400) as i32)
    }

    pub fn is_weekday(self) -> bool {
        (self.0 + 3).rem_euclid(7) < 5 // 1970-01-01 was a Thursday
    }

    /// pandas `date - BDay(n)`: n weekdays back, a weekend date counting its Friday as the first.
    pub fn minus_weekdays(self, n: u32) -> Date {
        let mut d = self;
        for _ in 0..n {
            d.0 -= 1;
            while !d.is_weekday() {
                d.0 -= 1;
            }
        }
        d
    }

    /// (year, quarter 1..=4), pandas `to_period("Q")`.
    pub fn quarter(self) -> (i32, u32) {
        let (y, m, _) = self.ymd();
        (y, (m - 1) / 3 + 1)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_weekdays() {
        let d = Date::parse("2024-02-29").unwrap();
        assert_eq!(d.to_string(), "2024-02-29");
        assert_eq!(Date::from_ymd(1970, 1, 1), Date(0));
        let sat = Date::parse("2024-01-06").unwrap();
        assert!(!sat.is_weekday());
        assert_eq!(sat.minus_weekdays(1).to_string(), "2024-01-05");
        assert_eq!(sat.minus_weekdays(2).to_string(), "2024-01-04");
        let mon = Date::parse("2024-01-08").unwrap();
        assert_eq!(mon.minus_weekdays(1).to_string(), "2024-01-05");
        assert_eq!(Date::parse("2023-11-15").unwrap().quarter(), (2023, 4));
    }
}
