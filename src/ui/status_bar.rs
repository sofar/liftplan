// SPDX-License-Identifier: GPL-3.0-or-later
use egui::Ui;

use crate::model::draft::DraftState;
use crate::model::editor::EditorState;
use crate::loom::serial::{LoomMessage, LoomStatus};
use crate::ui::draft_view::HoverCell;

/// Draw the status bar at the bottom.
pub fn show_status_bar(
    ui: &mut Ui,
    draft: &DraftState,
    editor: &EditorState,
    loom_status: &LoomStatus,
    loom_message: Option<&LoomMessage>,
    weave_pick: Option<usize>,
    hover: Option<HoverCell>,
) {
    ui.horizontal(|ui| {
        // File name
        let file_name = editor
            .current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "untitled".to_string());
        let dirty_marker = if editor.dirty { " *" } else { "" };
        ui.label(format!("{}{}", file_name, dirty_marker));

        // Draft title from the [TEXT] section, if there is one.
        if let Some(title) = &draft.wif.title {
            if !title.is_empty() {
                ui.separator();
                ui.label(title);
            }
        }

        ui.separator();
        // Treadles only mean something for a tie-up draft.
        if draft.is_treadled() {
            ui.label(format!(
                "{} shafts | {} treadles",
                draft.wif.shafts, draft.wif.treadles
            ));
        } else {
            ui.label(format!("{} shafts | lift plan", draft.wif.shafts));
        }

        ui.separator();
        ui.label(format!(
            "{} threads | {} picks",
            draft.num_threads(),
            draft.num_picks()
        ));

        if let Some(pick) = weave_pick.filter(|_| draft.num_picks() > 0) {
            ui.separator();
            ui.label(format!("Pick {}/{}", pick + 1, draft.num_picks()));
        }

        // What the pointer is over, for example "Thread 12 · Pick 5".
        if let Some(h) = hover {
            let parts: Vec<String> = [
                h.thread.map(|n| format!("Thread {n}")),
                h.pick.map(|n| format!("Pick {n}")),
                h.treadle.map(|n| format!("Treadle {n}")),
                h.shaft.map(|n| format!("Shaft {n}")),
            ]
            .into_iter()
            .flatten()
            .collect();
            ui.separator();
            ui.label(parts.join(" · "));
        }

        ui.separator();
        ui.label(match loom_status {
            LoomStatus::Disconnected => "Loom: off".to_string(),
            LoomStatus::Connected(target) => format!("Loom: {target}"),
        });
        if let Some(msg) = loom_message {
            if msg.is_error {
                ui.colored_label(ui.visuals().error_fg_color, &msg.text);
            } else {
                ui.label(&msg.text);
            }
        }
    });
}
