// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Color32, Pos2, Rect, Sense, Ui, Vec2};

use crate::model::draft::DraftState;
use crate::model::editor::{EditorMode, StructTool};
use super::grid::{self, MARK_COLOR};

/// Marks that the draft implies but doesn't store. The direct tie-up of a
/// lift-plan draft is one case. They are drawn lighter and can't be edited.
const IMPLIED_MARK_COLOR: Color32 = Color32::from_rgb(120, 120, 120);

/// Where the weaving position is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickMarker {
    /// The shed is open on this pick. Glow the whole row.
    Row(usize),
    /// The shafts are neutral and this pick is next. Glow only the thin border
    /// above it, between the last woven row and this one.
    Before(usize),
}

/// The draft cell under the pointer, as 1-based loom numbers. The quadrant
/// decides which fields are set. For example, threading sets thread and shaft.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoverCell {
    pub thread: Option<usize>,
    pub pick: Option<usize>,
    pub shaft: Option<usize>,
    pub treadle: Option<usize>,
}

/// What the user did in the draft view this frame.
#[derive(Debug, Default)]
pub struct DraftResponse {
    /// The draft was edited.
    pub modified: bool,
    /// Weave mode. The user clicked a pick row to choose where to weave from.
    pub picked_pick: Option<usize>,
    /// Thread mode. The user clicked a warp end to choose where to thread from.
    pub picked_thread: Option<usize>,
    /// The cell under the pointer, if any.
    pub hover: Option<HoverCell>,
}

