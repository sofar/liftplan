// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeSet;

use super::wif::WifData;

/// The shortest repeat period of a slice. This is the smallest `p` in
/// `1..=len` where `seq[i] == seq[i - p]` for every `i >= p`. If the slice is a
/// whole number of repeats, this is the length of one repeat. For example, a
/// straight 6-end threading gives 6. With no shorter period, it is the full
/// length. Returns 1 for an empty slice or a slice with one element.
fn repeat_period<T: PartialEq>(seq: &[T]) -> usize {
    let len = seq.len();
    if len <= 1 {
        return 1;
    }
    (1..len)
        .find(|&p| (p..len).all(|i| seq[i] == seq[i - p]))
        .unwrap_or(len)
}

/// The shafts lifted by pressing all of `treadles` at once. This is the union
/// of their tie-ups.
fn lift_for(
    tieup: &std::collections::HashMap<usize, BTreeSet<usize>>,
    treadles: &BTreeSet<usize>,
) -> BTreeSet<usize> {
    treadles
        .iter()
        .filter_map(|t| tieup.get(t))
        .flatten()
        .copied()
        .collect()
}

/// Pattern data computed from WifData.
#[derive(Debug, Clone)]
pub struct DraftState {
    pub wif: WifData,
    /// Raised shafts for each pick, after shed inversion. If the draft has
    /// both a tie-up and treadling, they are used. Otherwise the lift plan is.
    pub pattern: Vec<BTreeSet<usize>>,
}

impl DraftState {
    pub fn new(wif: WifData) -> Self {
        let mut state = DraftState {
            wif,
            pattern: Vec::new(),
        };
        state.wif.ensure_palette();
        state.recompute_pattern();
        state
    }

    /// Recompute the raised shafts for each pick, with shed inversion.
    ///
    /// The WIF spec says that when a draft has a tie-up and treadling and also
    /// a lift plan, the tie-up and treadling win. The lift plan is used only
    /// when the tie-up or treadling is missing. A dobby draft with only a lift
    /// plan is one example.
    pub fn recompute_pattern(&mut self) {
        let all_shafts: BTreeSet<usize> = (1..=self.wif.shafts).collect();
        let invert = |raised: BTreeSet<usize>| {
            if self.wif.rising_shed {
                raised
            } else {
                // Sinking shed. The plan lists lowered shafts, so invert it.
                all_shafts.difference(&raised).copied().collect()
            }
        };

        if !self.wif.treadling.is_empty() && !self.wif.tieup.is_empty() {
            self.pattern = self
                .wif
                .treadling
                .iter()
                .map(|treadles| invert(lift_for(&self.wif.tieup, treadles)))
                .collect();
        } else {
            self.pattern = self.wif.liftplan.iter().cloned().map(invert).collect();
        }
    }

    /// True when a tie-up and treadling drive the draft (floor loom). False
    /// when a lift plan drives it (dobby).
    pub fn is_treadled(&self) -> bool {
        !self.wif.treadling.is_empty() && !self.wif.tieup.is_empty()
    }

    /// Convert a tie-up and treadling draft to a lift plan. Each pick's row
    /// becomes the shafts its treadles lift together. Both use the same rising
    /// or sinking shed, so the woven pattern stays the same.
    pub fn convert_to_liftplan(&mut self) {
        if !self.is_treadled() {
            return;
        }
        self.wif.liftplan = self
            .wif
            .treadling
            .iter()
            .map(|treadles| lift_for(&self.wif.tieup, treadles))
            .collect();
        self.wif.tieup.clear();
        self.wif.treadling.clear();
        self.recompute_pattern();
    }

    /// Convert a lift-plan draft to a tie-up and treadling. Each different
    /// lift becomes a treadle, numbered in the order it first appears. Each
    /// pick then uses its own treadle. The woven pattern stays the same.
    /// Returns the number of treadles needed.
    pub fn convert_to_tieup(&mut self) -> usize {
        if self.is_treadled() || self.wif.liftplan.is_empty() {
            return self.wif.treadles;
        }
        let mut lifts: Vec<BTreeSet<usize>> = Vec::new();
        let mut treadling = Vec::with_capacity(self.wif.liftplan.len());
        for lift in &self.wif.liftplan {
            let treadle = match lifts.iter().position(|l| l == lift) {
                Some(i) => i + 1,
                None => {
                    lifts.push(lift.clone());
                    lifts.len()
                }
            };
            treadling.push(BTreeSet::from([treadle]));
        }
        self.wif.tieup = lifts
            .into_iter()
            .enumerate()
            .map(|(i, lift)| (i + 1, lift))
            .collect();
        self.wif.treadles = self.wif.tieup.len();
        self.wif.treadling = treadling;
        self.wif.liftplan.clear();
        self.recompute_pattern();
        self.wif.treadles
    }

