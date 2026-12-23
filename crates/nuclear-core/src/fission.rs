//! Slice sizes (design § 4.4): the size of a nucleon follows the measured rate of the gluon
//! that receives it.
//!
//! The node (source or coordinator) itself measures the rate of each child ([`Rate`]): range
//! units returned per second while the child has work in progress. So a gluon cannot claim
//! to be faster than it is; by slowing down, it only gets smaller nucleons.
//!
//! [`size`]: calibration first (one grain, the module's fixed slice), then `t = v × 2 s` per
//! channel, trimmed at the end of the reaction (*guided self-scheduling*:
//! `rest / (2 × active channels)`), between one grain and `slice_max`, and never more than twice the
//! largest nucleon this gluon has already returned: the rate measured on a calibration grain
//! (often the cheapest of the range) does not earn it at once a nucleon a hundred times
//! larger, which would outlast its lease. No I/O: the time comes from the caller.

/// Target duration of a nucleon on a channel (middle of the 0.5-5 s window, § 4.4).
pub const TARGET_MS: u64 = 2_000;
/// Beyond this measured activity time, the past counts half as much: the rate follows a cost
/// per unit that changes along the range (π).
pub const WINDOW_US: u64 = 20_000_000;

/// Measured rate of a child: units returned and time spent with work in progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rate {
    units: u64,
    us: u64,
}

impl Rate {
    /// `units` returned after `us` microseconds of activity (since the previous
    /// measurement).
    pub fn note(&mut self, units: u64, us: u64) {
        self.units = self.units.saturating_add(units);
        self.us = self.us.saturating_add(us);
        while self.us > WINDOW_US {
            self.units /= 2;
            self.us /= 2;
        }
    }

    /// Units per second, once something has been returned.
    pub fn per_second(&self) -> Option<u64> {
        (self.units > 0).then(|| (self.units as u128 * 1_000_000 / u128::from(self.us.max(1))) as u64)
    }
}

/// Size of a new nucleon for a channel of rate `channel_rate` (units/s; `None` = not measured
/// yet) of a gluon that has already returned a nucleon of `max_returned` units, when `rest`
/// units remain to be lent over `channels` active channels. Between `slice` and `slice_max`
/// units.
pub fn size(channel_rate: Option<u64>, max_returned: u64, rest: u64, channels: u64, slice: u64, slice_max: u64) -> u64 {
    let Some(v) = channel_rate else { return slice };
    let target = v.saturating_mul(TARGET_MS) / 1_000;
    let gss = rest / (2 * channels.max(1));
    let cap = slice_max.min(max_returned.saturating_mul(2)).max(slice);
    target.min(gss).clamp(slice, cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_then_two_seconds() {
        const R: u64 = 1_000_000;
        assert_eq!(size(None, 0, R, 4, 10, 10_000), 10);
        // 500 units/s per channel: 1,000 units, i.e. 2 s.
        assert_eq!(size(Some(500), R, R, 4, 10, 10_000), 1_000);
        // Cap and floor.
        assert_eq!(size(Some(1_000_000), R, 1_000_000_000, 4, 10, 10_000), 10_000);
        assert_eq!(size(Some(1), R, R, 4, 10, 10_000), 10);
    }

    #[test]
    fn size_at_most_doubles_with_each_returned_nucleon() {
        // A calibration grain returned very fast: 20 units, not 10,000.
        assert_eq!(size(Some(1_000_000), 10, 1_000_000, 4, 10, 10_000), 20);
        assert_eq!(size(Some(1_000_000), 20, 1_000_000, 4, 10, 10_000), 40);
        assert_eq!(size(Some(1_000_000), 6_000, 1_000_000, 4, 10, 10_000), 10_000);
    }

    #[test]
    fn slices_shrink_at_the_end_of_the_reaction() {
        // 4,000 units remain for 4 channels: 500 at most, everyone finishes together.
        assert_eq!(size(Some(500), 10_000, 4_000, 4, 10, 10_000), 500);
        assert_eq!(size(Some(500), 10_000, 40, 4, 10, 10_000), 10);
    }

    #[test]
    fn sliding_rate() {
        let mut d = Rate::default();
        assert_eq!(d.per_second(), None);
        d.note(100, 1_000_000);
        assert_eq!(d.per_second(), Some(100));
        // The cost per unit quadruples: the rate follows, the past fades by halves.
        for _ in 0..20 {
            d.note(25, 1_000_000);
        }
        let v = d.per_second().unwrap();
        assert!((25..40).contains(&v), "{v}");
        // An activity of less than one microsecond does not divide by zero.
        let mut d = Rate::default();
        d.note(10, 0);
        assert_eq!(d.per_second(), Some(10_000_000));
    }
}
