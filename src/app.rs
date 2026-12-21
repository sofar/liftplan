// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::loom::cycle::Phase;
use crate::loom::options::{self, OptionSpec, OptionType, OptionValue};
use crate::loom::scripts::{self, LoomScript};
use crate::loom::serial::{self, LoomCommand, LoomEvent, LoomMessage, LoomStatus};
use crate::loom::settings::{self, LoomSettings};
use crate::loom::transport::{ConnTarget, TargetKind};
use crate::model::draft::DraftState;
use crate::model::editor::{EditorMode, EditorState, StructTool};
use crate::model::wif::WifData;
use crate::ui::{draft_view, status_bar, toolbar};
use crate::wif_io::{parser, writer};

/// Allowed range for the draft cell size (zoom), in points.
const CELL_SIZE_RANGE: std::ops::RangeInclusive<f32> = 4.0..=40.0;
/// Cell size (in points) that corresponds to 100% zoom.
const ZOOM_BASE_CELL: f32 = 12.0;
/// Quick-select zoom levels, in percent.
const ZOOM_PRESETS: [u32; 7] = [50, 75, 100, 125, 150, 200, 300];
/// Step applied by the `<` / `>` zoom buttons, in percentage points.
const ZOOM_STEP: u32 = 10;

/// Which native file dialog a background thread should run.
enum DialogKind {
    Open,
    Save,
}

/// An action that would discard unsaved changes, held while the user decides.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PendingAction {
    New,
    Open,
    /// Open the file dropped on the window. Its path is in `dropped_file`.
    OpenDropped,
    Quit,
}

/// The draft a new install opens first: a houndstooth in the icon's colors.
/// The same file is a test fixture, so the tests check that it reads cleanly.
const WELCOME_DRAFT: &str = include_str!("../tests/wif/houndstooth.wif");

/// How long a reconnect waits for the previous loom worker to close its port.
const WORKER_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The path a background file dialog returned (the user did not cancel).
enum FileDialogResult {
    Open(PathBuf),
    Save(PathBuf),
}

pub struct LiftplanApp {
    draft: DraftState,
    editor: EditorState,
    loom_status: LoomStatus,
    loom_cmd_tx: Option<Sender<LoomCommand>>,
    loom_evt_rx: Option<Receiver<LoomEvent>>,
    /// The current (or last, still closing) loom worker thread. A reconnect
    /// waits for it so the new session can open the same port.
    loom_thread: Option<JoinHandle<()>>,
    /// The latest loom/driver message, shown in the status bar.
    loom_message: Option<LoomMessage>,
    /// Handle used by the loom worker to wake the UI when it sends an event,
    /// so arm-up/arm-down are handled even while nobody touches the window.
    egui_ctx: egui::Context,
    available_ports: Vec<String>,
    loom_scripts: Vec<LoomScript>,
    selected_script: usize,
    /// Resolved option values for the selected driver, edited in the config
    /// window. Reset to the driver's defaults when the selection changes.
    config_values: HashMap<String, OptionValue>,
    /// Connection target (serial device or network host/port).
    config_target: ConnTarget,
    /// Which driver index `config_values`/`config_target` were initialized for.
    configured_for: Option<usize>,
    /// Loom settings remembered across runs (driver, port, baud, options).
    loom_settings: LoomSettings,
    show_config_window: bool,
    /// Directory of the last file opened or saved, used to seed file dialogs.
    last_dir: Option<PathBuf>,
    /// Current pick while weaving, always within `0..num_picks` (wraps at the
    /// end of the pattern repeat).
    weave_pick: usize,
    /// Where the connected loom is in its treadle cycle (see `loom::cycle`).
    loom_phase: Phase,
    threading_current: usize,
    /// The palette slot used when painting warp/weft colors in Edit mode.
    active_color: usize,
    /// True when the zoom dropdown is set to "Custom" (show the percent field).
    zoom_custom: bool,
    /// Receiver for a native file dialog running on a background thread, so the
    /// UI thread never blocks on it. `Some` while a dialog is open.
    file_dialog_rx: Option<Receiver<FileDialogResult>>,
    /// The draft cell under the pointer (last frame), for the status bar.
    hover_cell: Option<draft_view::HoverCell>,
    /// A failed open/save, shown in a modal until dismissed.
    file_error: Option<String>,
    /// Undo/redo history of the draft (the `WifData` source of truth). Each
    /// settled edit pushes the prior state onto `undo_stack`. `undo_baseline`
    /// is the state the current edits are measured against.
    undo_stack: Vec<WifData>,
    redo_stack: Vec<WifData>,
    undo_baseline: WifData,
    /// The draft as last opened or saved. The draft is dirty when it differs.
    saved_wif: WifData,
    /// An action waiting on the "unsaved changes" prompt.
    confirm: Option<PendingAction>,
    /// An action to run once the pending Save (dialog) has succeeded.
    after_save: Option<PendingAction>,
    /// A file dropped on the window, waiting to open.
    dropped_file: Option<PathBuf>,
    /// Set once the user agrees to quit, so the next close goes through.
    allow_close: bool,
    /// The window title last sent to the window, so it is only sent again
    /// when it changes.
    window_title: String,
}

/// Maximum number of undo steps retained.
const UNDO_LIMIT: usize = 200;