    pub fn warp_color(&self) -> egui::Color32 {
        self.wif.warp_color()
    }

    pub fn weft_color(&self) -> egui::Color32 {
        self.wif.weft_color()
    }

    /// Color of one warp end (0-based). Uses the end's own color if it has one.
    pub fn warp_color_at(&self, end: usize) -> egui::Color32 {
        let idx = self.wif.warp_colors.get(end).copied().unwrap_or(self.wif.warp_color_idx);
        self.wif.normalize_color(idx)
    }

    /// Color of one weft pick (0-based). Uses the pick's own color if it has one.
    pub fn weft_color_at(&self, pick: usize) -> egui::Color32 {
        let idx = self.wif.weft_colors.get(pick).copied().unwrap_or(self.wif.weft_color_idx);
        self.wif.normalize_color(idx)
    }

    pub fn num_threads(&self) -> usize {
        self.wif.threading.len()
    }

    pub fn num_picks(&self) -> usize {
        self.pattern.len()
    }

    /// Grow or shrink the number of warp ends (threads). The existing pattern
    /// stays in place. Ends are numbered from the right. End 1 is index 0, the
    /// right-most column. The draft view mirrors the warp to match how looms
    /// are drawn. Growing adds higher-numbered ends, which show on the LEFT.
    /// The threading repeats forward (with modulo), so the motif tiles to the
    /// left with no seam. Shrinking drops the highest-numbered (left-most)
    /// ends. The per-end color array changes along with the threading.
    pub fn resize_threads(&mut self, n: usize) {
        let n = n.max(1);
        let old = self.wif.threading.len();
        if n == old {
            return;
        }
        // Make the per-end color array exactly as long as the threading. Then
        // the two stay lined up when we append or truncate below.
        self.wif.warp_colors.resize(old, self.wif.warp_color_idx);

        if old == 0 {
            self.wif.threading = vec![1; n];
            self.wif.warp_colors = vec![self.wif.warp_color_idx; n];
        } else if n > old {
            // New ends carry the pattern forward. End `i` copies the end one
            // full period back, so the motif tiles to the left in the mirrored
            // view. The period is the pattern's own repeat length. The current
            // end count plays no part. So adding ends one at a time tiles the
            // same way as adding a whole block. Threading and color may repeat
            // on different periods, so each one tiles on its own.
            let shaft_period = repeat_period(&self.wif.threading);
            let color_period = repeat_period(&self.wif.warp_colors);
            for i in old..n {
                let shaft = self.wif.threading[i % shaft_period];
                let color = self.wif.warp_colors[i % color_period];
                self.wif.threading.push(shaft);
                self.wif.warp_colors.push(color);
            }
        } else {
            // Drop the highest-numbered ends. These are the left-most ones.
            self.wif.threading.truncate(n);
            self.wif.warp_colors.truncate(n);
        }
        self.recompute_pattern();
    }

