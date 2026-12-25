//! How an agent's cursor and typing look. Chosen per flow, for the person watching.
//!
//! Left out on purpose: randomness, and anything that depends on whether a site checks for bots. The same step
//! always moves the same way, and a CAPTCHA still goes to the person.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use servo::DevicePoint;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Easy to follow: curved moves that slow down near the target, readable typing, a pause between steps.
    #[default]
    Natural,
    /// Straight and quick.
    Fast,
}

impl Style {
    /// As written in a flow file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Natural => "natural",
            Self::Fast => "fast",
        }
    }
}

pub const SPEED_MIN: f32 = 0.5;
pub const SPEED_MAX: f32 = 3.;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Motion {
    pub style: Style,
    /// 2 is twice as quick.
    pub speed: f32,
}

impl Default for Motion {
    fn default() -> Self {
        Self { style: Style::Natural, speed: 1. }
    }
}

impl Motion {
    pub fn check(self) -> Result<(), String> {
        // Also refuses NaN.
        if (SPEED_MIN..=SPEED_MAX).contains(&self.speed) {
            return Ok(());
        }
        Err(format!("motion speed must be from {SPEED_MIN} to {SPEED_MAX}"))
    }

    #[allow(clippy::manual_clamp)]
    fn time(self, natural: f32, fast: f32) -> Duration {
        let ms = if self.style == Style::Natural { natural } else { fast };
        // A page can influence the distance, so an absurd one must not panic or hold the step for long.
        // `clamp` would let NaN through.
        Duration::from_secs_f32((ms / self.speed / 1000.).max(0.).min(5.))
    }

    /// Before the cursor sets off, so the person can see where it is.
    pub fn pause(self) -> Duration {
        self.time(350., 0.)
    }

    /// `distance` in CSS pixels. Grows slowly, as a hand covers long distances faster.
    pub fn glide(self, distance: f32) -> Duration {
        self.time(300. + 150. * (1. + distance / 100.).log2(), 120.)
    }

    pub fn press(self) -> Duration {
        self.time(140., 60.)
    }

    /// The wait after typing `c`.
    pub fn key_gap(self, c: char) -> Duration {
        let natural = match c {
            '.' | ',' | '!' | '?' | ';' | ':' => 220.,
            ' ' => 110.,
            _ => 65.,
        };
        self.time(natural, 10.)
    }

    /// Where the cursor is at `t`, from 0 to 1.
    pub fn at(self, from: DevicePoint, to: DevicePoint, t: f32) -> DevicePoint {
        let way = to - from;
        if self.style == Style::Fast {
            return from + way * t;
        }
        // Gets going quickly and arrives slowly.
        let eased = 1. - (1. - t).powi(3) * (1. + 2. * t);
        // A shallow bow to one side, at its widest halfway and nothing at either end.
        let bow = 0.32 * eased * (1. - eased);
        from + way * eased + euclid::vec2(-way.y, way.x) * bow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: Motion = Motion { style: Style::Fast, speed: 1. };

    #[test]
    fn the_cursor_starts_and_ends_exactly_where_the_step_says() {
        let (from, to) = (DevicePoint::new(80., 80.), DevicePoint::new(900., 412.));
        for motion in [Motion::default(), FAST] {
            assert!((motion.at(from, to, 0.) - from).length() < 0.01);
            assert!((motion.at(from, to, 1.) - to).length() < 0.01);
        }
    }

    #[test]
    fn natural_slows_down_near_the_target_and_never_turns_back() {
        let (from, to) = (DevicePoint::new(0., 0.), DevicePoint::new(1000., 0.));
        let x: Vec<_> = (0..=10).map(|i| Motion::default().at(from, to, i as f32 / 10.).x).collect();
        assert!(x.is_sorted(), "{x:?}");
        assert!(x[10] - x[9] < (x[4] - x[3]) / 3., "{x:?}");
    }

    #[test]
    fn an_absurd_distance_does_not_crash_the_browser() {
        for distance in [f32::INFINITY, f32::NAN, f32::MAX] {
            assert!(Motion::default().glide(distance) <= Duration::from_secs(5));
        }
    }

    #[test]
    fn a_higher_speed_and_the_fast_style_both_take_less_time() {
        let (slow, quick) = (Motion::default(), Motion { speed: 2., ..Motion::default() });
        assert!(quick.glide(500.) < slow.glide(500.) && quick.key_gap('a') < slow.key_gap('a'));
        assert!(FAST.glide(500.) < quick.glide(500.));
    }
}
