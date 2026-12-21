// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::PathBuf;

/// UI interaction mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Edit,
    Weave,
    Thread,
}

impl EditorMode {
    pub fn label(&self) -> &'static str {
        match self {
            EditorMode::Edit => "Edit",
            EditorMode::Weave => "Weave",
            EditorMode::Thread => "Thread",
        }
    }
}

/// A short-lived tool that changes the draft's shape. It inserts or deletes a
/// warp end (column), a pick (row), or both. While a tool is active, the draft
/// view highlights the target under the cursor. A click makes the edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StructTool {
    #[default]
    None,
    Insert,
    Delete,
}

/// UI state not saved to file.
#[derive(Debug, Clone)]
pub struct EditorState {
    pub dirty: bool,
    pub current_file: Option<PathBuf>,
    pub cell_size: f32,
    pub mode: EditorMode,
    /// The active insert or delete tool for rows and columns, if any.
    pub struct_tool: StructTool,
    /// Draw the drawdown as woven fiber. When off, it uses flat cells.
    pub fabric_view: bool,
    /// Draw thin grid lines around each cell of the draft.
    pub show_grid: bool,
    /// Label thread numbers above the warp and pick numbers beside the weft.
    pub show_numbers: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState {
            dirty: false,
            current_file: None,
            cell_size: 12.0,
            mode: EditorMode::Edit,
            struct_tool: StructTool::None,
            fabric_view: false,
            show_grid: true,
            show_numbers: false,
        }
    }
}
