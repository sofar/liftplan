// SPDX-License-Identifier: GPL-3.0-or-later
//! The boundary between Rust and Lua for loom drivers.
//!
//! Rust owns the serial port and the worker thread. It also owns the channels
//! to the UI. A Lua *driver* (see `looms/dobby2.lua`) owns the byte-level
//! protocol. That covers the handshake and what to write. It also covers when
//! to report events and how to turn a set of raised shafts into wire bytes.
//!
//! The driver is a table with a `config` block and these callbacks:
//!
//! - `on_connect(loom, state, settings)`
//! - `on_byte(loom, state, byte)`
//! - `on_reset(loom, state)`, which is optional. It is called when the user
//!   presses "Reset loom" while connected.
//!
//! The driver acts on the host through the [`Loom`] object. Its whole API is
//! `send`, `shafts`, `emit`, `log`, and `stop`.
//!
//! `loom:emit(kind [, text])` maps kinds to [`LoomEvent`]s. These kinds become
//! their typed events: `"test_passed"`, `"test_failed"`, `"arm_up"`,
//! `"arm_down"` and `"error"`. An `"error"` is a problem report shown to the
//! user, and the session keeps running. The driver calls `loom:stop()` to end
//! the session. `"ready"`, `"status"`, and any other kind become status text.
//! That text is `text`, or the kind itself if `text` is left out.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

use mlua::{Function, Lua, LuaString, Table, UserData, UserDataMethods};
use serialport::{DataBits, Parity, StopBits};

use super::options::{self, OptionValue};
use super::serial::{LoomCommand, LoomEvent};
use super::transport::{self, ConnTarget, SerialParams, Transport, TransportKind};

/// Serial line settings a driver declares in its `config` table, plus the read
/// timeout every transport uses. Missing keys fall back to 8N1 and 100 ms.
struct DriverConfig {
    serial: SerialParams,
    read_timeout: Duration,
}

impl Default for DriverConfig {
    fn default() -> Self {
        DriverConfig {
            serial: SerialParams::default(),
            read_timeout: Duration::from_millis(100),
        }
    }
}

/// State the Lua `loom` object acts on. It lives only on the worker thread, and
/// nothing here is ever sent across threads. So sharing it with the Lua
/// userdata through `Rc<RefCell<..>>` is sound.
struct Shared {
    transport: Box<dyn Transport>,
    /// Raised shafts for the pick currently loaded by the UI.
    shed: BTreeSet<usize>,
    events: Sender<LoomEvent>,
    stop: bool,
}

/// The host object handed to Lua as `loom`.
#[derive(Clone)]
struct Loom(Rc<RefCell<Shared>>);

impl UserData for Loom {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // loom:send(bytes) writes a raw byte string to the transport.
        methods.add_method("send", |_, this, data: LuaString| {
            let bytes = data.as_bytes().to_vec();
            this.0
                .borrow_mut()
                .transport
                .write_all(&bytes)
                .map_err(mlua::Error::external)?;
            Ok(())
        });

        // loom:shafts() returns { shaft, ... }, the raised shafts for this pick.
        methods.add_method("shafts", |lua, this, ()| {
            let shed: Vec<usize> = this.0.borrow().shed.iter().copied().collect();
            let table = lua.create_table()?;
            for (i, shaft) in shed.iter().enumerate() {
                table.set(i + 1, *shaft)?;
            }
            Ok(table)
        });

        // loom:emit(kind [, text]) reports an event to the UI.
        methods.add_method("emit", |_, this, (kind, text): (String, Option<String>)| {
            let event = match kind.as_str() {
                "test_passed" => LoomEvent::TestPassed,
                "test_failed" => LoomEvent::TestFailed,
                "arm_down" => LoomEvent::ArmDown,
                "arm_up" => LoomEvent::ArmUp,
                "error" => LoomEvent::Error(text.unwrap_or_else(|| "error".into())),
                other => LoomEvent::Status(text.unwrap_or_else(|| other.to_string())),
            };
            let _ = this.0.borrow().events.send(event);
            Ok(())
        });

        // loom:log(text) writes an info log line.
        methods.add_method("log", |_, _, text: String| {
            log::info!("[loom] {text}");
            Ok(())
        });

        // loom:stop() ends the session.
        methods.add_method("stop", |_, this, ()| {
            this.0.borrow_mut().stop = true;
            Ok(())
        });
    }
}

