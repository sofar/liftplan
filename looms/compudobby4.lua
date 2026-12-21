-- SPDX-License-Identifier: GPL-3.0-or-later AND BSD-2-Clause
--
-- Loom driver for the AVL Compu-Dobby IV and 4.5.
--
-- The Compu-Dobby II (looms/dobby2.lua) uses a short binary protocol. The
-- Compu-Dobby IV uses an ASCII protocol made of lines. Every message the loom
-- sends ends in '>'. We reply with short words that end in a carriage return.
--
-- PROTOCOL CREDIT
-- ---------------
-- The CD IV wire protocol in this file comes from the open-source DrawBoy
-- project (DrawBoy/driver.cpp). DrawBoy drives AVL Compu-Dobby I/II/III/IV
-- looms:
--
--     DrawBoy: https://github.com/MtnViewJohn/DrawBoy
--
-- Thanks to the DrawBoy authors for writing it down in readable source. This
-- file is under the GPL (see LICENSE). It also carries DrawBoy's license
-- notice, copied here as DrawBoy's terms require:
--
--   BSD 2-Clause License
--
--   Copyright (c) 2024, Mark Lentczner <mark@glyphic.com>
--   Copyright (c) 2024, John Horigan <john@glyphic.com>
--   All rights reserved.
--
--   Redistribution and use in source and binary forms, with or without
--   modification, are permitted provided that the following conditions are
--   met:
--
--   1. Redistributions of source code must retain the above copyright
--      notice, this list of conditions and the following disclaimer.
--
--   2. Redistributions in binary form must reproduce the above copyright
--      notice, this list of conditions and the following disclaimer in the
--      documentation and/or other materials provided with the distribution.
--
--   THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
--   IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
--   THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
--   PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
--   CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
--   EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
--   PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
--   PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
--   LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
--   NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
--   SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
--
-- Driver interface (see dobby2.lua for the full contract):
--   M.transport / M.config / M.options   declared at load time
--   on_connect(loom, state, settings)    once, when the port opens
--   on_byte(loom, state, byte)           for each byte received
--   on_reset(loom, state)                optional, on a UI reset
-- Host object `loom`: send / shafts / emit / log / stop.

local M = {}

-- Display name shown in the loom picker. This is optional. It defaults to the
-- file name. This driver speaks the CD IV ASCII protocol, which covers only the
-- Compu-Dobby IV and 4.5. The older Compu-Dobby I/II/III use a different binary
-- protocol, and this driver doesn't handle them. The Dobby II has the built-in
-- driver.
M.name = "AVL Compu-Dobby IV / 4.5"

-- The CD IV shows up as a USB virtual serial port at 9600 8N1. You can also
-- reach it over TCP. To do that, copy this file and set M.transport = "tcp".
-- The app then asks for a host:port in place of a serial device. The byte
-- protocol below is the same either way.
M.transport = "serial"

M.config = {
  baud = 9600,
  data_bits = 8,
  parity = "none",
  stop_bits = 1,
  read_timeout_ms = 100,
}

M.options = {
  -- A positive dobby raises the shafts you energize. A negative dobby lowers
  -- them, so the raised shed is every shaft you did not energize. "auto" uses
  -- the polarity the loom reports in its greeting. Change it only if that is
  -- wrong.
  { key = "polarity", label = "Dobby polarity", type = "enum", default = "auto",
    choices = { "auto", "positive", "negative" } },
  -- Shaft count. This is used only when the loom's greeting gives no count.
  -- A count in the greeting always wins. A negative dobby needs this number.
  -- It energizes every shaft up to this count that is not in the raised shed.
  { key = "shafts", label = "Shaft count (if not reported)", type = "number",
    default = 24, min = 4, max = 40 },
  -- The CD IV asks for a password after its greeting. The AVL default is
  -- "chico".
  { key = "password", label = "Loom password", type = "text", default = "chico" },
}

-- Collect bytes into a full loom message. CD IV output can be upper or lower
-- case, and it may have stray CR or LF bytes between messages. We lowercase the
-- text and drop CR and LF. A '>' ends the message, and the returned line keeps
-- it. A line can grow past MAX_LINE with no '>', for example from noise at the
-- wrong baud rate. We throw that line away so the buffer can't grow forever.
local MAX_LINE = 256

