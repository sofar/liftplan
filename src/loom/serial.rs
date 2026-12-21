// SPDX-License-Identifier: GPL-3.0-or-later
//! The loom worker. This background thread owns the transport and the Lua
//! driver for one connection. It talks to the UI over channels.

use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;

use super::lua;
use super::options::OptionValue;
use super::transport::{ConnTarget, TransportKind};

/// Commands sent from the UI to the loom worker.
#[derive(Debug)]
pub enum LoomCommand {
    /// Raised shafts for the pick the loom should load on its next arm-down.
    SetShed(BTreeSet<usize>),
    /// Run the driver's `on_reset` hook again, if it has one.
    Reset,
    /// Close the port and end the worker.
    Disconnect,
}

/// Events sent from the loom worker to the UI. Every driver should report the
/// typed variants. `Status` carries any other free-form state a driver emits,
/// such as "ready". `Error` reports a problem, and the session keeps running.
/// Only `Disconnected` ends the session.
#[derive(Debug, Clone)]
pub enum LoomEvent {
    Connected(String),
    Status(String),
    TestPassed,
    TestFailed,
    ArmDown,
    ArmUp,
    Error(String),
    Disconnected,
}

/// State of the loom connection as seen by the UI.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LoomStatus {
    #[default]
    Disconnected,
    /// Connected. The string names the target (device or host:port).
    Connected(String),
}

/// The latest message from the loom or its driver, shown in the status bar.
#[derive(Debug, Clone, PartialEq)]
pub struct LoomMessage {
    pub text: String,
    pub is_error: bool,
}

/// A running loom worker, as returned by [`spawn_loom_worker`].
pub struct LoomWorker {
    pub cmd_tx: Sender<LoomCommand>,
    pub evt_rx: Receiver<LoomEvent>,
    /// The session thread. It finishes once the transport is closed.
    pub thread: JoinHandle<()>,
}

/// Start the loom worker thread. It opens `transport` to `target` with the
/// resolved option `values` and runs the Lua `script`. `wake` is called after
/// each event is delivered. That way the UI handles the event right away. It
/// doesn't wait for the next repaint caused by user input.
///
/// The Lua VM is created inside the worker thread. Only plain data moves
/// between threads, and nothing that lacks `Send` crosses over.
pub fn spawn_loom_worker(
    transport: TransportKind,
    target: ConnTarget,
    values: HashMap<String, OptionValue>,
    script_source: String,
    script_name: String,
    wake: impl Fn() + Send + 'static,
) -> LoomWorker {
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<LoomCommand>();
    let (evt_tx, worker_evt_rx) = std::sync::mpsc::channel::<LoomEvent>();
    let (ui_evt_tx, evt_rx) = std::sync::mpsc::channel::<LoomEvent>();

    // Forward worker events to the UI and wake it for each one. Otherwise an
    // arm-up waits until the mouse moves. Then the pick doesn't advance, and
    // the next arm-down sends the old shed again. This thread ends when the
    // worker drops its sender or the UI drops its receiver.
    std::thread::spawn(move || {
        for event in worker_evt_rx {
            if ui_evt_tx.send(event).is_err() {
                break;
            }
            wake();
        }
    });

    let thread = std::thread::spawn(move || {
        let report = evt_tx.clone();
        if let Err(e) = lua::run_session(
            transport,
            target,
            values,
            &script_source,
            &script_name,
            cmd_rx,
            evt_tx,
        ) {
            let _ = report.send(LoomEvent::Error(format!("Loom driver error: {e}")));
            let _ = report.send(LoomEvent::Disconnected);
        }
    });

    LoomWorker {
        cmd_tx,
        evt_rx,
        thread,
    }
}

/// List available serial ports.
pub fn list_ports() -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.port_name)
        .collect()
}