    /// Grow or shrink the number of picks. The existing pattern stays in
    /// place. Growing adds picks on the BOTTOM. They carry the pattern forward
    /// by its own repeat period, so the current pick count plays no part. The
    /// motif tiles with no seam, whether you add picks one at a time or in a
    /// block. Shrinking drops picks from the bottom. This resizes whatever
    /// drives the draft (tie-up and treadling, or lift plan). It also resizes
    /// the per-pick color array, which tiles on its own period.
    pub fn resize_picks(&mut self, n: usize) {
        let n = n.max(1);
        let treadling_driven = !self.wif.treadling.is_empty() && !self.wif.tieup.is_empty();
        let old = if treadling_driven {
            self.wif.treadling.len()
        } else {
            self.wif.liftplan.len()
        };
        if n == old {
            return;
        }
        // Keep the per-pick color array the same length as the pick count.
        self.wif.weft_colors.resize(old, self.wif.weft_color_idx);

        if old == 0 {
            // There is no pattern to repeat. Fill with empty or default picks.
            if treadling_driven {
                self.wif.treadling.resize(n, BTreeSet::from([1]));
            } else {
                self.wif.liftplan.resize(n, BTreeSet::new());
            }
            self.wif.weft_colors.resize(n, self.wif.weft_color_idx);
        } else if n > old {
            // Each new bottom pick copies the pick one full period back. So
            // adding picks one at a time tiles the same as adding a whole
            // block. The driving pattern and the weft colors each tile on their
            // own repeat period.
            let color_period = repeat_period(&self.wif.weft_colors);
            let pat_period = if treadling_driven {
                repeat_period(&self.wif.treadling)
            } else {
                repeat_period(&self.wif.liftplan)
            };
            for i in old..n {
                if treadling_driven {
                    let treadles = self.wif.treadling[i % pat_period].clone();
                    self.wif.treadling.push(treadles);
                } else {
                    let lift = self.wif.liftplan[i % pat_period].clone();
                    self.wif.liftplan.push(lift);
                }
                let color = self.wif.weft_colors[i % color_period];
                self.wif.weft_colors.push(color);
            }
        } else {
            // Shrink from the bottom. This undoes growth.
            if treadling_driven {
                self.wif.treadling.truncate(n);
            } else {
                self.wif.liftplan.truncate(n);
            }
            self.wif.weft_colors.truncate(n);
        }
        self.recompute_pattern();
    }

    /// Set the palette color of one warp end (0-based). Grows the per-end
    /// color array if needed.
    pub fn set_warp_color(&mut self, end: usize, idx: usize) {
        if end >= self.wif.warp_colors.len() {
            self.wif.warp_colors.resize(end + 1, self.wif.warp_color_idx);
        }
        self.wif.warp_colors[end] = idx;
    }

    /// Set the palette color of one weft pick (0-based). Grows the per-pick
    /// color array if needed.
    pub fn set_weft_color(&mut self, pick: usize, idx: usize) {
        if pick >= self.wif.weft_colors.len() {
            self.wif.weft_colors.resize(pick + 1, self.wif.weft_color_idx);
        }
        self.wif.weft_colors[pick] = idx;
    }

    /// Insert a warp end at data index `idx` (`0..=len`). Its shaft is the
    /// rounded average of the two neighbors on each side of the gap. That way
    /// it "fits between" them. For example, 3,5 gives 4, 3,3 gives 3, and 1,6
    /// gives 4. At an edge it copies the one neighbor. The per-end color
    /// copies the nearer neighbor.
    pub fn insert_thread_at(&mut self, idx: usize) {
        let len = self.wif.threading.len();
        let idx = idx.min(len);
        let left = (idx > 0).then(|| self.wif.threading[idx - 1]);
        let right = (idx < len).then(|| self.wif.threading[idx]);
        let shaft = interp_between(left, right).clamp(1, self.wif.shafts.max(1));

        self.wif.warp_colors.resize(len, self.wif.warp_color_idx);
        let color = color_near(&self.wif.warp_colors, idx, self.wif.warp_color_idx);

        self.wif.threading.insert(idx, shaft);
        self.wif.warp_colors.insert(idx, color);
        self.recompute_pattern();
    }

    /// Delete the warp end at data index `idx`. Keeps at least one end.
    pub fn delete_thread_at(&mut self, idx: usize) {
        let len = self.wif.threading.len();
        if len <= 1 || idx >= len {
            return;
        }
        self.wif.threading.remove(idx);
        if idx < self.wif.warp_colors.len() {
            self.wif.warp_colors.remove(idx);
        }
        self.recompute_pattern();
    }