local function feed(loom, state, byte)
  if byte == 0x0d or byte == 0x0a then
    return nil
  end
  local ch = string.char(byte):lower()
  state.line = (state.line or "") .. ch
  if #state.line > MAX_LINE then
    loom:log(string.format(
      "warning: discarding %d bytes without a '>' terminator (wrong baud rate?)",
      #state.line))
    state.line = ""
    return nil
  end
  if byte == 0x3e then -- '>'
    local line = state.line
    state.line = ""
    return line
  end
  return nil
end

-- Work out which shafts to energize for the current pick. loom:shafts() is the
-- raised shed in draft terms, with rising or sinking shed already applied. A
-- positive dobby energizes exactly that set. A negative dobby energizes every
-- other shaft, up to the loom's shaft count.
local function energized(loom, state)
  local raised = loom:shafts()
  local negative
  if state.polarity == "positive" then
    negative = false
  elseif state.polarity == "negative" then
    negative = true
  else
    negative = state.hw_negative == true -- "auto" follows the greeting
  end

  if not negative then
    return raised
  end

  local is_raised = {}
  for _, s in ipairs(raised) do is_raised[s] = true end
  local out = {}
  for s = 1, (state.shaft_count or state.shafts_fallback) do
    if not is_raised[s] then out[#out + 1] = s end
  end
  return out
end

-- Load the current pick's shed into the loom. An empty set closes the shed
-- (clear). Otherwise we send the shaft numbers, counting from 1.
local function send_pick(loom, state)
  local shafts = energized(loom, state)
  if #shafts == 0 then
    loom:send("clear\r")
  else
    local parts = {}
    for _, s in ipairs(shafts) do parts[#parts + 1] = tostring(s) end
    loom:send("pick " .. table.concat(parts, ",") .. "\r")
  end
end

function M.on_connect(loom, state, settings)
  state.line = ""
  state.greeted = false
  state.shaft_count = nil
  state.hw_negative = false
  -- on_byte doesn't get `settings`, so save what it needs here.
  state.polarity = settings.polarity or "auto"
  state.password = settings.password or "chico"
  state.shafts_fallback = math.floor(settings.shafts or 24)
  -- Poke the loom. It answers with its greeting line.
  loom:send("\r")
end

function M.on_byte(loom, state, byte)
  local line = feed(loom, state, byte)
  if not line then return end

  if not state.greeted and line:find("^<compu%-dobby iv,") then
    -- For example "<compu-dobby iv, 24 pos dobby ...>"
    state.shaft_count = tonumber(line:match("<compu%-dobby iv,%s*(%d+)"))
    if line:find("neg dobby") then
      state.hw_negative = true
    elseif line:find("pos dobby") then
      state.hw_negative = false
    end
    state.greeted = true
    loom:log("greeting: " .. line)
    loom:emit("ready", string.format("CD IV: %s shafts, %s dobby",
      state.shaft_count and tostring(state.shaft_count)
        or (tostring(state.shafts_fallback) .. " (configured)"), state.hw_negative and "negative" or "positive"))

  elseif line == "<password:>" then
    loom:send((state.password or "chico") .. "\r")

  elseif line == "<down>" then
    -- The shed is open, so it is safe to drive the solenoids for this pick.
    send_pick(loom, state)
    loom:emit("arm_down")

  elseif line == "<up>" then
    -- The pick has been woven. The UI moves to the next pick.
    loom:emit("arm_up")

  elseif line == "<arm null>" then
    loom:emit("status", "arm neutral")

  elseif line == "<ready>" then
    -- The loom accepted a command (flow control). There is nothing to do.
    loom:log("ready")

  elseif line == "<what>" then
    loom:emit("error", "loom protocol confusion (<what>)")

  elseif line:find("^<error") then
    loom:emit("error", line)

  else
    loom:log("unhandled: " .. line)
  end
end

function M.on_reset(loom, state)
  -- Close the shed and start the greeting handshake again.
  loom:send("clear\r")
  state.line = ""
  state.greeted = false
  loom:send("\r")
end

return M
