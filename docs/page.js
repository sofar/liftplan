// SPDX-License-Identifier: GPL-3.0-or-later
// The page works without this script. It adds the practice draft, shows the
// steps for one kind of computer at a time, and points the download buttons
// at the newest release.
"use strict";

// ---- Which computer? ----
{
  const names = { windows: "Windows", mac: "Mac", linux: "Linux" };
  const buttons = [...document.querySelectorAll("#systems button")];
  const show = (os) => {
    for (const b of buttons) b.setAttribute("aria-pressed", b.dataset.os === os);
    for (const k in names) document.getElementById("os-" + k).hidden = k !== os;
  };
  for (const b of buttons) b.addEventListener("click", () => show(b.dataset.os));

  const ua = navigator.userAgent;
  const guess = document.getElementById("guess");
  const touchMac = /Macintosh/.test(ua) && navigator.maxTouchPoints > 1; // iPad
  let os = null;
  if (/Android|iPhone|iPad|CrOS/.test(ua) || touchMac) os = null;
  else if (/Windows/.test(ua)) os = "windows";
  else if (/Macintosh/.test(ua)) os = "mac";
  else if (/Linux/.test(ua)) os = "linux";

  document.getElementById("systems").hidden = false;
  guess.hidden = false;
  if (os) {
    guess.textContent = `It looks like you're using ${names[os]}, so those steps are shown.`;
    document.getElementById("main-download").textContent = `Get Liftplan for ${names[os]}`;
  } else {
    guess.textContent = "Liftplan needs a Windows, Mac or Linux computer. Open this page on that computer to install it.";
  }
  show(os || "windows");
}

// ---- Newest release ----
// The links in the page already work. If GitHub answers, use its newest files.
fetch("https://api.github.com/repos/sofar/liftplan/releases/latest")
  .then((r) => (r.ok ? r.json() : Promise.reject(r.status)))
  .then((release) => {
    for (const a of document.querySelectorAll("a[data-file]")) {
      const want = new RegExp(a.dataset.file);
      const file = release.assets.find((f) => want.test(f.name));
      if (file) a.href = file.browser_download_url;
    }
  })
  .catch(() => {});