/// Draw the draft view and handle editing clicks. The view has the four
/// pattern quadrants, a warp-color strip along the top, and a weft-color strip
/// down the right. In Weave or Thread mode, clicking a pick row or warp end
/// picks the position to continue from (see [`DraftResponse`]).
///
/// `current_pick` and `current_thread` get a glow. During weaving,
/// `current_pick` is a row or a row border (see [`PickMarker`]). During
/// threading, `current_thread` is a column. In Edit mode, clicking a color
/// strip paints that warp end or weft pick with `paint_color`.
#[allow(clippy::too_many_arguments)]
pub fn show_draft(
    ui: &mut Ui,
    draft: &mut DraftState,
    cell_size: f32,
    mode: EditorMode,
    current_pick: Option<PickMarker>,
    current_thread: Option<usize>,
    paint_color: usize,
    pan_mode: bool,
    struct_tool: StructTool,
    fabric: bool,
    show_grid: bool,
    show_numbers: bool,
) -> DraftResponse {
    let mut modified = false;

    let shafts = draft.wif.shafts;
    let treadles = draft.wif.treadles;
    let num_threads = draft.num_threads();
    let num_picks = draft.num_picks();

    // A dobby draft with only a lift plan has no tie-up or treadling. Its
    // right-hand column shows the lift plan instead, with one column per shaft.
    // This matches what drives the pattern (see DraftState::recompute_pattern).
    let use_liftplan = draft.wif.treadling.is_empty() || draft.wif.tieup.is_empty();
    let right_cols = if use_liftplan { shafts } else { treadles };

    let cs = cell_size;
    let gap = 4.0; // gap between quadrants
    let strip = cs; // thickness of a color strip

    // Quadrant sizes
    let threading_w = num_threads as f32 * cs;
    let threading_h = shafts as f32 * cs;
    let right_w = right_cols as f32 * cs;
    let drawdown_h = num_picks as f32 * cs;
    let total_w = threading_w + gap + right_w + gap + strip;
    let total_h = strip + gap + threading_h + gap + drawdown_h;

    // Room for the optional numbers. Thread numbers go in a row above the warp
    // strip. Pick numbers go in a column right of the weft strip.
    let font = egui::FontId::monospace(10.0);
    let digit_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let label_h = font.size + 2.0;
    let (top_margin, right_margin) = if show_numbers {
        let digits = num_threads.max(num_picks).max(1).to_string().len() as f32;
        (label_h, 4.0 + digits * digit_w)
    } else {
        (0.0, 0.0)
    };

    let (response, painter) = ui.allocate_painter(
        Vec2::new(total_w + right_margin, total_h + top_margin),
        Sense::click_and_drag(),
    );
    let origin = response.rect.min + Vec2::new(0.0, top_margin);
    let clip = painter.clip_rect();

    // Origins of the quadrants and strips.
    //   warp strip (top)     threading        drawdown
    //   below it:            tie-up / treadling and the weft strip (right).
    let warp_strip_origin = origin;
    let threading_origin = Pos2::new(origin.x, origin.y + strip + gap);
    let tieup_origin = Pos2::new(origin.x + threading_w + gap, threading_origin.y);
    let drawdown_origin = Pos2::new(origin.x, threading_origin.y + threading_h + gap);
    let right_origin = Pos2::new(origin.x + threading_w + gap, drawdown_origin.y);
    let weft_strip_origin = Pos2::new(right_origin.x + right_w + gap, drawdown_origin.y);

    // The warp is numbered from the right, the way looms are drawn. End 1 is
    // index 0, the right-most column. So the warp quadrants are mirrored left
    // to right. These are the color strip, the threading and the drawdown.
    // Display column `col` shows warp end `num_threads - 1 - col`.
    let end_at = |col: usize| num_threads - 1 - col;

    // 0a. Warp color strip (top). One cell per thread shows its warp color.
    grid::render_grid(
        &painter,
        warp_strip_origin,
        num_threads,
        1,
        cs,
        clip,
        show_grid,
        |col, _| (true, draft.warp_color_at(end_at(col))),
    );

    // 1. Threading grid (top-left). cols=threads, rows=shafts.
    //    Row 0 = highest shaft, row shafts-1 = shaft 1.
    grid::render_grid(
        &painter,
        threading_origin,
        num_threads,
        shafts,
        cs,
        clip,
        show_grid,
        |col, row| {
            let shaft = shafts - row; // top row = highest shaft
            let is_set = draft.wif.threading[end_at(col)] == shaft;
            (is_set, MARK_COLOR)
        },
    );

    // 2. Tieup grid (top-right). cols=treadles, rows=shafts. A dobby
    //    (lift-plan) draft works like a direct tie-up. "Treadle" n lifts
    //    shaft n, and the lift plan is the treadling. So show that diagonal.
    //    Use a muted color, because it is implied and can't be edited.
    if use_liftplan {
        grid::render_grid(
            &painter,
            tieup_origin,
            shafts,
            shafts,
            cs,
            clip,
            show_grid,
            |col, row| (col + 1 == shafts - row, IMPLIED_MARK_COLOR),
        );
    } else {
        grid::render_grid(
            &painter,
            tieup_origin,
            treadles,
            shafts,
            cs,
            clip,
            show_grid,
            |col, row| {
                let treadle = col + 1;
                let shaft = shafts - row;
                let is_set = draft
                    .wif
                    .tieup
                    .get(&treadle)
                    .is_some_and(|s| s.contains(&shaft));
                (is_set, MARK_COLOR)
            },
        );
    }

    // 3. Drawdown (bottom-left). cols=threads, rows=picks. It shows flat cells
    //    or woven fiber. A flat cell has the warp color when raised. Otherwise
    //    it has the weft color.
    let cell_raised = |col: usize, row: usize| -> (usize, bool) {
        let end = end_at(col);
        let thread_shaft = draft.wif.threading[end];
        let raised = draft.pattern.get(row).is_some_and(|p| p.contains(&thread_shaft));
        (end, raised)
    };
    if fabric {
        render_fabric(
            &painter,
            drawdown_origin,
            num_threads,
            num_picks,
            cs,
            clip,
            show_grid,
            |col, row| {
                let (end, raised) = cell_raised(col, row);
                (raised, draft.warp_color_at(end), draft.weft_color_at(row))
            },
        );
    } else {
        grid::render_grid(
            &painter,
            drawdown_origin,
            num_threads,
            num_picks,
            cs,
            clip,
            show_grid,
            |col, row| {
                let (end, raised) = cell_raised(col, row);
                if raised {
                    (true, draft.warp_color_at(end))
                } else {
                    (true, draft.weft_color_at(row))
                }
            },
        );
    }

    // 4. Bottom-right quadrant, rows=picks. For a dobby draft this is the lift
    //    plan. It has cols=shafts, with a mark where the pick raises a shaft.
    //    For a floor-loom draft it is the treadling (cols=treadles).
    grid::render_grid(
        &painter,
        right_origin,
        right_cols,
        num_picks,
        cs,
        clip,
        show_grid,
        |col, row| {
            let is_set = if use_liftplan {
                // Show the lift plan as written, which is what a click toggles.
                // The drawdown applies the shed flag on its own.
                let shaft = col + 1;
                draft.wif.liftplan.get(row).is_some_and(|p| p.contains(&shaft))
            } else {
                let treadle = col + 1;
                draft.wif.treadling.get(row).is_some_and(|s| s.contains(&treadle))
            };
            (is_set, MARK_COLOR)
        },
    );

    // 0b. Weft color strip (right). One cell per pick shows its weft color.
    grid::render_grid(
        &painter,
        weft_strip_origin,
        1,
        num_picks,
        cs,
        clip,
        show_grid,
        |_, row| (true, draft.weft_color_at(row)),
    );

    // Draw separator lines
    let sep_color = Color32::from_rgb(100, 100, 100);
    // Horizontal separator between threading and drawdown
    let sep_y = threading_origin.y + threading_h + gap / 2.0;
    painter.line_segment(
        [Pos2::new(origin.x, sep_y), Pos2::new(origin.x + total_w, sep_y)],
        egui::Stroke::new(1.0_f32, sep_color),
    );
    // Vertical separator between threading/drawdown and tieup/treadling
    let sep_x = origin.x + threading_w + gap / 2.0;
    painter.line_segment(
        [Pos2::new(sep_x, threading_origin.y), Pos2::new(sep_x, origin.y + total_h)],
        egui::Stroke::new(1.0_f32, sep_color),
    );

    // While weaving, highlight the active pick as a full-width row across the
    // bottom quadrants. While threading, highlight the active thread as a
    // full-height column down the left quadrants. Each gets a see-through wash
    // and a glowing outline, so it stands out from the rest of the draft.
    match current_pick {
        Some(PickMarker::Row(pick)) if pick < num_picks => {
            let y = drawdown_origin.y + pick as f32 * cs;
            let band = egui::Rect::from_min_size(
                Pos2::new(origin.x, y),
                Vec2::new(total_w, cs),
            );
            highlight_band(&painter, band);
        }
        Some(PickMarker::Before(pick)) if pick < num_picks => {
            // A band with zero height on the top edge of the next pick's row.
            let y = drawdown_origin.y + pick as f32 * cs;
            let line = egui::Rect::from_min_max(
                Pos2::new(origin.x, y - 1.0),
                Pos2::new(origin.x + total_w, y + 1.0),
            );
            highlight_band(&painter, line);
        }
        _ => {}
    }
    if let Some(thread) = current_thread {
        if thread < num_threads {
            // `thread` is a warp-end index. Mirror it to a display column.
            let x = threading_origin.x + (num_threads - 1 - thread) as f32 * cs;
            let band = egui::Rect::from_min_size(
                Pos2::new(x, origin.y),
                Vec2::new(cs, total_h),
            );
            highlight_band(&painter, band);
        }
    }

    // Insert or delete tool for rows and columns. When active, it takes over
    // the draft view. It glows the target under the cursor, and a click makes
    // the edit. So normal Edit painting is turned off below. A pan gesture
    // still wins, so you can scroll while a tool is armed.
    if mode == EditorMode::Edit && struct_tool != StructTool::None && !pan_mode {
        if let Some(pos) = response.hover_pos() {
            // Over the warp strip, threading or drawdown, the target is a warp
            // end (column). Over the drawdown, treadling or weft strip, the
            // target is a pick (row).
            let in_cols_x =
                pos.x >= threading_origin.x && pos.x < threading_origin.x + threading_w;
            let col_band_y = pos.y >= warp_strip_origin.y && pos.y < drawdown_origin.y + drawdown_h;
            let in_rows_y =
                pos.y >= drawdown_origin.y && pos.y < drawdown_origin.y + drawdown_h;
            let row_band_x = pos.x >= drawdown_origin.x && pos.x < weft_strip_origin.x + strip;

            let col = (in_cols_x && col_band_y && num_threads > 0).then(|| {
                let fx = (pos.x - threading_origin.x) / cs;
                let c = (fx.floor().max(0.0) as usize).min(num_threads - 1);
                (c, fx - c as f32)
            });
            let row = (in_rows_y && row_band_x && num_picks > 0).then(|| {
                let fy = (pos.y - drawdown_origin.y) / cs;
                let r = (fy.floor().max(0.0) as usize).min(num_picks - 1);
                (r, fy - r as f32)
            });

            let clicked = response.clicked();
            match struct_tool {
                StructTool::Delete => {
                    if let Some((c, _)) = col {
                        let band = egui::Rect::from_min_size(
                            Pos2::new(threading_origin.x + c as f32 * cs, origin.y),
                            Vec2::new(cs, total_h),
                        );
                        highlight_band(&painter, band);
                        if clicked {
                            draft.delete_thread_at(num_threads - 1 - c);
                            modified = true;
                        }
                    }
                    if let Some((r, _)) = row {
                        let band = egui::Rect::from_min_size(
                            Pos2::new(origin.x, drawdown_origin.y + r as f32 * cs),
                            Vec2::new(total_w, cs),
                        );
                        highlight_band(&painter, band);
                        if clicked {
                            draft.delete_pick_at(r);
                            modified = true;
                        }
                    }
                }
                StructTool::Insert => {
                    // Snap to the nearer cell boundary and glow a thin line there.
                    if let Some((c, frac)) = col {
                        let bcol = if frac < 0.5 { c } else { c + 1 };
                        let x = threading_origin.x + bcol as f32 * cs;
                        let core = egui::Rect::from_min_size(
                            Pos2::new(x - 1.0, origin.y),
                            Vec2::new(2.0, total_h),
                        );
                        highlight_line(&painter, core, true);
                        if clicked {
                            draft.insert_thread_at(num_threads - bcol);
                            modified = true;
                        }
                    }
                    if let Some((r, frac)) = row {
                        let brow = if frac < 0.5 { r } else { r + 1 };
                        let y = drawdown_origin.y + brow as f32 * cs;
                        let core = egui::Rect::from_min_size(
                            Pos2::new(origin.x, y - 1.0),
                            Vec2::new(total_w, 2.0),
                        );
                        highlight_line(&painter, core, false);
                        if clicked {
                            draft.insert_pick_at(brow);
                            modified = true;
                        }
                    }
                }
                StructTool::None => {}
            }
        }
    }

    // Handle clicks in Edit mode. Editing is off during a pan gesture (Space
    // held, or a hand-tool drag), so the drag pans and doesn't paint. An armed
    // insert or delete tool also takes over (handled above).
    if mode == EditorMode::Edit && !pan_mode && struct_tool == StructTool::None {
        // Dragging across the color strips paints every cell under the pointer.
        // egui reports one position per frame. So fill in points along the path
        // since the last frame. This avoids gaps when the drag is fast.
        if response.dragged() {
            if let Some(end) = response.interact_pointer_pos() {
                let start = end - response.drag_delta();
                let dist = (end - start).length();
                let steps = (dist / (cs * 0.5)).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let pos = start + (end - start) * t;
                    if paint_strip(
                        draft,
                        warp_strip_origin,
                        num_threads,
                        weft_strip_origin,
                        num_picks,
                        cs,
                        paint_color,
                        pos,
                    ) {
                        modified = true;
                    }
                }
            }
        }

        if let Some(pos) = response.interact_pointer_pos() {
            if response.clicked() {
                // Check which region was clicked.
                if paint_strip(
                    draft,
                    warp_strip_origin,
                    num_threads,
                    weft_strip_origin,
                    num_picks,
                    cs,
                    paint_color,
                    pos,
                ) {
                    modified = true;
                } else if let Some((col, row)) =
                    grid::hit_test(threading_origin, num_threads, shafts, cs, pos)
                {
                    // Threading. Set the end's shaft. Mirror the clicked column
                    // to its warp-end index first.
                    let end = num_threads - 1 - col;
                    let shaft = shafts - row;
                    draft.wif.threading[end] = shaft;
                    draft.recompute_pattern();
                    modified = true;
                } else if let Some((col, row)) =
                    grid::hit_test(right_origin, right_cols, num_picks, cs, pos)
                {
                    // Bottom-right quadrant.
                    if use_liftplan {
                        // Lift plan. Toggle the raised shaft on this pick.
                        let shaft = col + 1;
                        if let Some(set) = draft.wif.liftplan.get_mut(row) {
                            if !set.remove(&shaft) {
                                set.insert(shaft);
                            }
                            draft.recompute_pattern();
                            modified = true;
                        }
                    } else {
                        // Treadling. A click sets this pick to the one
                        // treadle. Ctrl+click adds or removes a treadle, so a
                        // pick can press several (as with a skeleton tie-up).
                        let treadle = col + 1;
                        let add = ui.input(|i| i.modifiers.command);
                        if let Some(set) = draft.wif.treadling.get_mut(row) {
                            if add {
                                if !set.remove(&treadle) {
                                    set.insert(treadle);
                                }
                            } else {
                                *set = std::collections::BTreeSet::from([treadle]);
                            }
                            draft.recompute_pattern();
                            modified = true;
                        }
                    }
                } else if !use_liftplan {
                    if let Some((col, row)) =
                        grid::hit_test(tieup_origin, treadles, shafts, cs, pos)
                    {
                        // Tieup. Toggle the shaft in the treadle's set.
                        let treadle = col + 1;
                        let shaft = shafts - row;
                        let entry = draft.wif.tieup.entry(treadle).or_default();
                        if !entry.remove(&shaft) {
                            entry.insert(shaft);
                        }
                        draft.recompute_pattern();
                        modified = true;
                    }
                }
                // The drawdown is read-only, so ignore clicks.
            }
        }
    }

    // Weave or Thread mode. A click picks the position to continue from. A
    // click on any cell in a pick's row selects that pick. The row spans the
    // drawdown, treadling and weft strip. A click on any cell in a warp end's
    // column selects that end. The column spans the strip, threading and
    // drawdown.
    let mut picked_pick = None;
    let mut picked_thread = None;
    if !pan_mode && struct_tool == StructTool::None && response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            match mode {
                EditorMode::Weave => {
                    let dy = pos.y - drawdown_origin.y;
                    if dy >= 0.0 && dy < drawdown_h {
                        picked_pick = Some(((dy / cs) as usize).min(num_picks.saturating_sub(1)));
                    }
                }
                EditorMode::Thread => {
                    let dx = pos.x - threading_origin.x;
                    if dx >= 0.0 && dx < threading_w {
                        let col = ((dx / cs) as usize).min(num_threads.saturating_sub(1));
                        // Mirror the display column to its warp-end index.
                        picked_thread = Some(num_threads - 1 - col);
                    }
                }
                EditorMode::Edit => {}
            }
        }
    }

    if show_numbers {
        let color = ui.visuals().text_color();
        // Thread numbers sit centered over their column, with 1 on the right.
        // Label end 1 and every `step`-th end, so the numbers never overlap.
        let widest = num_threads.max(1).to_string().len() as f32 * digit_w + 4.0;
        let step = label_step(widest, cs);
        for end in 0..num_threads {
            let n = end + 1;
            if n != 1 && n % step != 0 {
                continue;
            }
            let col = num_threads - 1 - end;
            let x = warp_strip_origin.x + (col as f32 + 0.5) * cs;
            painter.text(
                Pos2::new(x, warp_strip_origin.y - 1.0),
                egui::Align2::CENTER_BOTTOM,
                n.to_string(),
                font.clone(),
                color,
            );
        }
        // Pick numbers sit right of the weft strip, with 1 at the top.
        let step = label_step(label_h, cs);
        for pick in 0..num_picks {
            let n = pick + 1;
            if n != 1 && n % step != 0 {
                continue;
            }
            let y = weft_strip_origin.y + (pick as f32 + 0.5) * cs;
            painter.text(
                Pos2::new(weft_strip_origin.x + strip + 4.0, y),
                egui::Align2::LEFT_CENTER,
                n.to_string(),
                font.clone(),
                color,
            );
        }
    }

    // The cell under the pointer, in loom numbers, for the status bar.
    let hover = response.hover_pos().and_then(|pos| {
        let thread = |col: usize| Some(num_threads - col);
        let mut h = HoverCell::default();
        if let Some((col, _)) = grid::hit_test(warp_strip_origin, num_threads, 1, cs, pos) {
            h.thread = thread(col);
        } else if let Some((col, row)) =
            grid::hit_test(threading_origin, num_threads, shafts, cs, pos)
        {
            h.thread = thread(col);
            h.shaft = Some(shafts - row);
        } else if let Some((col, row)) = grid::hit_test(drawdown_origin, num_threads, num_picks, cs, pos) {
            h.thread = thread(col);
            h.pick = Some(row + 1);
        } else if let Some((col, row)) = grid::hit_test(right_origin, right_cols, num_picks, cs, pos) {
            h.pick = Some(row + 1);
            if use_liftplan {
                h.shaft = Some(col + 1);
            } else {
                h.treadle = Some(col + 1);
            }
        } else if let Some((_, row)) = grid::hit_test(weft_strip_origin, 1, num_picks, cs, pos) {
            h.pick = Some(row + 1);
        } else {
            // Tie-up. For a lift-plan draft, this is the implied direct tie-up.
            let (col, row) = grid::hit_test(tieup_origin, right_cols, shafts, cs, pos)?;
            h.treadle = Some(col + 1);
            h.shaft = Some(shafts - row);
        }
        Some(h)
    });

    DraftResponse {
        modified,
        picked_pick,
        picked_thread,
        hover,
    }
}