    /// Insert a pick at index `idx` (`0..=len`). In a treadling draft where
    /// each neighbor presses one treadle, the new treadle is their rounded
    /// average, the same as for ends. If a neighbor presses several treadles
    /// (or none), the new pick copies the nearer neighbor.
    /// In a lift-plan draft, the set of raised shafts copies the nearer
    /// neighbor. The per-pick color also copies the nearer neighbor.
    pub fn insert_pick_at(&mut self, idx: usize) {
        let treadling_driven = !self.wif.treadling.is_empty() && !self.wif.tieup.is_empty();
        let len = self.num_picks();
        let idx = idx.min(len);

        if treadling_driven {
            let left = idx.checked_sub(1).and_then(|i| self.wif.treadling.get(i));
            let right = self.wif.treadling.get(idx);
            // The one treadle a pick presses, if it presses exactly one.
            let one = |s: &BTreeSet<usize>| (s.len() == 1).then(|| *s.first().unwrap());
            let average = match (left, right) {
                (Some(l), Some(r)) => one(l).zip(one(r)).map(|(a, b)| interp_between(Some(a), Some(b))),
                (Some(l), None) => one(l),
                (None, Some(r)) => one(r),
                (None, None) => Some(1),
            };
            let treadles = match average {
                Some(t) => BTreeSet::from([t.clamp(1, self.wif.treadles.max(1))]),
                None => left.or(right).cloned().unwrap_or_default(),
            };
            self.wif.treadling.insert(idx.min(self.wif.treadling.len()), treadles);
        } else {
            let src = idx.saturating_sub(1).min(self.wif.liftplan.len().saturating_sub(1));
            let lift = self.wif.liftplan.get(src).cloned().unwrap_or_default();
            self.wif.liftplan.insert(idx.min(self.wif.liftplan.len()), lift);
        }

        self.wif.weft_colors.resize(len, self.wif.weft_color_idx);
        let color = color_near(&self.wif.weft_colors, idx, self.wif.weft_color_idx);
        self.wif.weft_colors.insert(idx.min(self.wif.weft_colors.len()), color);
        self.recompute_pattern();
    }

    /// Delete the pick at index `idx`. Keeps at least one pick.
    pub fn delete_pick_at(&mut self, idx: usize) {
        let treadling_driven = !self.wif.treadling.is_empty() && !self.wif.tieup.is_empty();
        let len = self.num_picks();
        if len <= 1 || idx >= len {
            return;
        }
        if treadling_driven {
            if idx < self.wif.treadling.len() {
                self.wif.treadling.remove(idx);
            }
        } else if idx < self.wif.liftplan.len() {
            self.wif.liftplan.remove(idx);
        }
        if idx < self.wif.weft_colors.len() {
            self.wif.weft_colors.remove(idx);
        }
        self.recompute_pattern();
    }
}

/// The value that "fits between" two optional neighbors. With both, it is
/// their average, rounded half up. At an edge, it is the one neighbor. With
/// neither, it is 1.
fn interp_between(left: Option<usize>, right: Option<usize>) -> usize {
    match (left, right) {
        // Same as (a + b).div_ceil(2), but values from a file can't overflow.
        (Some(a), Some(b)) => a / 2 + b / 2 + (a % 2 + b % 2).div_ceil(2),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => 1,
    }
}