// ---- Practice draft ----
// Laid out like Liftplan. Thread 1 is on the right and pick 1 is at the top.
{
  const N = 16, SHAFTS = 4, TREADLES = 4;
  const COLORS = [["Brown", "#3b2a20"], ["Off-white", "#e6f2ef"], ["Blue", "#1f5fa8"], ["Red", "#b3262e"], ["Gold", "#e0a21b"]];
  const fill = (f) => Array.from({ length: N }, (_, i) => f(i));
  const straight = (i) => i % 4;
  const point = (i) => [0, 1, 2, 3, 2, 1][i % 6];
  const twill = [[0, 1], [1, 2], [2, 3], [3, 0]];
  const fours = (i) => (i >> 2) % 2;
  const PATTERNS = {
    "Houndstooth": [straight, twill, straight, fours, fours],
    "Plain weave": [straight, [[0, 2], [1, 3], [0, 2], [1, 3]], straight, () => 0, () => 1],
    "Twill": [straight, twill, straight, () => 2, () => 1],
    "Diamonds": [point, twill, point, () => 3, () => 1],
  };

  const canvas = document.getElementById("draft");
  const g = canvas.getContext("2d");
  const hint = document.getElementById("hint");
  const pickText = document.getElementById("pick");
  let d, brush = 2, pick = -1;

  const load = (name) => {
    const [thread, tieup, treadle, warp, weft] = PATTERNS[name];
    d = { thread: fill(thread), tieup: tieup.map((t) => new Set(t)), treadle: fill(treadle), warp: fill(warp), weft: fill(weft) };
    pick = -1;
    pickText.textContent = "";
  };

  // Cells across: the threads, the treadles and the color strip, plus two gaps.
  const COLS = N + TREADLES + 1 + 0.8, ROWS = 1 + SHAFTS + N + 0.8;
  const X2 = N + 0.4, X3 = X2 + TREADLES + 0.4;
  const Y2 = 1.4, Y3 = Y2 + SHAFTS + 0.4;

  // One entry per area: left, top, columns, rows, what it is, color, click.
  const end = (c) => N - 1 - c;
  const mark = (on) => (on ? "#282828" : "#d4d4d4");
  const color = (i) => COLORS[i][1];
  const lifted = (c, r) => d.tieup[d.treadle[r]].has(d.thread[end(c)]);
  const AREAS = [
    [0, 0, N, 1, "These are the warp colors. Click one to paint that thread.",
      (c) => color(d.warp[end(c)]), (c) => { d.warp[end(c)] = brush; }],
    [0, Y2, N, SHAFTS, "This is the threading. It says which shaft each warp thread is on.",
      (c, r) => mark(d.thread[end(c)] === SHAFTS - 1 - r), (c, r) => { d.thread[end(c)] = SHAFTS - 1 - r; }],
    [X2, Y2, TREADLES, SHAFTS, "This is the tie-up. It says which shafts each treadle lifts.",
      (c, r) => mark(d.tieup[c].has(SHAFTS - 1 - r)),
      (c, r) => { const s = SHAFTS - 1 - r; if (!d.tieup[c].delete(s)) d.tieup[c].add(s); }],
    [X2, Y3, TREADLES, N, "This is the treadling. It says which treadle you press for each pick.",
      (c, r) => mark(d.treadle[r] === c), (c, r) => { d.treadle[r] = c; }],
    [X3, Y3, 1, N, "These are the weft colors. Click one to paint that pick.",
      (c, r) => color(d.weft[r]), (c, r) => { d.weft[r] = brush; }],
    [0, Y3, N, N, "This is your cloth. It changes by itself when you click the other areas.",
      (c, r) => color(lifted(c, r) ? d.warp[end(c)] : d.weft[r]), null],
  ];

  const draw = () => {
    const width = canvas.clientWidth, cell = width / COLS, dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(cell * ROWS * dpr);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.lineWidth = 0.6;
    g.strokeStyle = "#8c8c8c";
    for (const [x, y, cols, rows, , colorAt] of AREAS) {
      for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
        g.fillStyle = colorAt(c, r);
        g.fillRect((x + c) * cell, (y + r) * cell, cell, cell);
        g.strokeRect((x + c) * cell, (y + r) * cell, cell, cell);
      }
    }
    if (pick >= 0) {
      g.lineWidth = 4;
      g.strokeStyle = "#00a7e0";
      g.strokeRect(2, (Y3 + pick) * cell, width - 4, cell);
    }
  };

  const hit = (e) => {
    const box = canvas.getBoundingClientRect(), cell = box.width / COLS;
    const px = (e.clientX - box.left) / cell, py = (e.clientY - box.top) / cell;
    for (const [x, y, cols, rows, text, , click] of AREAS) {
      const c = Math.floor(px - x), r = Math.floor(py - y);
      if (c >= 0 && r >= 0 && c < cols && r < rows) return { c, r, text, click };
    }
    return null;
  };
  canvas.addEventListener("pointermove", (e) => {
    const h = hit(e);
    if (h && hint.textContent !== h.text) hint.textContent = h.text;
  });
  canvas.addEventListener("click", (e) => {
    const h = hit(e);
    if (!h) return;
    hint.textContent = h.text;
    if (h.click) { h.click(h.c, h.r); draw(); }
  });

  const patternRow = document.getElementById("patterns");
  for (const name in PATTERNS) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = name;
    b.addEventListener("click", () => { load(name); draw(); });
    patternRow.append(b);
  }
  const colorRow = document.getElementById("colors");
  COLORS.forEach(([name, css], i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.title = name;
    b.setAttribute("aria-label", name);
    b.setAttribute("aria-pressed", i === brush);
    b.style.setProperty("--c", css);
    b.addEventListener("click", () => {
      brush = i;
      [...colorRow.children].forEach((o, j) => o.setAttribute("aria-pressed", j === i));
    });
    colorRow.append(b);
  });

  document.getElementById("treadle").addEventListener("click", () => {
    pick = (pick + 1) % N;
    const up = [...d.tieup[d.treadle[pick]]].sort().map((s) => s + 1);
    const which = up.length === 0 ? "no shafts are up"
      : up.length === 1 ? `shaft ${up[0]} is up`
      : `shafts ${up.slice(0, -1).join(", ")} and ${up.at(-1)} are up`;
    pickText.textContent = `Pick ${pick + 1} of ${N}: ${which}.`;
    draw();
  });

  load("Houndstooth");
  new ResizeObserver(draw).observe(canvas.parentElement);
}
