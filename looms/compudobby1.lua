-- SPDX-License-Identifier: GPL-3.0-or-later
-- Loom driver for the AVL Compu-Dobby I (the original Compu-Dobby).
--
-- The Compu-Dobby I, II and III all use the same binary weaving protocol. The
-- CD IV moved to ASCII (see looms/compudobby4.lua). This driver speaks the
-- binary protocol for the original CD I. The CD I differs from the II and III
-- only in its serial line settings. It powers up at 1200 baud with 7 data
-- bits, even parity and 2 stop bits (7E2). Apart from that, the bytes on the
-- wire match looms/compudobby3.lua and the built-in dobby2.lua.
--
-- PROTOCOL SOURCE AND CREDIT
-- --------------------------
-- This driver follows AVL's official interface specification. The built-in
-- Compu-Dobby II driver is based on the same documents:
--
--     "AVL Compu-Dobby Definitions", Section II, December 1, 1991,
--         Rev. 02P-21986 (serial parameters and the command-code table), and
--     "Operation Summary for AVL Looms -- Compu-Dobby Interface", Section I,
--         Rev. 02P-82786.
--
-- Section II gives the CD I line settings used below (1200 baud, 7E2).
-- Software can change all of them. The open-source DrawBoy project uses the
-- same settings (https://github.com/MtnViewJohn/DrawBoy, BSD 2-Clause, (c) 2024
-- Mark Lentczner and John Horigan). DrawBoy ends each pick with 0x07. The AVL
-- spec says to end it with Activate (0x7F), and that is what this driver sends.
--
-- Driver interface (dobby2.lua describes it in full):
--   The callbacks are on_connect, on_byte and on_reset.
--   The host object `loom` has send / shafts / emit / log / stop.

local M = {}

-- Display name shown in the loom picker.
M.name = "AVL Compu-Dobby I"

-- Binary protocol over RS-232. The CD I powers up at 1200 baud, 7E2. The spec
-- lets software change these settings. This driver keeps the power-up
-- defaults. That is simpler, and it avoids changing settings mid-session.
M.transport = "serial"
M.config = {
  baud = 1200,
  data_bits = 7,
  parity = "even",
  stop_bits = 2,
  read_timeout_ms = 100,
}

M.options = {
  -- Number of shafts (solenoids) on the loom. This sets how many solenoid
  -- group bytes we send. The protocol tags groups 0x10 to 0x60, so 24 shafts
  -- (six groups of four) is the hard limit. The original CD I often had 16.
  { key = "shafts", label = "Shaft count", type = "number", default = 16, min = 2, max = 24 },
}

-- Bytes we send TO the loom.
local CMD_RESET    = 0x00  -- software reset
local CMD_ACTIVATE = 0x7f  -- "activate" ends a block sent by the computer

-- Bytes we receive FROM the loom.
local CD_TEST_PASSED = 0x00  -- power-on self test passed
local CD_TEST_FAILED = 0x01  -- power-on self test failed
local CD_ACTIVATE    = 0x03  -- "activate" ends a block sent by the loom
local CD_ARM_UP      = 0x61  -- shed closed, pick woven
local CD_ARM_DOWN    = 0x62  -- shed open, load the next pick now
local CD_RESEND      = 0x70  -- loom asks us to resend our last block

-- Turn the current pick's raised shafts into solenoid bytes. Each byte holds
-- four shafts. The high nibble is a group tag. It is 0x10 for shafts 1-4, 0x20
-- for 5-8, and so on up to 0x60 for 21-24. The low nibble holds the four shaft
-- bits. Activate (0x7F) comes after the last group. loom:shafts() is the
-- raised shed in draft terms, with rising or sinking shed already applied. A
-- "1" bit activates (raises) that shaft, so we send the set as it is.
local function solenoids(loom, state)
  local g = { 0, 0, 0, 0, 0, 0 }
  for _, s in ipairs(loom:shafts()) do
    if s >= 1 and s <= 24 then
      local i = (s - 1) // 4
      g[i + 1] = g[i + 1] | (1 << ((s - 1) % 4))
    end
  end
  local groups = math.min(math.ceil(state.shafts / 4), 6)
  local bytes = {}
  for i = 1, groups do
    bytes[i] = (i * 0x10) | g[i]
  end
  bytes[#bytes + 1] = CMD_ACTIVATE
  return string.char(table.unpack(bytes))
end

function M.on_connect(loom, state, settings)
  state.ready = false
  -- on_byte doesn't get `settings`, so save what it needs here.
  state.shafts = math.floor(settings.shafts or 16)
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
      loom:send(solenoids(loom, state))
      loom:emit("arm_down")
    end

  elseif byte == CD_ARM_UP then
    if state.ready then               -- the pick has been woven
      loom:emit("arm_up")
    end
  end
end

function M.on_reset(loom, state)
  state.ready = false
  loom:send(string.char(CMD_RESET, CMD_ACTIVATE))
end

return M
