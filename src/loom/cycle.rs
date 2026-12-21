// SPDX-License-Identifier: GPL-3.0-or-later
//! The treadle cycle as the app sees it. It tracks which phase the loom is in.
//! It also tracks how far ahead of the shown position the loaded shed must be.
//!
//! The loom stores the solenoid data sent at arm-down. It raises that data on
//! the *next* treadle press. So the data runs one step ahead of the display.
//!
//! - After connecting, or after the position was moved by hand, the loom holds
//!   old data. One reset cycle fixes that. Its arm-down sends the *current*
//!   step, and the next press raises it. The reset cycle doesn't count as a
//!   pick.
//! - After that, the press that raises step N sends step N+1. Its release
//!   moves the position to N+1.
//!
//! This module only holds state. The app maps positions to sheds and sends
//! them.

/// Where the loom is in its treadle cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The loom's stored data is old. We are waiting for one reset cycle.
    /// `pressed` is true once that cycle's arm-down has been seen.
    NeedsReset { pressed: bool },
    /// Shafts are neutral. The next press raises the current step.
    Neutral,
    /// Shafts raised for the current step.
    ShedOpen,
}

impl Default for Phase {
    fn default() -> Self {
        Phase::NeedsReset { pressed: false }
    }
}

impl Phase {
    /// How many steps past the current position the shed to load is. This is
    /// the shed the driver sends at the next arm-down.
    pub fn load_ahead(self) -> usize {
        match self {
            Phase::NeedsReset { .. } => 0,
            Phase::Neutral | Phase::ShedOpen => 1,
        }
    }

    /// True while a reset cycle is still needed.
    pub fn needs_reset(self) -> bool {
        matches!(self, Phase::NeedsReset { .. })
    }

    /// The loom reported its arm down (treadle pressed).
    pub fn arm_down(&mut self) {
        *self = match *self {
            Phase::NeedsReset { .. } => Phase::NeedsReset { pressed: true },
            Phase::Neutral | Phase::ShedOpen => Phase::ShedOpen,
        };
    }

    /// The loom reported its arm up (treadle released). Returns true when a
    /// pick was woven and the position should advance.
    ///
    /// During a reset, a release with no press seen before it is ignored. This
    /// happens after connecting or moving in the middle of a press. That
    /// release has not loaded the current step yet.
    pub fn arm_up(&mut self) -> bool {
        match *self {
            Phase::NeedsReset { pressed: false } => false,
            Phase::NeedsReset { pressed: true } => {
                *self = Phase::Neutral;
                false
            }
            Phase::Neutral | Phase::ShedOpen => {
                *self = Phase::Neutral;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model of the loom and the app around a [`Phase`]. The app keeps the
    /// shed for `pos + load_ahead` loaded. The loom stores whatever is loaded
    /// at arm-down and raises it on the next press.
    struct Sim {
        phase: Phase,
        pos: usize,
        latched: Option<usize>,
        raised: Option<usize>,
    }

    impl Sim {
        fn new(pos: usize) -> Self {
            Sim { phase: Phase::default(), pos, latched: None, raised: None }
        }
        fn loaded(&self) -> usize {
            self.pos + self.phase.load_ahead()
        }
        fn press(&mut self) {
            self.raised = self.latched; // the loom raises the previous data...
            self.latched = Some(self.loaded()); // ...and stores what we send
            self.phase.arm_down();
        }
        fn release(&mut self) {
            if self.phase.arm_up() {
                self.pos += 1;
            }
        }
        /// Move the position by hand, as the Next/Prev buttons do.
        fn jump(&mut self, pos: usize) {
            self.pos = pos;
            self.phase = Phase::default();
        }
    }

    #[test]
    fn every_woven_pick_raises_the_displayed_step() {
        let mut sim = Sim::new(0);
        sim.press(); // the reset cycle raises old data
        assert_eq!(sim.phase, Phase::NeedsReset { pressed: true });
        sim.release();
        assert_eq!(sim.phase, Phase::Neutral);
        assert_eq!(sim.pos, 0, "the reset cycle is not a pick");

        for expected in 0..10 {
            sim.press();
            assert_eq!(sim.phase, Phase::ShedOpen);
            assert_eq!(sim.raised, Some(expected));
            assert_eq!(sim.pos, expected, "display shows the raised step");
            sim.release();
        }
    }

    #[test]
    fn jumping_needs_a_new_reset_and_then_weaves_from_there() {
        let mut sim = Sim::new(0);
        sim.press();
        sim.release();
        sim.press();
        sim.release(); // wove pick 0, loom now holds pick 1
        sim.jump(7);
        assert!(sim.phase.needs_reset());
        sim.press(); // the reset cycle raises the old pick 1
        assert_eq!(sim.raised, Some(1));
        sim.release();
        sim.press();
        assert_eq!(sim.raised, Some(7));
        assert_eq!(sim.pos, 7);
    }

    #[test]
    fn release_without_press_does_not_finish_a_reset() {
        let mut sim = Sim::new(3);
        sim.release(); // connected with the treadle already down
        assert_eq!(sim.phase, Phase::NeedsReset { pressed: false });
        sim.press();
        sim.release();
        sim.press();
        assert_eq!(sim.raised, Some(3));
    }
}