/// The smallest "nice" label interval (1, 2, 5, 10, 20, 50 and so on) that
/// leaves room for a label `needed` pixels wide, at `cell` pixels per thread.
fn label_step(needed: f32, cell: f32) -> usize {
    let mut base = 1;
    loop {
        for m in [1, 2, 5] {
            let step = base * m;
            if step as f32 * cell >= needed {
                return step;
            }
        }
        base *= 10;
    }
}

/// If `pos` lands on the warp or weft color strip, paint that end or pick with
/// `paint_color` and return true. Otherwise return false. A click uses this,
/// and so does each sampled point along a drag.
#[allow(clippy::too_many_arguments)]
fn paint_strip(
    draft: &mut DraftState,
    warp_strip_origin: Pos2,
    num_threads: usize,
    weft_strip_origin: Pos2,
    num_picks: usize,
    cs: f32,
    paint_color: usize,
    pos: Pos2,
) -> bool {
    if let Some((col, _)) = grid::hit_test(warp_strip_origin, num_threads, 1, cs, pos) {
        // Mirror the clicked column to its warp-end index (end 1 on the right).
        draft.set_warp_color(num_threads - 1 - col, paint_color);
        true
    } else if let Some((_, row)) = grid::hit_test(weft_strip_origin, 1, num_picks, cs, pos) {
        draft.set_weft_color(row, paint_color);
        true
    } else {
        false
    }
}