impl LiftplanApp {
    /// Start the app. If `file` is given, open it. Otherwise reopen the last
    /// file from the previous run.
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        let wif = WifData::new_default();
        let draft = DraftState::new(wif);
        let undo_baseline = draft.wif.clone();
        let saved_wif = draft.wif.clone();
        let mut app = LiftplanApp {
            draft,
            editor: EditorState::default(),
            loom_status: LoomStatus::default(),
            loom_cmd_tx: None,
            loom_evt_rx: None,
            loom_thread: None,
            loom_message: None,
            egui_ctx: cc.egui_ctx.clone(),
            available_ports: Vec::new(),
            loom_scripts: scripts::discover(),
            selected_script: 0,
            config_values: HashMap::new(),
            config_target: ConnTarget::default(),
            configured_for: None,
            loom_settings: LoomSettings::load(),
            show_config_window: false,
            last_dir: None,
            weave_pick: 0,
            loom_phase: Phase::default(),
            threading_current: 0,
            active_color: 1,
            zoom_custom: false,
            file_dialog_rx: None,
            file_error: None,
            hover_cell: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_baseline,
            saved_wif,
            confirm: None,
            after_save: None,
            dropped_file: None,
            allow_close: false,
            window_title: String::new(),
        };
        // Select the driver used last time, if it is still available. Its
        // saved port and options get applied by sync_config_defaults.
        if let Some(name) = &app.loom_settings.driver {
            if let Some(i) = app.loom_scripts.iter().position(|s| &s.name == name) {
                app.selected_script = i;
            }
        }
        app.sync_config_defaults();
        // Start from the houndstooth sample. Then open the file named on the
        // command line, or else the last file worked on, if it still exists.
        // A file that won't open shows an error and leaves the sample open.
        app.load_welcome_draft();
        if let Some(path) = file.or_else(Self::load_last_file) {
            app.open_file(path);
        }
        app
    }

    /// Show the houndstooth sample draft. This is what a new install opens
    /// first. It has no file name, so Save asks where to put it.
    fn load_welcome_draft(&mut self) {
        match parser::parse_wif(WELCOME_DRAFT) {
            Ok(wif) => {
                self.draft = DraftState::new(wif);
                self.saved_wif = self.draft.wif.clone();
                self.editor.dirty = false;
                self.reset_history();
            }
            // The tests check that it parses, so this should never happen.
            // If it does, the plain-weave draft stays open.
            Err(e) => log::error!("Built-in sample draft: {e:#}"),
        }
    }

    /// Path to the small state file that records the last opened/saved file, so
    /// it can be reopened on the next launch. `None` if no config dir is known.
    fn state_file() -> Option<PathBuf> {
        Some(settings::config_dir()?.join("last_file"))
    }

    /// Record the current file as the "last file" for the next launch.
    fn remember_last_file(&self) {
        let Some(path) = &self.editor.current_file else {
            return;
        };
        let Some(state) = Self::state_file() else {
            return;
        };
        if let Some(parent) = state.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&state, path.to_string_lossy().as_bytes()) {
            log::warn!("Could not record last file in {}: {e}", state.display());
        }
    }

    /// The last opened/saved file, if the state file names one that still exists.
    fn load_last_file() -> Option<PathBuf> {
        let contents = std::fs::read_to_string(Self::state_file()?).ok()?;
        let path = PathBuf::from(contents.trim());
        path.is_file().then_some(path)
    }

    /// Reset the undo history to the current draft (after New/Open).
    fn reset_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_baseline = self.draft.wif.clone();
    }

    /// Whether two drafts weave the same sheds. Colors, metrics and text are
    /// ignored. If this is false, the change affects what the loom lifts.
    fn same_weave(a: &WifData, b: &WifData) -> bool {
        a.shafts == b.shafts
            && a.rising_shed == b.rising_shed
            && a.threading == b.threading
            && a.tieup == b.tieup
            && a.treadling == b.treadling
            && a.liftplan == b.liftplan
    }

    /// Record an undo checkpoint once an edit has settled. This runs at the end
    /// of each frame. If the draft changed since the baseline, and no mouse
    /// button is held, push the prior state and start a new baseline. Waiting
    /// for the button to come up turns a whole drag into one undo step.
    fn capture_undo(&mut self, ctx: &egui::Context) {
        if self.draft.wif == self.undo_baseline {
            return;
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return; // wait for the drag/click to finish
        }
        self.undo_stack.push(self.undo_baseline.clone());
        if self.undo_stack.len() > UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        let prev = std::mem::replace(&mut self.undo_baseline, self.draft.wif.clone());
        // If the sheds changed, the loom's latched data may be out of date.
        // For example, rising shed was toggled or the draft resized while
        // weaving. Reload like a jump. A color or metadata edit leaves the
        // loom alone.
        if !Self::same_weave(&prev, &self.draft.wif) {
            self.reposition();
        }
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.draft.wif.clone());
            self.restore_draft(prev);
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.draft.wif.clone());
            self.restore_draft(next);
        }
    }

    /// Replace the draft with a history state and re-derive everything that
    /// depends on it (pattern, baseline, navigation cursors, loaded shed).
    fn restore_draft(&mut self, wif: WifData) {
        self.draft.wif = wif;
        self.draft.recompute_pattern();
        self.undo_baseline = self.draft.wif.clone();
        self.reposition();
    }

    /// Open a native file dialog on a background thread (rfd's dialog blocks, so
    /// running it on the UI thread freezes the window). The chosen path is
    /// delivered back through `file_dialog_rx` and handled in `update`.
    fn spawn_file_dialog(&mut self, kind: DialogKind) {
        if self.file_dialog_rx.is_some() {
            return; // a dialog is already open
        }
        let dir = self.last_dir.clone();
        // Seed the Save dialog with the current file's name, else a placeholder.
        let default_name = self
            .editor
            .current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "untitled.wif".to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().add_filter("WIF files", &["wif"]);
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            let result = match kind {
                DialogKind::Open => dialog.pick_file().map(FileDialogResult::Open),
                DialogKind::Save => dialog
                    .set_file_name(default_name)
                    .save_file()
                    .map(FileDialogResult::Save),
            };
            if let Some(result) = result {
                let _ = tx.send(result);
            }
            // On cancel the sender drops, which the UI side reads as "closed".
        });
        self.file_dialog_rx = Some(rx);
    }

    /// Check on a pending file dialog. Apply its result once the user has chosen.
    fn poll_file_dialog(&mut self) {
        let Some(rx) = &self.file_dialog_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(FileDialogResult::Open(path)) => {
                self.file_dialog_rx = None;
                self.open_file(path);
            }
            Ok(FileDialogResult::Save(path)) => {
                self.file_dialog_rx = None;
                self.save_file(path);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                // Dialog closed without a selection (cancelled), which also
                // cancels whatever was waiting on that save.
                self.file_dialog_rx = None;
                self.after_save = None;
            }
        }
    }

    /// Current zoom as a percentage of [`ZOOM_BASE_CELL`].
    fn zoom_percent(&self) -> u32 {
        (self.editor.cell_size / ZOOM_BASE_CELL * 100.0).round() as u32
    }

    /// Set the zoom from a percentage, clamped to the allowed cell-size range.
    fn set_zoom_percent(&mut self, pct: u32) {
        let size = pct as f32 / 100.0 * ZOOM_BASE_CELL;
        self.editor.cell_size =
            size.clamp(*CELL_SIZE_RANGE.start(), *CELL_SIZE_RANGE.end());
    }

    /// The min/max zoom percentages implied by the cell-size range.
    fn zoom_bounds() -> (u32, u32) {
        (
            (*CELL_SIZE_RANGE.start() / ZOOM_BASE_CELL * 100.0).round() as u32,
            (*CELL_SIZE_RANGE.end() / ZOOM_BASE_CELL * 100.0).round() as u32,
        )
    }

    /// Arm `tool`, or disarm it if it is already the active structural tool.
    fn toggle_struct_tool(&mut self, tool: StructTool) {
        self.editor.struct_tool = if self.editor.struct_tool == tool {
            StructTool::None
        } else {
            tool
        };
    }

    /// Cell size that fits the whole draft within `avail` (the central panel's
    /// inner size), clamped to the zoom range. This copies the draft view's
    /// layout. There is a 1-cell color strip on two sides, the threading plus
    /// tie-up / lift-plan columns, and a small `gap` between quadrants.
    fn fit_cell_size(&self, avail: egui::Vec2) -> f32 {
        const GAP: f32 = 4.0;
        let right_cols = if self.draft.is_treadled() {
            self.draft.wif.treadles
        } else {
            self.draft.wif.shafts
        };
        let cols = (self.draft.num_threads() + right_cols + 1).max(1) as f32;
        let rows = (1 + self.draft.wif.shafts + self.draft.num_picks()).max(1) as f32;
        let cs_w = (avail.x - 2.0 * GAP) / cols;
        let cs_h = (avail.y - 2.0 * GAP) / rows;
        cs_w
            .min(cs_h)
            .clamp(*CELL_SIZE_RANGE.start(), *CELL_SIZE_RANGE.end())
    }

    /// Remember the folder a file was opened from or saved to.
    fn remember_dir(&mut self, path: &std::path::Path) {
        if let Some(parent) = path.parent() {
            self.last_dir = Some(parent.to_path_buf());
        }
    }

    /// Make `config_values`/`config_target` belong to the selected driver.
    /// Its saved settings win over its defaults. When the selection changes,
    /// the previous driver's settings are kept, so switching back restores them.
    fn sync_config_defaults(&mut self) {
        if self.configured_for == Some(self.selected_script) {
            return;
        }
        self.stash_loom_settings();
        if let Some(script) = self.loom_scripts.get(self.selected_script) {
            let (target, values) = self
                .loom_settings
                .apply(&script.name, options::defaults(&script.options));
            self.config_target = target;
            self.config_values = values;
            self.configured_for = Some(self.selected_script);
        }
    }

    /// Copy the configured driver's current settings into `loom_settings`.
    fn stash_loom_settings(&mut self) {
        let Some(script) = self.configured_for.and_then(|i| self.loom_scripts.get(i)) else {
            return;
        };
        self.loom_settings.driver = Some(script.name.clone());
        self.loom_settings.drivers.insert(
            script.name.clone(),
            settings::DriverSettings {
                target: self.config_target.clone(),
                values: self.config_values.clone(),
            },
        );
    }

    /// Record the current loom settings and write them to disk.
    fn save_loom_settings(&mut self) {
        self.stash_loom_settings();
        self.loom_settings.save();
    }

    fn open_file(&mut self, path: PathBuf) {
        match parser::read_wif_file(&path) {
            Ok(wif) => {
                self.draft = DraftState::new(wif);
                self.remember_dir(&path);
                self.editor.current_file = Some(path);
                self.saved_wif = self.draft.wif.clone();
                self.editor.dirty = false;
                // A newly opened project always starts in Edit mode.
                self.editor.mode = EditorMode::Edit;
                self.weave_pick = 0;
                self.threading_current = 0;
                self.reset_history();
                self.remember_last_file();
                self.reposition();
            }
            Err(e) => {
                // Tell the user. The previous file stays open, and Save still
                // writes to it. The user needs to know that.
                log::error!("Failed to open WIF: {:#}", e);
                self.file_error = Some(format!(
                    "Could not open {}:\n{e:#}\n\nThe previous pattern is still open.",
                    path.display()
                ));
            }
        }
    }

    fn save_file(&mut self, mut path: PathBuf) {
        // Add a .wif extension when the dialog returned a bare name.
        if path.extension().is_none() {
            path.set_extension("wif");
        }
        let content = writer::write_wif(&self.draft.wif);
        match std::fs::write(&path, &content) {
            Ok(()) => {
                self.remember_dir(&path);
                self.editor.current_file = Some(path);
                self.saved_wif = self.draft.wif.clone();
                self.editor.dirty = false;
                self.remember_last_file();
                if let Some(action) = self.after_save.take() {
                    self.run_action(action);
                }
            }
            Err(e) => {
                self.after_save = None;
                log::error!("Failed to save file: {}", e);
                self.file_error = Some(format!("Could not save {}:\n{e}", path.display()));
            }
        }
    }

    fn new_pattern(&mut self) {
        self.draft = DraftState::new(WifData::new_default());
        self.editor.current_file = None;
        self.saved_wif = self.draft.wif.clone();
        self.editor.dirty = false;
        self.editor.mode = EditorMode::Edit;
        self.weave_pick = 0;
        self.threading_current = 0;
        self.reset_history();
        self.reposition();
    }

    /// Why Connect cannot be used right now, if it can't.
    fn connect_blocker(&self) -> Option<&'static str> {
        let Some(script) = self.loom_scripts.get(self.selected_script) else {
            return Some("No loom drivers found.");
        };
        (script.transport.target() == TargetKind::Device && self.config_target.device.is_empty())
            .then_some("Choose a serial device in Configure… first.")
    }

    fn connect_loom(&mut self) {
        if let Some(why) = self.connect_blocker() {
            self.loom_message = Some(LoomMessage { text: why.into(), is_error: true });
            return;
        }
        let Some(script) = self.loom_scripts.get(self.selected_script) else {
            return;
        };
        let transport = script.transport;
        let script_source = script.source.clone();
        let script_name = script.name.clone();

        // Remember these settings for the next launch.
        self.sync_config_defaults();
        self.save_loom_settings();

        // End any existing session. Then wait a short time for its worker to
        // close the port. Only one user can open a serial port at a time. If
        // the old worker still holds it, reopening fails with "busy".
        self.disconnect_loom();
        if let Some(old) = self.loom_thread.take() {
            let start = Instant::now();
            while !old.is_finished() && start.elapsed() < WORKER_CLOSE_TIMEOUT {
                std::thread::sleep(Duration::from_millis(10));
            }
            if !old.is_finished() {
                log::warn!("Previous loom session is still closing. Connecting anyway.");
            }
        }
        self.loom_message = None;

        let worker = serial::spawn_loom_worker(
            transport,
            self.config_target.clone(),
            self.config_values.clone(),
            script_source,
            script_name,
            {
                let ctx = self.egui_ctx.clone();
                move || ctx.request_repaint()
            },
        );
        self.loom_cmd_tx = Some(worker.cmd_tx);
        self.loom_evt_rx = Some(worker.evt_rx);
        self.loom_thread = Some(worker.thread);
    }

    /// Ask the driver to re-run its reset (handshake) sequence. The loom then
    /// needs a fresh treadle cycle before it holds the current shed again.
    fn reset_loom(&mut self) {
        if let Some(tx) = &self.loom_cmd_tx {
            let _ = tx.send(LoomCommand::Reset);
            self.reposition();
        }
    }

    /// The raised shafts for the step `ahead` steps past the current one
    /// (0 = the current pick or thread), which depends on the active mode.
    fn shed_at(&self, ahead: usize) -> std::collections::BTreeSet<usize> {
        use std::collections::BTreeSet;
        match self.editor.mode {
            EditorMode::Weave => {
                let picks = self.draft.num_picks();
                if picks == 0 {
                    return BTreeSet::new();
                }
                let idx = (self.weave_pick + ahead) % picks;
                self.draft.pattern.get(idx).cloned().unwrap_or_default()
            }
            EditorMode::Thread => {
                // Threading starts at end 1 (the right-most) and moves left.
                // Past the last end, nothing is raised.
                let mut set = BTreeSet::new();
                let t = self.threading_current + ahead;
                if t < self.draft.num_threads() {
                    set.insert(self.draft.wif.threading[t]);
                }
                set
            }
            EditorMode::Edit => BTreeSet::new(),
        }
    }

    /// Load the shed the driver sends at the next arm-down, if connected. The
    /// Lua driver pulls it (with `loom:shafts`) and encodes it. How far ahead of
    /// the display it is comes from the treadle cycle (see `loom::cycle`).
    fn load_next_shed(&self) {
        if let Some(tx) = &self.loom_cmd_tx {
            let shed = self.shed_at(self.loom_phase.load_ahead());
            let _ = tx.send(LoomCommand::SetShed(shed));
        }
    }

    /// The position was moved by hand, or the draft changed. Keep the cursors
    /// in range, and since the loom already holds data for the old position,
    /// require another reset cycle to load the new one.
    fn reposition(&mut self) {
        let picks = self.draft.num_picks();
        self.weave_pick = if picks > 0 { self.weave_pick % picks } else { 0 };
        self.threading_current = self
            .threading_current
            .min(self.draft.num_threads().saturating_sub(1));
        self.loom_phase = Phase::default();
        self.load_next_shed();
    }

    /// Move one step forward. In Weave mode this is the next pick, which wraps
    /// into the next repeat. In Thread mode this is the next thread. Threads
    /// go leftward from end 1 (the right-most) and stop at the last end.
    fn advance_position(&mut self) {
        match self.editor.mode {
            EditorMode::Weave => {
                let picks = self.draft.num_picks();
                if picks > 0 {
                    self.weave_pick = (self.weave_pick + 1) % picks;
                }
            }
            EditorMode::Thread => {
                let last = self.draft.num_threads().saturating_sub(1);
                self.threading_current = (self.threading_current + 1).min(last);
            }
            EditorMode::Edit => {}
        }
    }

    fn disconnect_loom(&mut self) {
        if let Some(tx) = self.loom_cmd_tx.take() {
            let _ = tx.send(LoomCommand::Disconnect);
        }
        self.loom_evt_rx = None;
        self.loom_status = LoomStatus::Disconnected;
    }

    fn drain_loom_events(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.loom_evt_rx else {
            return;
        };
        // Collect first so handlers may borrow `self` mutably.
        let events: Vec<LoomEvent> = rx.try_iter().collect();
        for event in events {
            match event {
                LoomEvent::Connected(port) => {
                    self.loom_status = LoomStatus::Connected(port);
                    // The loom's latched data is stale until a reset cycle.
                    self.loom_phase = Phase::default();
                    self.load_next_shed();
                }
                LoomEvent::Disconnected => {
                    // Any error that led here stays in `loom_message`.
                    self.loom_status = LoomStatus::Disconnected;
                    self.loom_cmd_tx = None;
                    self.loom_evt_rx = None;
                    ctx.request_repaint();
                    return;
                }
                LoomEvent::Error(e) => {
                    // The session keeps running. Only Disconnected ends it.
                    log::warn!("Loom: {e}");
                    self.loom_message = Some(LoomMessage { text: e, is_error: true });
                }
                LoomEvent::Status(s) => {
                    log::info!("Loom: {s}");
                    self.loom_message = Some(LoomMessage { text: s, is_error: false });
                }
                LoomEvent::TestPassed => {
                    log::info!("Loom self-test passed");
                    self.loom_message =
                        Some(LoomMessage { text: "Self-test passed".into(), is_error: false });
                }
                LoomEvent::TestFailed => {
                    log::warn!("Loom self-test failed");
                    self.loom_message =
                        Some(LoomMessage { text: "Loom self-test failed".into(), is_error: true });
                }
                LoomEvent::ArmDown => {
                    // The driver already sent the loaded shed. Only the phase
                    // changes, and with it the display.
                    self.loom_phase.arm_down();
                }
                LoomEvent::ArmUp => {
                    let was_reset = self.loom_phase.needs_reset();
                    if self.loom_phase.arm_up() {
                        self.advance_position();
                    } else if was_reset && !self.loom_phase.needs_reset() {
                        log::info!("Loom reset. Ready to weave.");
                    }
                    self.load_next_shed();
                }
            }
            ctx.request_repaint();
        }
    }

    /// Show the open file in the window title, for example
    /// "*houndstooth.wif - Liftplan". The star means there are unsaved changes.
    fn update_window_title(&mut self, ctx: &egui::Context) {
        let name = self
            .editor
            .current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string());
        let star = if self.editor.dirty { "*" } else { "" };
        let title = format!("{star}{name} - Liftplan");
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// Run `action` now, or first ask about unsaved changes.
    fn request(&mut self, action: PendingAction) {
        if self.editor.dirty {
            self.confirm = Some(action);
        } else {
            self.run_action(action);
        }
    }

    /// Carry out an action that may discard the current draft.
    fn run_action(&mut self, action: PendingAction) {
        match action {
            PendingAction::New => self.new_pattern(),
            PendingAction::Open => self.spawn_file_dialog(DialogKind::Open),
            PendingAction::OpenDropped => {
                if let Some(path) = self.dropped_file.take() {
                    self.open_file(path);
                }
            }
            PendingAction::Quit => {
                self.allow_close = true;
                self.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// "Unsaved changes" modal: Save (then continue), Discard, or Cancel.
    fn ui_unsaved_prompt(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm else {
            return;
        };
        let what = match action {
            PendingAction::New => "starting a new pattern",
            PendingAction::Open | PendingAction::OpenDropped => "opening another file",
            PendingAction::Quit => "quitting",
        };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let response = egui::Modal::new(egui::Id::new("unsaved_prompt")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("Unsaved changes");
            ui.add_space(8.0);
            ui.label(format!("Save your changes to this pattern before {what}?"));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                save = ui.button("Save").clicked();
                discard = ui.button("Discard").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel || response.should_close() {
            self.confirm = None;
        } else if discard {
            self.confirm = None;
            self.run_action(action);
        } else if save {
            self.confirm = None;
            self.after_save = Some(action);
            match self.editor.current_file.clone() {
                // save_file runs the action once the write succeeded.
                Some(path) => self.save_file(path),
                None => self.spawn_file_dialog(DialogKind::Save),
            }
        }
    }

    /// Modal reporting a failed open/save, until dismissed.
    fn ui_file_error(&mut self, ctx: &egui::Context) {
        let Some(msg) = &self.file_error else {
            return;
        };
        let mut close = false;
        let response = egui::Modal::new(egui::Id::new("file_error")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("File error");
            ui.add_space(8.0);
            ui.label(msg);
            ui.add_space(12.0);
            close = ui.button("OK").clicked();
        });
        if close || response.should_close() {
            self.file_error = None;
        }
    }

    /// Modal shown after connecting, until the reset treadle cycle completes.
    fn ui_reset_prompt(&mut self, ctx: &egui::Context) {
        // Only weaving needs the prompt. In other modes the reset stays
        // pending, and a treadle cycle still completes it. Switching to Weave
        // shows the prompt.
        if !self.loom_phase.needs_reset()
            || self.editor.mode != EditorMode::Weave
            || !matches!(self.loom_status, LoomStatus::Connected(_))
        {
            return;
        }
        let mut disconnect = false;
        egui::Modal::new(egui::Id::new("loom_reset_prompt")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading("Reset the loom");
            ui.add_space(8.0);
            if self.loom_phase == (Phase::NeedsReset { pressed: true }) {
                ui.label("Now release the treadle.");
            } else {
                ui.label(
                    "Press the treadle once and release it, without weaving. \
                     This loads the current pick into the loom.",
                );
            }
            ui.add_space(12.0);
            if ui.button("Disconnect").clicked() {
                disconnect = true;
            }
        });
        if disconnect {
            self.disconnect_loom();
        }
    }

    /// Render one configurable option as the widget its type calls for.
    fn render_option(ui: &mut egui::Ui, spec: &OptionSpec, values: &mut HashMap<String, OptionValue>) {
        let value = values
            .entry(spec.key.clone())
            .or_insert_with(|| spec.default.clone());
        ui.horizontal(|ui| {
            ui.label(&spec.label);
            match value {
                OptionValue::Number(n) => {
                    let mut dv = egui::DragValue::new(n);
                    if let OptionType::Number { min, max } = spec.ty {
                        if min.is_some() || max.is_some() {
                            dv = dv.range(min.unwrap_or(f64::MIN)..=max.unwrap_or(f64::MAX));
                        }
                    }
                    ui.add(dv);
                }
                OptionValue::Bool(b) => {
                    ui.checkbox(b, "");
                }
                OptionValue::Text(s) => {
                    ui.text_edit_singleline(s);
                }
                OptionValue::Enum(cur) => {
                    if let OptionType::Enum { choices } = &spec.ty {
                        egui::ComboBox::from_id_salt(&spec.key)
                            .selected_text(cur.clone())
                            .show_ui(ui, |ui| {
                                for choice in choices {
                                    ui.selectable_value(cur, choice.clone(), choice);
                                }
                            });
                    }
                }
            }
        });
    }

    /// The config popup: connection target plus the driver's declared options.
    fn ui_config_window(&mut self, ctx: &egui::Context) {
        if !self.show_config_window {
            return;
        }
        let Some(script) = self.loom_scripts.get(self.selected_script) else {
            return;
        };
        let transport = script.transport;
        let name = script.name.clone();
        let specs = script.options.clone();

        let mut open = true;
        egui::Window::new(format!("Configure {name}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                // Connection target depends on the transport.
                match transport.target() {
                    TargetKind::Device => {
                        ui.horizontal(|ui| {
                            ui.label("Device:");
                            let shown = if self.config_target.device.is_empty() {
                                "—".to_string()
                            } else {
                                self.config_target.device.clone()
                            };
                            egui::ComboBox::from_id_salt("loom_device")
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for port in &self.available_ports {
                                        ui.selectable_value(
                                            &mut self.config_target.device,
                                            port.clone(),
                                            port,
                                        );
                                    }
                                });
                            if ui.button("Refresh").clicked() {
                                self.available_ports = serial::list_ports();
                            }
                        });
                        if self.available_ports.is_empty() {
                            ui.label("No serial ports found. Click Refresh.");
                        }
                    }
                    TargetKind::HostPort => {
                        ui.horizontal(|ui| {
                            ui.label("Host:");
                            ui.text_edit_singleline(&mut self.config_target.host);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Port:");
                            ui.add(egui::DragValue::new(&mut self.config_target.port).range(1..=65535));
                        });
                    }
                }

                if !specs.is_empty() {
                    ui.separator();
                    for spec in &specs {
                        Self::render_option(ui, spec, &mut self.config_values);
                    }
                }
            });
        self.show_config_window = open;
    }

    /// Zoom control. It has `<` / `>` step buttons around a dropdown of preset
    /// levels plus "Custom". Picking Custom shows a percent field for any value.
    /// The field also shows for any zoom that is off the presets, for example
    /// after Ctrl+scroll.
    fn ui_zoom_section(&mut self, ui: &mut egui::Ui) {
        let (min_pct, max_pct) = Self::zoom_bounds();
        let pct = self.zoom_percent();
        let is_preset = ZOOM_PRESETS.contains(&pct);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label("Zoom");

            if ui.add_enabled(pct > min_pct, egui::Button::new("<")).clicked() {
                self.set_zoom_percent(pct.saturating_sub(ZOOM_STEP).max(min_pct));
                self.zoom_custom = !ZOOM_PRESETS.contains(&self.zoom_percent());
            }

            let selected = if is_preset && !self.zoom_custom {
                format!("{pct}%")
            } else {
                "Custom".to_string()
            };
            egui::ComboBox::from_id_salt("zoom_combo")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for preset in ZOOM_PRESETS {
                        if ui.selectable_label(is_preset && pct == preset, format!("{preset}%")).clicked() {
                            self.set_zoom_percent(preset);
                            self.zoom_custom = false;
                        }
                    }
                    ui.separator();
                    if ui.selectable_label(self.zoom_custom || !is_preset, "Custom…").clicked() {
                        self.zoom_custom = true;
                    }
                });

            if ui.add_enabled(pct < max_pct, egui::Button::new(">")).clicked() {
                self.set_zoom_percent((pct + ZOOM_STEP).min(max_pct));
                self.zoom_custom = !ZOOM_PRESETS.contains(&self.zoom_percent());
            }
        });

        // Custom percent entry, shown when the zoom isn't a clean preset.
        if self.zoom_custom || !is_preset {
            ui.horizontal(|ui| {
                let mut v = self.zoom_percent();
                if ui
                    .add(egui::DragValue::new(&mut v).range(min_pct..=max_pct).suffix("%"))
                    .on_hover_text("Ctrl + scroll over the draft also zooms")
                    .changed()
                {
                    self.set_zoom_percent(v);
                    self.zoom_custom = true;
                }
            });
        }
    }

    /// Size controls for shafts, treadles, warp ends and picks. Each can be
    /// changed at any time with the `<`/`>` step buttons or the value box.
    /// Growing adds empty ends/picks. It never copies the last one. Shrinking
    /// drops them from the end and keeps the rest of the pattern.
    fn ui_size_section(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("size_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                if let Some(n) = Self::size_row(ui, "Shafts", self.draft.wif.shafts, 2, 40, true) {
                    self.resize_shafts(n);
                }

                // Treadles are only meaningful for a floor-loom (tie-up) draft.
                let has_tieup = !self.draft.wif.tieup.is_empty();
                if let Some(n) =
                    Self::size_row(ui, "Treadles", self.draft.wif.treadles, 2, 40, has_tieup)
                {
                    self.resize_treadles(n);
                }

                if let Some(n) =
                    Self::size_row(ui, "Warp ends", self.draft.num_threads(), 1, 2000, true)
                {
                    self.draft.resize_threads(n);
                    self.threading_current = self.threading_current.min(n.saturating_sub(1));
                    self.editor.dirty = true;
                }

                if let Some(n) =
                    Self::size_row(ui, "Picks", self.draft.num_picks(), 1, 2000, true)
                {
                    self.draft.resize_picks(n);
                    self.editor.dirty = true;
                }
            });
    }

    /// Structural editing. Arm an Insert or Delete tool, then click in the
    /// draft to add/remove a warp end (column) or pick (row). Clicking in the
    /// pattern area does both at once. The tool under the cursor glows. Insert
    /// snaps to the nearest boundary and blends between its neighbors.
    fn ui_structure_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Structure:");
            if ui
                .selectable_label(self.editor.struct_tool == StructTool::Insert, "Insert")
                .on_hover_text("Insert a row/column (key: I). Click a boundary in the draft.")
                .clicked()
            {
                self.toggle_struct_tool(StructTool::Insert);
            }
            if ui
                .selectable_label(self.editor.struct_tool == StructTool::Delete, "Delete")
                .on_hover_text("Delete a row/column (key: Delete). Click one in the draft.")
                .clicked()
            {
                self.toggle_struct_tool(StructTool::Delete);
            }
        });
        let hint = match self.editor.struct_tool {
            StructTool::Insert => {
                "Insert armed: click between two ends/picks (both in the pattern). Esc to stop."
            }
            StructTool::Delete => {
                "Delete armed: click an end/pick (both in the pattern). Esc to stop."
            }
            StructTool::None => "Pick a tool, then click in the draft. Hover over the pattern to act on both axes.",
        };
        ui.label(egui::RichText::new(hint).small().weak());
    }

    /// One size row: a label, a `<` decrement, a value box, and a `>` increment,
    /// all clamped to `min..=max`. Returns the new value when it changed.
    fn size_row(
        ui: &mut egui::Ui,
        label: &str,
        value: usize,
        min: usize,
        max: usize,
        enabled: bool,
    ) -> Option<usize> {
        // Never clamp a value that is already past `max`. This can happen when
        // a lift plan is converted to many treadles. egui would report the
        // clamp as an edit, and the caller would cut the draft short.
        let max = max.max(value);
        let mut new = value;
        ui.label(label);
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ui.add_enabled(value > min, egui::Button::new("<")).clicked() {
                    new = value - 1;
                }
                let mut v = value;
                if ui.add(egui::DragValue::new(&mut v).range(min..=max)).changed() {
                    new = v;
                }
                if ui.add_enabled(value < max, egui::Button::new(">")).clicked() {
                    new = value + 1;
                }
            });
        });
        ui.end_row();
        (new != value).then_some(new)
    }

    /// Set the shaft count, clamping threading and tie-up to the new range.
    fn resize_shafts(&mut self, shafts: usize) {
        self.draft.wif.shafts = shafts;
        // Ends past the new last shaft move onto it. Unthreaded ends (0) stay.
        for t in &mut self.draft.wif.threading {
            *t = (*t).min(shafts);
        }
        for set in self.draft.wif.liftplan.iter_mut() {
            set.retain(|&s| s <= shafts);
        }
        self.draft.wif.tieup.retain(|_, v| {
            v.retain(|&s| s <= shafts);
            true
        });
        self.draft.recompute_pattern();
        self.editor.dirty = true;
    }

    /// Set the treadle count, clamping treadling and tie-up to the new range.
    fn resize_treadles(&mut self, treadles: usize) {
        self.draft.wif.treadles = treadles;
        // Treadles past the new last one move onto it. Picks with no treadle
        // stay empty.
        for set in &mut self.draft.wif.treadling {
            *set = set.iter().map(|&t| t.min(treadles)).collect();
        }
        self.draft.wif.tieup.retain(|&k, _| k <= treadles);
        self.draft.recompute_pattern();
        self.editor.dirty = true;
    }

    /// The Colors section. It shows a 16-slot palette you can edit, the active
    /// paint color, and the default warp/weft colors. To color one end or pick,
    /// click the strips along the draft in Edit mode.
    fn ui_colors_section(&mut self, ui: &mut egui::Ui) {
        ui.heading("Colors");

        // The palette is 16 swatches in two rows of 8. Click a swatch to make
        // it the active paint color. The picker below changes the selected slot.
        ui.label("Palette");
        let per_row = 8;
        let rows = WifData::PALETTE_SIZE.div_ceil(per_row);
        for row in 0..rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for col in 0..per_row {
                    let idx = row * per_row + col + 1;
                    let color = self.draft.wif.normalize_color(idx);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(18.0, 18.0),
                        egui::Sense::click(),
                    );
                    ui.painter().rect_filled(rect, 2.0, color);
                    if idx == self.active_color {
                        ui.painter().rect_stroke(
                            rect.expand(1.0),
                            2.0,
                            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0, 200, 255)),
                            egui::StrokeKind::Outside,
                        );
                    } else {
                        ui.painter().rect_stroke(
                            rect,
                            2.0,
                            egui::Stroke::new(0.5_f32, egui::Color32::from_rgb(90, 90, 90)),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if resp.clicked() {
                        self.active_color = idx;
                    }
                    resp.on_hover_text(format!("Color {idx}"));
                }
            });
        }

        // Reprogram the selected slot.
        ui.horizontal(|ui| {
            ui.label(format!("Edit color {}:", self.active_color));
            let mut rgb = self.draft.wif.palette_rgb(self.active_color);
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                self.draft.wif.set_palette_rgb(self.active_color, rgb);
                self.editor.dirty = true;
            }
        });

        ui.add_space(4.0);

        // Default warp/weft colors (used by ends/picks without an explicit one).
        egui::Grid::new("default_colors")
            .num_columns(3)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.label("Warp");
                Self::swatch(ui, self.draft.warp_color());
                if ui.button("Set to selected").clicked() {
                    self.draft.wif.warp_color_idx = self.active_color;
                    self.editor.dirty = true;
                }
                ui.end_row();

                ui.label("Weft");
                Self::swatch(ui, self.draft.weft_color());
                if ui.button("Set to selected").clicked() {
                    self.draft.wif.weft_color_idx = self.active_color;
                    self.editor.dirty = true;
                }
                ui.end_row();
            });

        ui.label(
            egui::RichText::new("In Edit mode, click the strips along the top/right to color ends and picks.")
                .small()
                .weak(),
        );
    }

    /// Draw a small fixed-size color swatch.
    fn swatch(ui: &mut egui::Ui, color: egui::Color32) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, color);
        ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(0.5_f32, egui::Color32::from_rgb(90, 90, 90)),
            egui::StrokeKind::Outside,
        );
    }

    fn show_side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Draft Settings");
        ui.add_space(8.0);

        self.ui_zoom_section(ui);

        ui.add_space(8.0);

        self.ui_size_section(ui);

        ui.add_space(8.0);

        // Insert and Delete change the draft, so they only work in Edit mode.
        if self.editor.mode == EditorMode::Edit {
            self.ui_structure_section(ui);
        }

        ui.add_space(8.0);

        // Rising/sinking shed toggle
        let mut rising = self.draft.wif.rising_shed;
        if ui.checkbox(&mut rising, "Rising shed").changed() {
            self.draft.wif.rising_shed = rising;
            self.draft.recompute_pattern();
            self.editor.dirty = true;
        }

        // Draft form is tie-up + treadling (floor loom) or lift plan (dobby).
        // Both weave the same. Switching converts without changing the cloth.
        ui.horizontal(|ui| {
            ui.label("Draft:");
            let treadled = self.draft.is_treadled();
            if ui
                .selectable_label(treadled, "Tie-up")
                .on_hover_text("Tie-up and treadling: each distinct lift becomes a treadle")
                .clicked()
                && !treadled
            {
                let n = self.draft.convert_to_tieup();
                log::info!("Converted lift plan to tie-up: {n} treadles");
            }
            if ui
                .selectable_label(!treadled, "Lift plan")
                .on_hover_text("Lift plan: the shafts raised on each pick (dobby)")
                .clicked()
                && treadled
            {
                self.draft.convert_to_liftplan();
            }
        });
        if self.draft.is_treadled() {
            ui.label(
                egui::RichText::new(format!("{} treadles", self.draft.wif.treadles))
                    .small()
                    .weak(),
            );
            ui.label(
                egui::RichText::new("Ctrl+click the treadling to press more than one treadle.")
                    .small()
                    .weak(),
            );
        }

        ui.add_space(16.0);

        self.ui_colors_section(ui);

        ui.add_space(16.0);

        // Loom section: pick a driver, configure it, connect.
        ui.heading("Loom");

        // Driver picker (the protocol + transport are defined by the Lua script).
        if self.loom_scripts.len() > 1 {
            let selected = self
                .loom_scripts
                .get(self.selected_script)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            egui::ComboBox::from_label("Driver")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (i, script) in self.loom_scripts.iter().enumerate() {
                        ui.selectable_value(&mut self.selected_script, i, &script.name);
                    }
                });
        }
        self.sync_config_defaults();

        // Current connection target, shown inline for quick reference.
        if let Some(script) = self.loom_scripts.get(self.selected_script) {
            let target = self.config_target.label(script.transport);
            let target = if target.is_empty() { "—".to_string() } else { target };
            ui.label(format!("Target: {target}"));
        }

        ui.horizontal(|ui| {
            if ui.button("Configure…").clicked() {
                self.available_ports = serial::list_ports();
                self.show_config_window = true;
            }
            // Choose the buttons by whether a worker is running. A session that
            // is still opening has no Connected status yet.
            if self.loom_cmd_tx.is_none() {
                let blocker = self.connect_blocker();
                let connect = ui.add_enabled(blocker.is_none(), egui::Button::new("Connect"));
                if let Some(why) = blocker {
                    connect.on_disabled_hover_text(why);
                } else if connect.clicked() {
                    self.connect_loom();
                }
            } else {
                if ui.button("Disconnect").clicked() {
                    self.disconnect_loom();
                }
                if ui
                    .button("Reset loom")
                    .on_hover_text("Re-run the driver's reset/handshake sequence")
                    .clicked()
                {
                    self.reset_loom();
                }
            }
        });
        if let Some(why) = self.connect_blocker() {
            ui.label(egui::RichText::new(why).small().weak());
        }

        // Weave mode controls
        if self.editor.mode == EditorMode::Weave {
            ui.add_space(16.0);
            ui.heading("Weave");
            let picks = self.draft.num_picks().max(1);
            let mut moved = false;
            // Choose where to weave from. Type a pick, or click its row.
            ui.horizontal(|ui| {
                ui.label("Pick");
                let mut shown = self.weave_pick + 1;
                if ui
                    .add(egui::DragValue::new(&mut shown).range(1..=picks))
                    .changed()
                {
                    self.weave_pick = shown - 1;
                    moved = true;
                }
                ui.label(format!("of {picks}"));
            });
            ui.label("Click a row to start there.");
            if ui.button("Reset pick").clicked() {
                self.weave_pick = 0;
                moved = true;
            }
            if ui.button("Next pick").clicked() {
                self.weave_pick = (self.weave_pick + 1) % picks;
                moved = true;
            }
            if ui.button("Prev pick").clicked() {
                self.weave_pick = (self.weave_pick + picks - 1) % picks;
                moved = true;
            }
            if moved {
                self.reposition();
            }
        }

        // Threading mode controls
        if self.editor.mode == EditorMode::Thread {
            ui.add_space(16.0);
            ui.heading("Threading");
            // Ends are numbered from the right. Thread 1 is the right-most.
            let total = self.draft.num_threads();
            let last = total.saturating_sub(1);
            let mut moved = false;
            // Choose where to thread from. Type a thread, or click its column.
            ui.horizontal(|ui| {
                ui.label("Thread");
                let mut shown = self.threading_current + 1;
                if ui
                    .add(egui::DragValue::new(&mut shown).range(1..=total.max(1)))
                    .changed()
                {
                    self.threading_current = shown - 1;
                    moved = true;
                }
                ui.label(format!("of {total}"));
            });
            ui.label("Click a column to start there.");
            let shaft = self.draft.wif.threading.get(self.threading_current).copied().unwrap_or(0);
            ui.label(format!("Current shaft: {}", shaft));
            if self.threading_current < last && ui.button("Next thread").clicked() {
                self.threading_current += 1;
                moved = true;
            }
            if self.threading_current > 0 && ui.button("Prev thread").clicked() {
                self.threading_current -= 1;
                moved = true;
            }
            if ui.button("Reset thread").clicked() {
                self.threading_current = 0;
                moved = true;
            }
            if moved {
                self.reposition();
            }
        }
    }
}

