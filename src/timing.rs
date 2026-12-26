//! Exact signed media times. Use floats only at the GUI and mpv boundaries.

use std::{cmp::Ordering, fmt, str::FromStr};

/// Reduced signed rational with a positive denominator. Canonical form makes
/// derived equality and hashing agree with exact numerical equality.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Time(i64, i64);

/// Display elapsed hundredths without wrapping long timelines at 24 hours.
pub fn elapsed(hundredths: u64) -> String {
    let seconds = hundredths / 100;
    let minutes = seconds / 60;
    let prefix = if minutes < 60 {
        minutes.to_string()
    } else {
        format!("{}:{:02}", minutes / 60, minutes % 60)
    };
    format!("{prefix}:{:02}.{:02}", seconds % 60, hundredths % 100)
}

#[test]
fn elapsed_rollovers() {
    for (ticks, label) in [
        (0, "0:00.00"),
        (5999, "0:59.99"),
        (6000, "1:00.00"),
        (359999, "59:59.99"),
        (360000, "1:00:00.00"),
        (36000001, "100:00:00.01"),
    ] {
        assert_eq!(elapsed(ticks), label);
    }
}

impl Default for Time {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Time {
    pub const ZERO: Self = Self(0, 1);
    pub const ONE: Self = Self(1, 1);

    /// Constructs a rational, rejecting nonpositive denominators and overflow.
    pub fn new(num: i64, den: i64) -> Option<Self> {
        Self::reduced(num.into(), den.into())
    }

    pub fn integer(num: i64) -> Self {
        Self(num, 1)
    }

    // Reduce in wide precision before narrowing; an intermediate product may
    // exceed i64 even when its reduced result is representable.
    fn reduced(num: i128, den: i128) -> Option<Self> {
        if den <= 0 {
            return None;
        }
        let (mut a, mut b) = (num.unsigned_abs(), den as u128);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let gcd = a as i128;
        Some(Self(
            (num / gcd).try_into().ok()?,
            (den / gcd).try_into().ok()?,
        ))
    }

    /// Adds two rationals exactly, returning None on representational overflow.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        let (a, b, c, d) = (
            self.0 as i128,
            self.1 as i128,
            other.0 as i128,
            other.1 as i128,
        );
        Self::reduced((a * d).checked_add(c * b)?, b * d)
    }

    /// Subtracts exactly, returning None on representational overflow.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        let (a, b, c, d) = (
            self.0 as i128,
            self.1 as i128,
            other.0 as i128,
            other.1 as i128,
        );
        Self::reduced((a * d).checked_sub(c * b)?, b * d)
    }

    /// Multiplies exactly, reducing before the final range check.
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        Self::reduced(
            self.0 as i128 * other.0 as i128,
            self.1 as i128 * other.1 as i128,
        )
    }

    /// Divides exactly within the positive-denominator representation.
    /// Zero or negative divisors are rejected by the denominator check.
    pub fn checked_div(self, other: Self) -> Option<Self> {
        Self::reduced(
            self.0 as i128 * other.1 as i128,
            self.1 as i128 * other.0 as i128,
        )
    }

    /// Rounds to the nearest integer, with exact half ties away from zero.
    pub fn round(self) -> i64 {
        ((self.0 as i128 + (self.0.signum() as i128 * self.1 as i128) / 2) / self.1 as i128) as i64
    }

    /// Returns the integer only if no fractional part would be lost.
    pub fn whole(self) -> Option<i64> {
        (self.1 == 1).then_some(self.0)
    }
    /// Returns the canonical numerator and positive denominator.
    pub fn parts(self) -> (i64, i64) {
        (self.0, self.1)
    }

    /// Quantizes seconds to integer ticks at the requested clock frequency.
    pub fn scaled(self, ticks_per_second: i64) -> Option<i64> {
        self.checked_mul(Self::integer(ticks_per_second))
            .map(Self::round)
    }

    /// Converts to floating point for display and playback interfaces only.
    pub fn seconds(self) -> f64 {
        self.0 as f64 / self.1 as f64
    }
}

impl Ord for Time {
    // Cross multiplication fits in i128 for two i64 components; no rounding.
    fn cmp(&self, other: &Self) -> Ordering {
        (self.0 as i128 * other.1 as i128).cmp(&(other.0 as i128 * self.1 as i128))
    }
}
impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.0, self.1)
    }
}
impl FromStr for Time {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (a, b) = text.split_once('/').unwrap_or((text, "1"));
        a.parse()
            .ok()
            .zip(b.parse().ok())
            .and_then(|(a, b)| Self::new(a, b))
            .ok_or_else(|| format!("Invalid rational: {text}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn exact_timestamp_roundtrip(pts in -1_000_000_000i64..1_000_000_000, scale in 1..200_000i64) {
            let base = Time::new(1, scale).unwrap();
            let timestamp = base.checked_mul(Time::integer(pts)).unwrap();
            prop_assert_eq!(timestamp.checked_div(base).unwrap().whole(), Some(pts));
            prop_assert_eq!(timestamp.checked_add(base).unwrap().checked_sub(base), Some(timestamp));
        }
    }

    #[test]
    fn reduces_before_range_check() {
        let large = Time::integer(i64::MAX);
        assert_eq!(large.checked_add(Time::ONE), None);
        assert_eq!(
            Time::new(i64::MAX, 2)
                .unwrap()
                .checked_mul(Time::new(2, i64::MAX).unwrap()),
            Some(Time::ONE)
        );
        assert_ne!("30000/1001".parse::<Time>().unwrap(), Time::integer(30));
    }
}
