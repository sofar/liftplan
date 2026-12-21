-- SPDX-License-Identifier: GPL-3.0-or-later
-- Reference loom driver for the Compu-Dobby II.
--
-- A loom driver is a plain Lua table. At load time it declares these fields:
--
--     M.transport   "serial" (default), "tcp", or "udp"
--     M.config      transport line settings the host opens with
--     M.options     user-facing settings, shown in the config window
--
-- It also has callbacks that the host calls during a session:
--
--     on_connect(loom, state, settings)  once, right after the port opens
--     on_byte(loom, state, byte)         once for every byte received
--     on_reset(loom, state)              optional, when the user presses
--                                        "Reset loom" while connected
--
-- `state` is a scratch table that lasts for one connection. Keep protocol
-- state there (for example, the handshake flag). Don't keep it in globals.
-- `settings` is a table of the final option values, keyed by option `key`.
--
-- `loom` is the host object. Its whole API is these five methods:
--
--     loom:send(bytes)        write a raw byte string to the transport
--     loom:shafts()           array of shafts raised for the current pick (1..24)
--     loom:emit(kind [,text]) report to the UI:
--                               "test_passed" | "test_failed" | "arm_up"
--                               | "arm_down"   typed events the UI acts on
--                               "error"        a problem shown to the user.
--                                              The session stays open. Call
--                                              loom:stop() to end it.
--                               "ready" | "status" | anything else
--                                              shown as status text. This is
--                                              `text`, or the kind if there
--                                              is no text.
--     loom:log(text)          write an info log line
--     loom:stop()             end the session (disconnect)
--
-- M.config.read_timeout_ms applies to every transport. The other config keys
-- are serial line settings.
--
-- A weaving pick is a set of raised shafts. The loom sets the pace. It reports
-- when its mechanical arm goes DOWN (load the next shed now) and UP (the shed
-- has been woven). We answer arm-down with the current pick's solenoids.

local M = {}

-- Display name shown in the loom picker. This is optional. It defaults to the
-- file name.
M.name = "AVL Compu-Dobby II"

-- This loom speaks a byte protocol over an RS-232 serial line.
M.transport = "serial"

-- Serial line settings. Data bits, parity and stop bits are fixed here. People
-- rarely change them, and a wrong value breaks communication with no error.
-- Only `baud` shows up as a setting. The serial transport adds that option on
-- its own and takes its starting value from `config.baud` below.
M.config = {
  baud = 9600,
  data_bits = 8,
  parity = "none",
  stop_bits = 1,
  read_timeout_ms = 100,
}

-- User-facing options. Each one has a `key`, a `label` and a `type`. The type
-- is "number" | "text" | "bool" | "enum". Each one also has a `default`, plus
-- extras for its type (number `min`/`max`, enum `choices`). The final values
-- arrive as `settings`.
--
-- The serial transport adds the baud option on its own. An option declared
-- here with key "baud" replaces that built-in entry, in the same spot in the
-- config window. You can use this to set your own min/max limits.
M.options = {
  -- Number of shafts (solenoids) on the physical loom. We send only as many
  -- solenoid groups as the loom has. The protocol tags groups 0x10 to 0x60, so
  -- 24 shafts (six groups of four) is the hard limit. Smaller looms set this
  -- lower.
  { key = "shafts", label = "Shaft count", type = "number", default = 24, min = 2, max = 24 },
}

-- Bytes we send TO the loom.
local CMD_RESET    = 0x00
local CMD_ACTIVATE = 0x7f

-- Bytes we receive FROM the loom.
local CD_TEST_PASSED = 0x00
local CD_TEST_FAILED = 0x01
local CD_ACTIVATE    = 0x03
local CD_ARM_UP      = 0x61
local CD_ARM_DOWN    = 0x62
local CD_RESEND      = 0x70  -- 0111 0000 in the AVL spec. Don't use 0xb0.

-- Turn a set of raised shafts into the Dobby II's solenoid bytes. Each byte
-- holds four shafts. The high nibble holds the group tag (0x10, 0x20, up to
-- 0x60). The low nibble holds the four shaft bits. We send one byte for each
-- group the loom has. That is ceil(shafts / 4), with a cap of six.
local function solenoids(shafts, num_shafts)
  local g = { 0, 0, 0, 0, 0, 0 }
  for _, s in ipairs(shafts) do
    if s >= 1 and s <= 24 then
      local i = (s - 1) // 4
      g[i + 1] = g[i + 1] | (1 << ((s - 1) % 4))
    end
  end
  local groups = math.min(math.ceil(num_shafts / 4), 6)
  local bytes = {}
  for i = 1, groups do
    bytes[i] = (i * 0x10) | g[i]
  end
  return string.char(table.unpack(bytes))
end

function M.on_connect(loom, state, settings)
  state.ready = false
  -- on_byte doesn't get `settings`, so save the shaft count here.
  state.shafts = math.floor(settings.shafts or 24)
end

function M.on_byte(loom, state, byte)
  if byte == CD_TEST_FAILED then
    loom:emit("test_failed")
    loom:stop()

  elseif byte == CD_TEST_PASSED then
    if not state.ready then           -- self-test passed, so wake the loom
      state.ready = true
      loom:send(string.char(CMD_RESET, CMD_ACTIVATE))
      loom:emit("ready")
    end

  elseif byte == CD_ACTIVATE then
    state.ready = true

  elseif byte == CD_ARM_DOWN or byte == CD_RESEND then
    if state.ready then               -- load the current pick's shed
      loom:send(solenoids(loom:shafts(), state.shafts) .. string.char(CMD_ACTIVATE))
      loom:emit("arm_down")
    end

  elseif byte == CD_ARM_UP then
    if state.ready then               -- the pick has been woven
      loom:emit("arm_up")
    end
  end
end

-- "Reset loom" in the UI. Send RESET and ACTIVATE again. Then wait for the
-- loom to answer with its own ACTIVATE before we act on arm signals again.
function M.on_reset(loom, state)
  state.ready = false
  loom:send(string.char(CMD_RESET, CMD_ACTIVATE))
end

return M
