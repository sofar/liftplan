// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// Colors used in the draft grid.
pub const MARK_COLOR: Color32 = Color32::from_rgb(40, 40, 40);
pub const EMPTY_COLOR: Color32 = Color32::from_rgb(200, 200, 200);
pub const GRID_LINE_COLOR: Color32 = Color32::from_rgb(160, 160, 160);

/// Draw a grid of cells with the painter. This uses no widgets.
/// The `filled` callback returns (is_filled, fill_color) for each (col, row).
#[allow(clippy::too_many_arguments)]
pub fn render_grid(
    painter: &Painter,
    origin: Pos2,
    cols: usize,
    rows: usize,
    cell_size: f32,
    clip: Rect,
    grid_lines: bool,
    filled: impl Fn(usize, usize) -> (bool, Color32),
) {
    let cs = cell_size;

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
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(cs, cs));
            let (is_filled, color) = filled(col, row);
            let fill = if is_filled { color } else { EMPTY_COLOR };
            painter.rect_filled(rect, 0.0, fill);
            if grid_lines {
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(0.5_f32, GRID_LINE_COLOR),
                    StrokeKind::Outside,
                );
            }
        }
    }
}

/// Find the grid cell under a pointer position. Returns (col, row) on a hit.
pub fn hit_test(
    origin: Pos2,
    cols: usize,
    rows: usize,
    cell_size: f32,
    pos: Pos2,
) -> Option<(usize, usize)> {
    let dx = pos.x - origin.x;
    let dy = pos.y - origin.y;
    if dx < 0.0 || dy < 0.0 {
        return None;
    }
    let col = (dx / cell_size) as usize;
    let row = (dy / cell_size) as usize;
    if col < cols && row < rows {
        Some((col, row))
    } else {
        None
    }
}