/// Draw the drawdown as woven fiber. Each cell draws its two crossing threads,
/// with the raised one on top. The warp runs up and down and the weft runs
/// across. Each strand is round and shaded like a cylinder, with a little fiber
/// texture along its length. `cell` returns
/// `(warp_on_top, warp_color, weft_color)` for each `(col, row)`. When cells
/// are only a few pixels wide, it uses flat fills instead.
#[allow(clippy::too_many_arguments)]
fn render_fabric(
    painter: &egui::Painter,
    origin: Pos2,
    cols: usize,
    rows: usize,
    cs: f32,
    clip: Rect,
    grid_lines: bool,
    cell: impl Fn(usize, usize) -> (bool, Color32, Color32),
) {
    // Keep every cord inside the drawdown. Otherwise the swing and width of the
    // outer rows and columns spill into the panels next to it.
    let area = Rect::from_min_size(origin, Vec2::new(cols as f32 * cs, rows as f32 * cs));
    let clipped = painter.with_clip_rect(area.intersect(clip));
    let painter = &clipped;

    let detailed = cs >= 6.0;
    // Thread thickness as a fraction of the cell. It is thin, so the cloth
    // looks open and the wavy cylinders have room to swing.
    let frac = 0.49;

    if !detailed {
        // Low-detail fallback. Cells are flat in the top color, with no shading.
        for row in 0..rows {
            let y = origin.y + row as f32 * cs;
            if y + cs < clip.min.y || y > clip.max.y {
                continue;
            }
            for col in 0..cols {
                let x = origin.x + col as f32 * cs;
                if x + cs < clip.min.x || x > clip.max.x {
                    continue;
                }
                let (warp_top, warp_c, weft_c) = cell(col, row);
                let c = if warp_top { warp_c } else { weft_c };
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(cs, cs)),
                    0.0,
                    c,
                );
            }
        }
    } else {
        // Every thread is a wavy cylinder. It swings to one side where it rides
        // *over* and to the other side where it passes *under*. This makes the
        // cloth look as if seen at a slight angle from the lower-left. A warp
        // swings right when over and left when under. A weft swings up when
        // over and down when under. At each crossing, the two threads swing
        // opposite ways. We draw in layers so the raised thread ends up on top.
        // First every weft. Then every warp over it. Last, the weft again where
        // it is raised.
        let amp = cs * 0.075; // sideways swing of the undulation
        let hw = (cs * frac * 0.5).max(0.6); // thread half-width
        let sub = ((cs / 4.0) as usize).clamp(2, 6); // smoothing samples per span

        // One clean wavy cord per weft pick. It swings up (-) where it rides
        // over and down (+) where it passes under. depth = max(0, swing) darkens
        // it smoothly wherever it dives under. We build it once and reuse it for
        // the under pass and the clipped redraw on top. So both match exactly.
        let weft_cord = |row: usize| -> (Vec<Pos2>, Vec<f32>) {
            let cy = origin.y + row as f32 * cs + cs * 0.5;
            let along: Vec<f32> = (0..cols)
                .map(|col| origin.x + col as f32 * cs + cs * 0.5)
                .collect();
            let swing: Vec<f32> = (0..cols)
                .map(|col| if cell(col, row).0 { 1.0 } else { -1.0 })
                .collect();
            undulate(
                &along,
                &swing,
                origin.x,
                origin.x + cols as f32 * cs,
                amp,
                sub,
                move |a, off| Pos2::new(a, cy + off),
                |s| s.max(0.0),
            )
        };

        // Pass 1. Every weft pick, laid under everything.
        for row in 0..rows {
            let cy = origin.y + row as f32 * cs + cs * 0.5;
            if cy + cs + amp < clip.min.y || cy - cs - amp > clip.max.y {
                continue;
            }
            let (pts, depth) = weft_cord(row);
            stroke_thread(painter, &pts, &depth, cell(0, row).2, hw);
        }

        // Pass 2. Every warp end, full height, over the weft. It swings right
        // (+) when over and left (-) when under. depth = max(0, -swing).
        for col in 0..cols {
            let cx = origin.x + col as f32 * cs + cs * 0.5;
            if cx + cs + amp < clip.min.x || cx - cs - amp > clip.max.x {
                continue;
            }
            let along: Vec<f32> = (0..rows)
                .map(|row| origin.y + row as f32 * cs + cs * 0.5)
                .collect();
            let swing: Vec<f32> = (0..rows)
                .map(|row| if cell(col, row).0 { 1.0 } else { -1.0 })
                .collect();
            let (pts, depth) = undulate(
                &along,
                &swing,
                origin.y,
                origin.y + rows as f32 * cs,
                amp,
                sub,
                |a, off| Pos2::new(cx + off, a),
                |s| (-s).max(0.0),
            );
            stroke_thread(painter, &pts, &depth, cell(col, 0).1, hw);
        }

        // Pass 3. Put the weft back on top where it is raised. Redraw the *same*
        // clean cord, clipped to its over-cells. The clip keeps it off the warp
        // on each side, so the ends need no special shapes. The shading matches
        // pass 1, so there is no seam.
        for row in 0..rows {
            let cy = origin.y + row as f32 * cs + cs * 0.5;
            if cy + cs + amp < clip.min.y || cy - cs - amp > clip.max.y {
                continue;
            }
            let weft_c = cell(0, row).2;
            let (pts, depth) = weft_cord(row);
            let mut col = 0;
            while col < cols {
                if cell(col, row).0 {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < cols && !cell(col, row).0 {
                    col += 1;
                }
                let x0 = origin.x + start as f32 * cs;
                let x1 = origin.x + col as f32 * cs;
                let run = Rect::from_min_max(
                    Pos2::new(x0, cy - cs - amp),
                    Pos2::new(x1, cy + cs + amp),
                );
                let rp = painter.with_clip_rect(run.intersect(area));
                stroke_thread(&rp, &pts, &depth, weft_c, hw);
            }
        }
    }

    // Final pass. Paint grid lines *over* the finished fabric, so you can still
    // see the draft's cells on top of the woven view.
    if grid_lines {
        for row in 0..rows {
            let y = origin.y + row as f32 * cs;
            if y + cs < clip.min.y || y > clip.max.y {
                continue;
            }
            for col in 0..cols {
                let x = origin.x + col as f32 * cs;
                if x + cs < clip.min.x || x > clip.max.x {
                    continue;
                }
                let cell_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(cs, cs));
                painter.rect_stroke(
                    cell_rect,
                    0.0,
                    egui::Stroke::new(0.5_f32, super::grid::GRID_LINE_COLOR),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}

/// Sample a smooth wavy centerline. `along[i]` is the position of cell center
/// `i` along the run. `swing[i]` is its swing in `[-1, 1]`. `lead` and `tail`
/// are the edge positions where the run starts and ends. They keep the first
/// and last swing. Between two centers, the swing eases with smoothstep. So the
/// slope is zero at every control point and the curve never kinks.
/// `pt(along, offset_px)` places a point. `depth_of(swing)` gives how far under
/// it is. Returns the dense polyline and the depth at each point.
#[allow(clippy::too_many_arguments)]
fn undulate(
    along: &[f32],
    swing: &[f32],
    lead: f32,
    tail: f32,
    amp: f32,
    sub: usize,
    pt: impl Fn(f32, f32) -> Pos2,
    depth_of: impl Fn(f32) -> f32,
) -> (Vec<Pos2>, Vec<f32>) {
    let n = along.len();
    let mut pts = Vec::new();
    let mut dep = Vec::new();
    if n == 0 {
        return (pts, dep);
    }
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let sub = sub.max(1);
    pts.push(pt(lead, amp * swing[0]));
    dep.push(depth_of(swing[0]));
    for i in 0..n - 1 {
        for k in 0..sub {
            let t = k as f32 / sub as f32;
            let a = along[i] + (along[i + 1] - along[i]) * t;
            let s = swing[i] + (swing[i + 1] - swing[i]) * smooth(t);
            pts.push(pt(a, amp * s));
            dep.push(depth_of(s));
        }
    }
    pts.push(pt(along[n - 1], amp * swing[n - 1]));
    dep.push(depth_of(swing[n - 1]));
    pts.push(pt(tail, amp * swing[n - 1]));
    dep.push(depth_of(swing[n - 1]));
    (pts, dep)
}

/// Draw a wavy thread as a lit round cord. `pts` is its centerline. `depth[i]`
/// is how far that point dives *under* a crossing thread. 0 means it rides over
/// or lies on the cloth. 1 means it is deepest under. The body gets darker with
/// depth and loses most of its brightness where it is covered. The core and
/// highlight fade out there too. So the thread seems to sink into shadow as it
/// passes under and gets bright again as it comes back up. A dark sliver on the
/// lower-left and a thin highlight on the upper-right make every cord look
/// round. The light comes from the upper-right, opposite the viewing angle.
fn stroke_thread(painter: &egui::Painter, pts: &[Pos2], depth: &[f32], base: Color32, hw: f32) {
    if pts.len() < 2 {
        return;
    }
    let n = pts.len();
    let w = hw * 2.0;
    let light = Vec2::new(1.0, -1.0) * (hw * 0.45);

    // Colors for each point. The body darkens fast as the cord goes under. The
    // core and highlight fade toward the same dark color. So a covered stretch
    // has no shine, and a lit stretch stays bright.
    let body = |i: usize| shade(base, -0.08 - 0.62 * depth[i]);
    let shadow = |i: usize| shade(base, -0.55 - 0.3 * depth[i]);
    let vis = |i: usize| (1.0 - depth[i]).clamp(0.0, 1.0);
    let core = |i: usize| lerp_color(body(i), base, vis(i));
    let hilite = |i: usize| lerp_color(body(i), shade(base, 0.3), vis(i));

    // A "fat polyline" draws segments with a circle at every vertex. Then sharp
    // bends in the wave round off cleanly and leave no triangle-shaped gaps.
    let fat = |offset: Vec2, width: f32, col: &dyn Fn(usize) -> Color32| {
        let r = width * 0.5;
        for i in 0..n - 1 {
            painter.line_segment(
                [pts[i] + offset, pts[i + 1] + offset],
                egui::Stroke::new(width, lerp_color(col(i), col(i + 1), 0.5)),
            );
        }
        for (i, p) in pts.iter().enumerate() {
            painter.circle_filled(*p + offset, r, col(i));
        }
    };

    fat(-light * 0.6, w, &shadow); // shadow sliver, lower-left
    fat(Vec2::ZERO, w, &body); // body
    fat(light * 0.35, w * 0.55, &core); // lit core, toward the light
    fat(light * 0.75, w * 0.16, &hilite); // thin highlight
}

/// Linear blend from `a` to `b` by `t` in `[0, 1]`.
fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Blend `base` toward white (`t > 0`) or black (`t < 0`) by `|t|`.
fn shade(base: Color32, t: f32) -> Color32 {
    let target = if t >= 0.0 { 255.0 } else { 0.0 };
    let f = t.abs().clamp(0.0, 1.0);
    let mix = |c: u8| (c as f32 + (target - c as f32) * f).round() as u8;
    Color32::from_rgb(mix(base.r()), mix(base.g()), mix(base.b()))
}

/// Draw a glowing insertion line. It has a bright core and a soft halo that
/// fades outward across the line's thin side. Set `vertical` to true for a
/// column boundary. [`highlight_band`] uses strokes for its glow. Here the halo
/// uses *filled* rects instead. So a very thin line fades smoothly and doesn't
/// turn into a stack of hard outlines.
fn highlight_line(painter: &egui::Painter, core: egui::Rect, vertical: bool) {
    // Halo. A few see-through fills, each a little wider across the thin side
    // and fainter than the last. Draw the widest first, so the core lands on top.
    for i in (1..=3u8).rev() {
        let grow = i as f32 * 3.0;
        let alpha = 66u8.saturating_sub((i - 1) * 22); // 66, 44, 22
        let spread = if vertical {
            Vec2::new(grow, 0.0)
        } else {
            Vec2::new(0.0, grow)
        };
        painter.rect_filled(
            core.expand2(spread),
            1.0,
            Color32::from_rgba_unmultiplied(0, 190, 255, alpha),
        );
    }
    // Bright core on top.
    painter.rect_filled(core, 1.0, Color32::from_rgba_unmultiplied(120, 225, 255, 230));
}

/// Draw a glowing highlight band. It puts a soft see-through wash over the
/// cells. A bright outline with a few fading strokes around it makes the glow.
fn highlight_band(painter: &egui::Painter, rect: egui::Rect) {
    // A see-through wash, so the marks underneath still show.
    painter.rect_filled(
        rect,
        2.0,
        Color32::from_rgba_unmultiplied(0, 200, 255, 48),
    );
    // Strokes that fade outward make the glow.
    for i in 0..4u8 {
        let grow = i as f32 * 2.0;
        let alpha = 150u8.saturating_sub(i * 36);
        painter.rect_stroke(
            rect.expand(grow),
            2.0,
            egui::Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(0, 190, 255, alpha)),
            egui::StrokeKind::Outside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::label_step;

    #[test]
    fn label_step_picks_the_smallest_nice_interval_that_fits() {
        assert_eq!(label_step(10.0, 12.0), 1); // big cells get every number
        assert_eq!(label_step(20.0, 12.0), 2);
        assert_eq!(label_step(20.0, 5.0), 5);
        assert_eq!(label_step(20.0, 3.0), 10);
        assert_eq!(label_step(26.0, 1.0), 50);
    }
}
