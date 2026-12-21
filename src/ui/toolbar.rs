// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{self, Ui};

use crate::model::editor::EditorMode;

/// Toolbar actions returned to the app.
pub enum ToolbarAction {
    None,
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    ModeChanged,
}

/// Draw the toolbar. Returns the action the user took.
#[allow(clippy::too_many_arguments)]
pub fn show_toolbar(
    ui: &mut Ui,
    current_mode: &mut EditorMode,
    dirty: bool,
    can_undo: bool,
    can_redo: bool,
    fabric: &mut bool,
    show_grid: &mut bool,
    show_numbers: &mut bool,
) -> ToolbarAction {
    let mut action = ToolbarAction::None;

    ui.horizontal(|ui| {
        if ui.button("New").clicked() {
            action = ToolbarAction::New;
        }
        if ui.button("Open...").clicked() {
            action = ToolbarAction::Open;
        }
        let save_label = if dirty { "Save *" } else { "Save" };
        if ui.button(save_label).clicked() {
            action = ToolbarAction::Save;
        }
        if ui.button("Save As...").clicked() {
            action = ToolbarAction::SaveAs;
        }

        ui.separator();

        if ui
            .add_enabled(can_undo, egui::Button::new("Undo"))
            .on_hover_text("Ctrl+Z")
            .clicked()
        {
            action = ToolbarAction::Undo;
        }
        if ui
            .add_enabled(can_redo, egui::Button::new("Redo"))
            .on_hover_text("Ctrl+Y / Ctrl+Shift+Z")
            .clicked()
        {
            action = ToolbarAction::Redo;
        }

        ui.separator();

        // Mode selector
        for mode in [EditorMode::Edit, EditorMode::Weave, EditorMode::Thread] {
            if ui
                .selectable_label(*current_mode == mode, mode.label())
                .clicked()
            {
                *current_mode = mode;
                action = ToolbarAction::ModeChanged;
            }
        }

        ui.separator();

        // View toggles for fabric view (F), grid lines (G) and numbers (N).
        ui.toggle_value(fabric, "Fabric")
            .on_hover_text("Render the drawdown as woven fiber (F)");
        ui.toggle_value(show_grid, "Grid")
            .on_hover_text("Show the grid lines (G)");
        ui.toggle_value(show_numbers, "Numbers")
            .on_hover_text("Number the threads and picks (N)");
    });

    action
}