impl eframe::App for LiftplanApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_loom_settings();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Apply a background file dialog's result, and keep animating while one
        // is open so we notice it closing without waiting for an input event.
        self.poll_file_dialog();
        if self.file_dialog_rx.is_some() {
            ctx.request_repaint();
        }

        // Drain loom events
        self.drain_loom_events(ctx);

        // A file dropped on the window opens like File > Open. If several are
        // dropped, the first one with a path wins.
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.dropped_file = Some(path);
            self.request(PendingAction::OpenDropped);
        }

        // Loom configuration popup
        self.ui_config_window(ctx);

        // Until the first treadle cycle has reset the loom, ask for it.
        self.ui_reset_prompt(ctx);
        self.ui_file_error(ctx);
        self.ui_unsaved_prompt(ctx);

        // Closing the window with unsaved changes asks first.
        if ctx.input(|i| i.viewport().close_requested()) && self.editor.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(PendingAction::Quit);
        }

        // Keyboard shortcuts for undo/redo (ignored while a text field has
        // focus, so typing Ctrl+Z in a box behaves normally).
        if !ctx.wants_keyboard_input() {
            let (undo, redo) = ctx.input_mut(|i| {
                let undo = i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Z,
                ));
                let redo = i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Y,
                )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ));
                (undo, redo)
            });
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }

            // Structural-tool shortcuts. I = insert, Delete/Backspace = delete,
            // Esc = off. Pressing I or Delete again turns that tool off.
            // Single-key shortcuts only fire with no modifier keys held. That
            // way Ctrl+N or Ctrl+I won't toggle them by accident.
            // They only work in Edit mode. Leaving Edit mode turns the tool off.
            let plain = ctx.input(|i| i.modifiers.is_none()) && self.editor.mode == EditorMode::Edit;
            if self.editor.mode != EditorMode::Edit {
                self.editor.struct_tool = StructTool::None;
            }
            let (ins, del, esc) = ctx.input(|i| {
                (
                    plain && i.key_pressed(egui::Key::I),
                    plain && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if ins {
                self.toggle_struct_tool(StructTool::Insert);
            }
            if del {
                self.toggle_struct_tool(StructTool::Delete);
            }
            if esc {
                self.editor.struct_tool = StructTool::None;
            }

            // View toggles: F = simulated fiber, G = grid lines, N = numbers.
            let (fabric, grid, numbers) = ctx.input(|i| {
                (
                    plain && i.key_pressed(egui::Key::F),
                    plain && i.key_pressed(egui::Key::G),
                    plain && i.key_pressed(egui::Key::N),
                )
            });
            if numbers {
                self.editor.show_numbers = !self.editor.show_numbers;
            }
            if fabric {
                self.editor.fabric_view = !self.editor.fabric_view;
            }
            if grid {
                self.editor.show_grid = !self.editor.show_grid;
            }
        }

        // Toolbar
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            let action = toolbar::show_toolbar(
                ui,
                &mut self.editor.mode,
                self.editor.dirty,
                !self.undo_stack.is_empty(),
                !self.redo_stack.is_empty(),
                &mut self.editor.fabric_view,
                &mut self.editor.show_grid,
                &mut self.editor.show_numbers,
            );
            match action {
                toolbar::ToolbarAction::New => self.request(PendingAction::New),
                toolbar::ToolbarAction::Undo => self.undo(),
                toolbar::ToolbarAction::Redo => self.redo(),
                toolbar::ToolbarAction::Open => self.request(PendingAction::Open),
                toolbar::ToolbarAction::Save => {
                    // Save straight to the open file with no dialog. If no file
                    // is open, ask where to put it, off the UI thread.
                    if let Some(path) = self.editor.current_file.clone() {
                        self.save_file(path);
                    } else {
                        self.spawn_file_dialog(DialogKind::Save);
                    }
                }
                toolbar::ToolbarAction::SaveAs => {
                    // Always ask for a destination, even with a file open.
                    self.spawn_file_dialog(DialogKind::Save);
                }
                toolbar::ToolbarAction::ModeChanged => {
                    // Keep the weaving / threading position across mode
                    // switches. The loom needs a reset cycle for the new mode.
                    self.reposition();
                }
                toolbar::ToolbarAction::None => {}
            }
        });

        // Status bar
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            status_bar::show_status_bar(
                ui,
                &self.draft,
                &self.editor,
                &self.loom_status,
                self.loom_message.as_ref(),
                (self.editor.mode == EditorMode::Weave).then_some(self.weave_pick),
                self.hover_cell,
            );
        });

        // Side panel
        egui::SidePanel::right("side_panel")
            .min_width(200.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.show_side_panel(ui);
                });
            });

        // Central panel: draft view
        egui::CentralPanel::default().show(ctx, |ui| {
            let hovered = ui.rect_contains_pointer(ui.max_rect());

            // Keyboard zoom shortcuts. Ctrl/Cmd + 0 resets to 100%. Ctrl/Cmd + 9
            // fits the whole draft to the window.
            let (reset_zoom, fit_zoom) = ui.input(|i| {
                let cmd = i.modifiers.command;
                (
                    cmd && i.key_pressed(egui::Key::Num0),
                    cmd && i.key_pressed(egui::Key::Num9),
                )
            });
            if reset_zoom {
                self.set_zoom_percent(100);
            }
            if fit_zoom {
                self.editor.cell_size = self.fit_cell_size(ui.max_rect().size());
            }

            // Zoom. Ctrl + scroll wheel, a trackpad pinch, and a two-finger
            // touchscreen pinch all arrive as `zoom_delta`. egui folds the
            // multitouch pinch into it. We handle it outside the scroll area,
            // so a plain wheel still pans.
            if hovered {
                let zoom = ui.input(|i| i.zoom_delta());
                if zoom != 1.0 {
                    self.editor.cell_size =
                        (self.editor.cell_size * zoom).clamp(*CELL_SIZE_RANGE.start(), *CELL_SIZE_RANGE.end());
                }
            }

            // Pan the view by grabbing it. These all work:
            // - a two-finger drag on the touchscreen
            // - a middle-mouse drag
            // - a drag with a pen barrel button. The pen has no middle button.
            //   Its side buttons usually send secondary or the Extra buttons,
            //   so we accept any of them.
            // - Space + left drag. This is a hand tool for a plain stylus.
            // `scroll_with_delta(v)` shifts the scroll offset by -v. Feeding it
            // the raw finger/pointer movement makes the content follow the grab.
            // Space does nothing here while typing in a text field. There, a
            // space is a space.
            let space_held =
                !ctx.wants_keyboard_input() && ui.input(|i| i.key_down(egui::Key::Space));
            let mut pan = egui::Vec2::ZERO;
            let mut grab_down = false;
            if hovered {
                ui.input(|i| {
                    if let Some(mt) = i.multi_touch() {
                        pan += mt.translation_delta;
                    }
                    grab_down = i.pointer.middle_down()
                        || i.pointer.secondary_down()
                        || i.pointer.button_down(egui::PointerButton::Extra1)
                        || i.pointer.button_down(egui::PointerButton::Extra2);
                    if grab_down || (space_held && i.pointer.primary_down()) {
                        pan += i.pointer.delta();
                    }
                });
            }
            // A hand-tool drag (Space held, or a non-primary grab button down)
            // suppresses painting so the drag pans instead of drawing.
            let pan_mode = space_held || grab_down;
            if pan != egui::Vec2::ZERO {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if hovered && (space_held || grab_down) {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }

            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if pan != egui::Vec2::ZERO {
                        ui.scroll_with_delta(pan);
                    }
                    // Highlight the active pick while weaving and the active
                    // thread while threading. Nothing is highlighted in Edit.
                    let (current_pick, current_thread) = match self.editor.mode {
                        EditorMode::Weave => {
                            let pick = self.weave_pick;
                            // With a loom attached, show whether the shafts are
                            // raised (glow the row) or neutral (glow the border
                            // before the next row). Without one there is no
                            // shed, so glow the current row.
                            let connected =
                                matches!(self.loom_status, LoomStatus::Connected(_));
                            let marker = if connected && self.loom_phase != Phase::ShedOpen {
                                draft_view::PickMarker::Before(pick)
                            } else {
                                draft_view::PickMarker::Row(pick)
                            };
                            (Some(marker), None)
                        }
                        EditorMode::Thread => (None, Some(self.threading_current)),
                        EditorMode::Edit => (None, None),
                    };
                    let response = draft_view::show_draft(
                        ui,
                        &mut self.draft,
                        self.editor.cell_size,
                        self.editor.mode,
                        current_pick,
                        current_thread,
                        self.active_color,
                        pan_mode,
                        self.editor.struct_tool,
                        self.editor.fabric_view,
                        self.editor.show_grid,
                        self.editor.show_numbers,
                    );
                    self.hover_cell = response.hover;
                    // Clicking a pick / warp end chooses where to continue.
                    if let Some(pick) = response.picked_pick {
                        self.weave_pick = pick;
                        self.reposition();
                    }
                    if let Some(thread) = response.picked_thread {
                        self.threading_current = thread;
                        self.reposition();
                    }
                    if response.modified {
                        self.editor.dirty = true;
                        // A structural edit can change the end/pick counts, so
                        // keep the threading cursor in range.
                        let nt = self.draft.num_threads();
                        self.threading_current = self.threading_current.min(nt.saturating_sub(1));
                    }
                });
        });

        // After all UI has run, snapshot the draft for undo if it changed and
        // the interaction has settled.
        self.capture_undo(ctx);
        // Dirty means "differs from the file", so undoing back to the saved
        // state clears it again.
        self.editor.dirty = self.draft.wif != self.saved_wif;
        self.update_window_title(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in sample opens as a 4-shaft houndstooth in the icon colors.
    #[test]
    fn welcome_draft_is_the_houndstooth() {
        let wif = parser::parse_wif(WELCOME_DRAFT).expect("sample draft must parse");
        assert_eq!(wif.shafts, 4);
        assert_eq!(wif.threading.len(), 32);
        assert_eq!(wif.color_table.get(&1), Some(&(59, 42, 32)), "dark brown");
        assert_eq!(wif.color_table.get(&2), Some(&(230, 242, 239)), "off-white");
    }
}