/// Read serial line settings and the read timeout from the driver's `config`
/// table. Missing values fall back to 8N1 and 100 ms.
fn read_driver_config(driver: &Table) -> DriverConfig {
    let mut cfg = DriverConfig::default();
    let Ok(config) = driver.get::<Table>("config") else {
        return cfg;
    };
    if let Ok(bits) = config.get::<u8>("data_bits") {
        cfg.serial.data_bits = match bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            8 => DataBits::Eight,
            other => {
                log::warn!("driver config: invalid data_bits {other}, using 8");
                DataBits::Eight
            }
        };
    }
    if let Ok(parity) = config.get::<String>("parity") {
        cfg.serial.parity = match parity.to_lowercase().as_str() {
            "odd" => Parity::Odd,
            "even" => Parity::Even,
            "none" => Parity::None,
            other => {
                log::warn!("driver config: invalid parity {other:?}, using \"none\"");
                Parity::None
            }
        };
    }
    if let Ok(stop) = config.get::<u8>("stop_bits") {
        cfg.serial.stop_bits = if stop == 2 {
            StopBits::Two
        } else {
            StopBits::One
        };
    }
    if let Ok(ms) = config.get::<u64>("read_timeout_ms") {
        cfg.read_timeout = Duration::from_millis(ms);
    }
    cfg
}

/// Run a loom session driven by Lua over the chosen transport. Returns `Ok(())`
/// on a clean disconnect, after it has emitted [`LoomEvent::Disconnected`]. The
/// caller reports any error as a [`LoomEvent::Error`].
pub fn run_session(
    kind: TransportKind,
    target: ConnTarget,
    values: HashMap<String, OptionValue>,
    script_src: &str,
    script_name: &str,
    cmd_rx: Receiver<LoomCommand>,
    evt_tx: Sender<LoomEvent>,
) -> mlua::Result<()> {
    let lua = Lua::new();
    let driver: Table = lua
        .load(script_src)
        .set_name(format!("@{script_name}"))
        .eval()?;

    let cfg = read_driver_config(&driver);
    let baud = values
        .get("baud")
        .and_then(OptionValue::as_u32)
        .unwrap_or(9600);

    let transport = match transport::open(kind, &target, baud, cfg.serial, cfg.read_timeout) {
        Ok(t) => t,
        Err(e) => {
            let label = target.label(kind);
            let _ = evt_tx.send(LoomEvent::Error(format!("Failed to open {label}: {e}")));
            let _ = evt_tx.send(LoomEvent::Disconnected);
            return Ok(());
        }
    };
    let _ = evt_tx.send(LoomEvent::Connected(target.label(kind)));
    drive_session(&lua, &driver, transport, &values, &cmd_rx, &evt_tx)
}

/// Size of the read buffer. It is large enough to hold a whole UDP datagram
/// from any likely loom. A 1-byte buffer cuts datagrams short on Linux. On
/// Windows it fails with `WSAEMSGSIZE`. Stream transports return whatever is
/// waiting.
const READ_BUF_LEN: usize = 512;

/// Run a driver on a transport that is already open, until the session ends.
/// Emits [`LoomEvent::Disconnected`] on every clean exit path.
fn drive_session(
    lua: &Lua,
    driver: &Table,
    transport: Box<dyn Transport>,
    values: &HashMap<String, OptionValue>,
    cmd_rx: &Receiver<LoomCommand>,
    evt_tx: &Sender<LoomEvent>,
) -> mlua::Result<()> {
    let shared = Rc::new(RefCell::new(Shared {
        transport,
        shed: BTreeSet::new(),
        events: evt_tx.clone(),
        stop: false,
    }));
    let loom = Loom(shared.clone());
    let state = lua.create_table()?;
    let settings = options::to_lua_table(lua, values)?;

    if let Ok(on_connect) = driver.get::<Function>("on_connect") {
        on_connect.call::<()>((loom.clone(), state.clone(), settings.clone()))?;
    }
    // If on_connect called loom:stop(), stop right away. Don't wait for the
    // first read to time out.
    if shared.borrow().stop {
        let _ = evt_tx.send(LoomEvent::Disconnected);
        return Ok(());
    }
    let on_byte: Function = driver.get("on_byte")?;
    let on_reset: Option<Function> = driver.get("on_reset").ok();

    let mut buf = [0u8; READ_BUF_LEN];
    loop {
        // Apply all waiting UI commands without blocking. Then the shed is the
        // newest one the UI sent before we look at the next bytes.
        if !drain_commands(cmd_rx, &shared, &on_reset, &loom, &state)? {
            let _ = evt_tx.send(LoomEvent::Disconnected);
            return Ok(());
        }

        // Read whatever is waiting, up to the transport's timeout. `Ok(0)`
        // means nothing arrived. Then pass the bytes to the driver one at a
        // time, in order. The transport borrow ends before the Lua calls, so
        // the driver's own `loom:send` can borrow it.
        let read = {
            let mut s = shared.borrow_mut();
            s.transport.read(&mut buf)
        };
        match read {
            Ok(0) => {}
            Ok(n) => {
                // A SetShed may have arrived while we waited in read. Apply it
                // before the driver answers something like an arm-down.
                if !drain_commands(cmd_rx, &shared, &on_reset, &loom, &state)? {
                    let _ = evt_tx.send(LoomEvent::Disconnected);
                    return Ok(());
                }
                for &byte in &buf[..n] {
                    on_byte.call::<()>((loom.clone(), state.clone(), byte))?;
                    // Stop partway through the chunk if the driver asked to.
                    // The rest of the bytes belong to a session that has ended.
                    if shared.borrow().stop {
                        break;
                    }
                }
            }
            Err(e) => {
                let _ = evt_tx.send(LoomEvent::Error(format!("Transport read error: {e}")));
                let _ = evt_tx.send(LoomEvent::Disconnected);
                return Ok(());
            }
        }

        if shared.borrow().stop {
            let _ = evt_tx.send(LoomEvent::Disconnected);
            return Ok(());
        }
    }
}