/// The color index for a cell inserted at `idx`. It copies the nearer
/// neighbor. That is the one before, or the one after at the start. With no
/// neighbor it uses `default`.
fn color_near(colors: &[usize], idx: usize, default: usize) -> usize {
    let near = if idx > 0 { idx - 1 } else { idx };
    colors.get(near).copied().unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::wif::WifData;

    fn draft_with_threading(threading: Vec<usize>, colors: Vec<usize>) -> DraftState {
        let mut wif = WifData::new_default();
        wif.shafts = 4;
        wif.threading = threading;
        wif.warp_colors = colors;
        DraftState::new(wif)
    }

    /// The treadle of each pick, for drafts where every pick presses one.
    fn single_treadles(d: &DraftState) -> Vec<usize> {
        d.wif
            .treadling
            .iter()
            .map(|s| {
                assert_eq!(s.len(), 1, "expected one treadle per pick");
                *s.first().unwrap()
            })
            .collect()
    }

    fn draft_with_treadling(treadling: Vec<usize>, colors: Vec<usize>) -> DraftState {
        // Keep the default tie-up and treadles, so treadling still drives the
        // draft.
        let mut wif = WifData::new_default();
        wif.treadling = treadling.into_iter().map(|t| BTreeSet::from([t])).collect();
        wif.weft_colors = colors;
        DraftState::new(wif)
    }

    #[test]
    fn growing_warp_ends_adds_higher_ends_on_the_left_and_repeats_pattern() {
        let mut d = draft_with_threading(vec![1, 2, 3, 4], vec![10, 11, 12, 13]);
        d.resize_threads(6);
        // Ends are numbered from the right (end 1 is index 0). The two new,
        // higher-numbered ends go at the end and show on the left. They carry
        // the 1,2,3,4 motif forward (4 % 4 = 0, 5 % 4 = 1).
        assert_eq!(d.wif.threading, vec![1, 2, 3, 4, 1, 2]);
        assert_eq!(d.wif.warp_colors, vec![10, 11, 12, 13, 10, 11]);
    }

    #[test]
    fn growing_warp_one_end_at_a_time_keeps_tiling_the_pattern() {
        // A straight 6-end repeat (period 6). Adding ends one at a time must
        // keep going 1,2,3,4,5,6,1,2,3. Each new end must not fall back to 1.
        let base: Vec<usize> = (1..=6).collect();
        let colors: Vec<usize> = (0..6).collect();
        let mut d = draft_with_threading(base, colors);
        for target in 7..=9 {
            d.resize_threads(target);
        }
        assert_eq!(d.wif.threading, vec![1, 2, 3, 4, 5, 6, 1, 2, 3]);
        assert_eq!(d.wif.warp_colors, vec![0, 1, 2, 3, 4, 5, 0, 1, 2]);
    }

    #[test]
    fn inserting_a_thread_interpolates_between_neighbors() {
        let mut d = draft_with_threading(vec![3, 5], vec![10, 11]);
        d.wif.shafts = 6;
        d.insert_thread_at(1);
        // 4 fits between 3 and 5. The color copies the left neighbor (10).
        assert_eq!(d.wif.threading, vec![3, 4, 5]);
        assert_eq!(d.wif.warp_colors, vec![10, 10, 11]);

        // 1 and 6 round half up to 4. Either 3 or 4 would be fine.
        let mut e = draft_with_threading(vec![1, 6], vec![10, 11]);
        e.wif.shafts = 6;
        e.insert_thread_at(1);
        assert_eq!(e.wif.threading[1], 4);
    }

    #[test]
    fn inserting_a_thread_at_an_edge_copies_the_lone_neighbor() {
        let mut d = draft_with_threading(vec![3, 4], vec![10, 11]);
        d.wif.shafts = 6;
        d.insert_thread_at(0); // only a right neighbor
        assert_eq!(d.wif.threading, vec![3, 3, 4]);
        assert_eq!(d.wif.warp_colors, vec![10, 10, 11]);
    }

    #[test]
    fn deleting_a_thread_removes_it_but_keeps_at_least_one() {
        let mut d = draft_with_threading(vec![1, 2, 3], vec![10, 11, 12]);
        d.delete_thread_at(1);
        assert_eq!(d.wif.threading, vec![1, 3]);
        assert_eq!(d.wif.warp_colors, vec![10, 12]);

        let mut one = draft_with_threading(vec![7], vec![10]);
        one.delete_thread_at(0); // refuses to empty the warp
        assert_eq!(one.wif.threading, vec![7]);
    }

    #[test]
    fn inserting_and_deleting_picks_interpolates_and_keeps_one() {
        let mut d = draft_with_treadling(vec![1, 3], vec![20, 21]);
        d.insert_pick_at(1);
        assert_eq!(single_treadles(&d), vec![1, 2, 3]);
        assert_eq!(d.wif.weft_colors, vec![20, 20, 21]);

        d.delete_pick_at(1);
        assert_eq!(single_treadles(&d), vec![1, 3]);
        assert_eq!(d.wif.weft_colors, vec![20, 21]);

        let mut one = draft_with_treadling(vec![2], vec![20]);
        one.delete_pick_at(0);
        assert_eq!(single_treadles(&one), vec![2]);
    }

    #[test]
    fn repeat_period_finds_the_motif_length() {
        assert_eq!(repeat_period(&[1, 2, 3, 1, 2, 3]), 3);
        assert_eq!(repeat_period(&[1, 2, 3, 1, 2]), 3); // partial repeat
        assert_eq!(repeat_period(&[1, 2, 3, 4]), 4); // no shorter period
        assert_eq!(repeat_period(&[7, 7, 7]), 1);
        assert_eq!(repeat_period::<usize>(&[]), 1);
    }

    #[test]
    fn shrinking_warp_ends_removes_higher_ends_from_the_left() {
        let mut d = draft_with_threading(vec![1, 2, 3, 4, 1, 2], vec![10, 11, 12, 13, 10, 11]);
        d.resize_threads(4);
        assert_eq!(d.wif.threading, vec![1, 2, 3, 4]);
        assert_eq!(d.wif.warp_colors, vec![10, 11, 12, 13]);
    }

    #[test]
    fn growing_picks_appends_on_the_bottom_and_repeats_pattern() {
        let mut d = draft_with_treadling(vec![1, 2, 3], vec![20, 21, 22]);
        d.resize_picks(5);
        // Two picks go on the BOTTOM. They carry the 1,2,3 motif (period 3).
        assert_eq!(single_treadles(&d), vec![1, 2, 3, 1, 2]);
        assert_eq!(d.wif.weft_colors, vec![20, 21, 22, 20, 21]);
    }

    #[test]
    fn growing_picks_one_at_a_time_keeps_tiling_the_pattern() {
        // Adding picks one at a time to a 4-pick repeat must keep going
        // 1,2,3,4,1,2,3. Each new pick must not fall back to 1.
        let mut d = draft_with_treadling(vec![1, 2, 3, 4], vec![30, 31, 32, 33]);
        for target in 5..=7 {
            d.resize_picks(target);
        }
        assert_eq!(single_treadles(&d), vec![1, 2, 3, 4, 1, 2, 3]);
        assert_eq!(d.wif.weft_colors, vec![30, 31, 32, 33, 30, 31, 32]);
    }

    #[test]
    fn shrinking_picks_removes_from_the_bottom() {
        let mut d = draft_with_treadling(vec![1, 2, 3, 1, 2], vec![20, 21, 22, 20, 21]);
        d.resize_picks(3);
        assert_eq!(single_treadles(&d), vec![1, 2, 3]);
        assert_eq!(d.wif.weft_colors, vec![20, 21, 22]);
    }

    #[test]
    fn default_draft_is_plain_weave() {
        let d = DraftState::new(WifData::new_default());
        assert_eq!(d.wif.shafts, 2);
        assert_eq!(d.wif.threading[..4], [1, 2, 1, 2]);
        // Plain weave. Neighboring picks raise opposite shafts.
        assert_ne!(d.pattern[0], d.pattern[1]);
    }

    #[test]
    fn interp_between_does_not_overflow() {
        assert_eq!(interp_between(Some(usize::MAX), Some(usize::MAX)), usize::MAX);
        assert_eq!(interp_between(Some(usize::MAX), Some(usize::MAX - 1)), usize::MAX);
        assert_eq!(interp_between(Some(1), Some(2)), 2);
        assert_eq!(interp_between(Some(2), Some(4)), 3);
        assert_eq!(interp_between(Some(3), Some(3)), 3);
    }

    /// A pick that presses two treadles lifts the shafts of both tie-ups.
    /// Converting to a lift plan keeps that union.
    #[test]
    fn multi_treadle_pick_lifts_both_tieups() {
        let mut wif = WifData::new_default();
        wif.shafts = 4;
        wif.treadles = 2;
        wif.tieup = [(1, BTreeSet::from([1])), (2, BTreeSet::from([3, 4]))].into();
        wif.treadling = vec![BTreeSet::from([1, 2]), BTreeSet::from([2])];
        let mut d = DraftState::new(wif);
        assert_eq!(d.pattern[0], BTreeSet::from([1, 3, 4]));
        assert_eq!(d.pattern[1], BTreeSet::from([3, 4]));

        d.convert_to_liftplan();
        assert_eq!(d.wif.liftplan[0], BTreeSet::from([1, 3, 4]));
        assert_eq!(d.pattern[0], BTreeSet::from([1, 3, 4]));
    }

    /// Inserting next to a multi-treadle pick copies the nearer neighbor.
    #[test]
    fn inserting_next_to_a_multi_treadle_pick_copies_it() {
        let mut d = draft_with_treadling(vec![1, 2], vec![20, 21]);
        d.wif.treadling[0] = BTreeSet::from([1, 2]);
        d.insert_pick_at(1);
        assert_eq!(d.wif.treadling[1], BTreeSet::from([1, 2]));
    }
}