/// Apply every queued UI command. Returns `Ok(false)` when the session should
/// end. That happens when a disconnect was asked for or the UI went away.
fn drain_commands(
    cmd_rx: &Receiver<LoomCommand>,
    shared: &Rc<RefCell<Shared>>,
    on_reset: &Option<Function>,
    loom: &Loom,
    state: &Table,
) -> mlua::Result<bool> {
    loop {
        match cmd_rx.try_recv() {
            Ok(LoomCommand::SetShed(shed)) => shared.borrow_mut().shed = shed,
            Ok(LoomCommand::Reset) => {
                if let Some(on_reset) = on_reset {
                    on_reset.call::<()>((loom.clone(), state.clone()))?;
                }
            }
            Ok(LoomCommand::Disconnect) | Err(TryRecvError::Disconnected) => return Ok(false),
            Err(TryRecvError::Empty) => return Ok(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scripts;
    use super::*;
    use std::io::ErrorKind;
    use std::sync::mpsc;

    /// Load a driver and run it against a fake `loom` written in Lua. The fake
    /// records every send and emit. `shafts` is the raised-shaft set the fake
    /// reports. `bytes` are the incoming bytes passed to `on_byte` in order.
    /// Returns the sent byte strings and the emitted event kinds.
    fn drive(src: &str, shafts: &[u8], bytes: &[u8]) -> (Vec<Vec<u8>>, Vec<String>) {
        let lua = Lua::new();
        let driver: Table = lua.load(src).eval().expect("driver loads");
        lua.globals().set("driver", driver).unwrap();

        let shaft_list = shafts
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let byte_list = bytes
            .iter()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(",");

        let harness = format!(
            r#"
            local sent, events = {{}}, {{}}
            local loom = {{}}
            function loom:send(b) sent[#sent + 1] = b end
            function loom:shafts() return {{ {shaft_list} }} end
            function loom:emit(kind, _) events[#events + 1] = kind end
            function loom:log(_) end
            function loom:stop() end
            local state, settings = {{}}, {{}}
            if driver.on_connect then driver.on_connect(loom, state, settings) end
            for _, b in ipairs({{ {byte_list} }}) do driver.on_byte(loom, state, b) end
            return {{ sent = sent, events = events }}
            "#
        );

        let result: Table = lua.load(&harness).eval().expect("harness runs");
        let sent_tbl: Table = result.get("sent").unwrap();
        let events_tbl: Table = result.get("events").unwrap();

        let mut sent = Vec::new();
        for pair in sent_tbl.sequence_values::<mlua::LuaString>() {
            sent.push(pair.unwrap().as_bytes().to_vec());
        }
        let mut events = Vec::new();
        for pair in events_tbl.sequence_values::<String>() {
            events.push(pair.unwrap());
        }
        (sent, events)
    }

    const TEST_PASSED: u8 = 0x00;
    const ARM_DOWN: u8 = 0x62;
    const ARM_UP: u8 = 0x61;

    #[test]
    fn dobby2_handshake_wakes_the_loom() {
        let src = scripts::builtin().source;
        let (sent, events) = drive(&src, &[], &[TEST_PASSED]);
        // After the self-test passes, send RESET and ACTIVATE and report "ready".
        assert_eq!(sent, vec![vec![0x00, 0x7f]]);
        assert_eq!(events, vec!["ready".to_string()]);
    }

    #[test]
    fn dobby2_arm_down_sends_encoded_solenoids() {
        let src = scripts::builtin().source;
        // Shafts 1 and 3 set bits 0 and 2 of group 0. That is 0b0101 = 0x5,
        // tagged as 0x15. The other five groups are empty. An ACTIVATE (0x7f)
        // comes last.
        let (sent, events) = drive(&src, &[1, 3], &[TEST_PASSED, ARM_DOWN]);
        assert_eq!(
            sent,
            vec![
                vec![0x00, 0x7f],
                vec![0x15, 0x20, 0x30, 0x40, 0x50, 0x60, 0x7f],
            ]
        );
        assert_eq!(events, vec!["ready".to_string(), "arm_down".to_string()]);
    }

    /// A transport that hands out read chunks queued in advance. After that it
    /// reports a closed connection. It records everything written to it.
    struct FakeTransport {
        chunks: std::collections::VecDeque<Vec<u8>>,
        written: std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
    }

    impl Transport for FakeTransport {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.chunks.pop_front() {
                Some(chunk) => {
                    // A datagram larger than `buf` would be cut short. The
                    // test chunks must fit, like a real loom's datagrams do.
                    assert!(chunk.len() <= buf.len());
                    buf[..chunk.len()].copy_from_slice(&chunk);
                    Ok(chunk.len())
                }
                None => Err(std::io::Error::new(ErrorKind::ConnectionReset, "closed")),
            }
        }
        fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
            self.written.borrow_mut().extend_from_slice(data);
            Ok(())
        }
    }

    /// Run `src` through the real session loop over a fake transport. Returns
    /// the bytes the driver wrote and the events it emitted.
    fn run_fake(src: &str, chunks: Vec<Vec<u8>>) -> (Vec<u8>, Vec<LoomEvent>) {
        let lua = Lua::new();
        let driver: Table = lua.load(src).eval().expect("driver loads");
        let written = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let transport = Box::new(FakeTransport {
            chunks: chunks.into(),
            written: written.clone(),
        });
        let (_cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        drive_session(&lua, &driver, transport, &HashMap::new(), &cmd_rx, &evt_tx)
            .expect("session runs");
        let events = evt_rx.try_iter().collect();
        let out = written.borrow().clone();
        (out, events)
    }

    /// Sends every received byte back. The write log then shows exactly which
    /// bytes reached `on_byte`, and in what order.
    const ECHO: &str = r#"
        local M = {}
        function M.on_byte(loom, state, byte) loom:send(string.char(byte)) end
        return M
    "#;

    #[test]
    fn multi_byte_reads_reach_on_byte_in_order() {
        let (written, events) = run_fake(ECHO, vec![vec![1, 2, 3], vec![4], vec![5, 6]]);
        assert_eq!(written, vec![1, 2, 3, 4, 5, 6]);
        // The fake then reports a closed connection.
        assert!(matches!(
            events.as_slice(),
            [LoomEvent::Error(_), LoomEvent::Disconnected]
        ));
    }

    #[test]
    fn stop_mid_chunk_drops_the_rest() {
        let src = r#"
            local M = {}
            function M.on_byte(loom, state, byte)
              loom:send(string.char(byte))
              if byte == 2 then loom:stop() end
            end
            return M
        "#;
        let (written, events) = run_fake(src, vec![vec![1, 2, 3], vec![4]]);
        assert_eq!(written, vec![1, 2]);
        assert!(matches!(events.as_slice(), [LoomEvent::Disconnected]));
    }

    #[test]
    fn stop_in_on_connect_ends_before_any_read() {
        let src = r#"
            local M = {}
            function M.on_connect(loom, state, settings) loom:stop() end
            function M.on_byte(loom, state, byte) loom:send(string.char(byte)) end
            return M
        "#;
        let (written, events) = run_fake(src, vec![vec![1]]);
        assert!(written.is_empty());
        assert!(matches!(events.as_slice(), [LoomEvent::Disconnected]));
    }

    #[test]
    fn dobby2_reset_rearms_the_handshake() {
        let src = scripts::builtin().source;
        let lua = Lua::new();
        let driver: Table = lua.load(&src).eval().unwrap();
        lua.globals().set("driver", driver).unwrap();
        // Run the handshake, then a reset. The driver ignores an arm-down until
        // the loom's ACTIVATE (0x03) confirms the reset. After that it answers
        // arm-downs again.
        let sent: Vec<String> = lua
            .load(
                r#"
                local sent = {}
                local loom = {}
                function loom:send(b) sent[#sent + 1] = string.format("%q", b) end
                function loom:shafts() return {} end
                function loom:emit() end
                function loom:log() end
                function loom:stop() end
                local state = {}
                driver.on_connect(loom, state, {})
                driver.on_byte(loom, state, 0x00)
                driver.on_reset(loom, state)
                driver.on_byte(loom, state, 0x62)
                driver.on_byte(loom, state, 0x03)
                driver.on_byte(loom, state, 0x62)
                return sent
                "#,
            )
            .eval::<Vec<String>>()
            .unwrap();
        // The handshake, the reset, and one answered arm-down.
        assert_eq!(sent.len(), 3);
    }

    #[test]
    fn dobby2_ignores_arm_before_handshake() {
        let src = scripts::builtin().source;
        // An arm-down before the self-test must not drive the solenoids.
        let (sent, events) = drive(&src, &[1, 3], &[ARM_DOWN, ARM_UP]);
        assert!(sent.is_empty());
        assert!(events.is_empty());
    }
}
