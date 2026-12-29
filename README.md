# Liftplan

Liftplan lets you design weaving drafts and weave them on a dobby loom that a
computer controls. It saves drafts as
[WIF](https://github.com/WIF-Format/WIFStandard) files, the common format
that most weaving programs can open.

**New to Liftplan?** The [Liftplan website](https://sofar.github.io/liftplan/)
shows how to install and use it, step by step, with pictures.

The source code and issue tracker are at
<https://github.com/sofar/liftplan>.

## Features

- **Draft editor.** Edit the threading, the tie-up and the treadling, or use a
  lift plan instead. The drawdown updates as you work. You can switch a draft
  between tie-up form and lift-plan form, and the cloth stays the same.
- **Editing tools.** Insert or delete ends and picks, and paint warp and weft
  colors from a palette of 16 colors. You can undo and redo every change.
- **Views.** Zoom in and out, and turn on grid lines and numbers. You can
  also show a simulated fabric view.
- **WIF files.** Liftplan reads and writes WIF 1.1. It can open files from
  older or unusual files, such as ones with old Mac line endings or Latin-1
  text. If a line in a file is broken, Liftplan skips that line and
  logs a warning. The rest of the file still opens.
- **Weave mode.** The loom sets the pace. Each time you press the treadle,
  Liftplan sends the next pick. Click any row to start weaving from there.
- **Thread mode.** Liftplan raises the shaft for each end in turn. This helps
  you thread the loom.
- **Loom drivers in Lua.** Each loom has a small driver script. You can add
  support for a new loom without rebuilding Liftplan. Drivers can talk to a
  loom over a serial port or over the network (TCP or UDP).

### Supported looms

| Loom | Driver file |
|---|---|
| AVL Compu-Dobby I | `looms/compudobby1.lua` |
| AVL Compu-Dobby II | `looms/dobby2.lua` (built into the program) |
| AVL Compu-Dobby III | `looms/compudobby3.lua` |
| AVL Compu-Dobby IV and 4.5 | `looms/compudobby4.lua` |

To add a loom, copy `looms/template.lua.example`. Its comments explain every
part of a driver.

## Download

Ready-built copies for Linux, Windows and macOS are on the
[releases page](https://github.com/sofar/liftplan/releases).

- **Linux:** unpack `liftplan-<version>-linux-x86_64.tar.gz`, go into the
  folder, and run `sudo make install`. You need `make`, but no compiler.
- **Windows:** run `LiftplanSetup-<version>.exe`. If you'd rather not install
  anything, use the `.zip` and run `liftplan.exe` from the unpacked folder.
- **macOS:** unzip `Liftplan-<version>-macos.zip` and drag `Liftplan.app` to
  your Applications folder. It runs on both Apple Silicon and Intel Macs.

These builds aren't signed, so Windows and macOS warn you the first time:

- On Windows, a blue "Windows protected your PC" box may show. Click
  **More info**, then **Run anyway**.
- On macOS, the first open is blocked. Open **System Settings**, go to
  **Privacy & Security**, and click **Open Anyway** next to the Liftplan
  message.

## Build and install

You need these to build Liftplan:

- A Rust toolchain
- A C compiler, because Liftplan builds its own copy of Lua
- On Linux, `pkg-config` and the libudev headers. The package is called
  `libudev-dev` on Debian and Ubuntu, and `systemd-devel` on Fedora.

On Linux, the Open and Save windows come from the XDG desktop portal, so your
desktop needs to provide one.

```sh
make                          # build target/release/liftplan
sudo make install             # install under /usr/local
make install PREFIX=~/.local  # install just for your user
sudo make uninstall
```

`make install` copies the program, the extra loom drivers, the desktop entry
and the icons. On Linux it also adds a WIF file type, so double-clicking a
`.wif` file opens it in Liftplan. The drivers go to `<prefix>/share/liftplan/looms`. The install
step never runs cargo, so it won't build anything as root. Run plain `make`
first. Packagers can set `DESTDIR` and `PREFIX`.

On Windows, build with `cargo build --release`. Then make the installer with
Inno Setup and the script `dist/liftplan.iss`.

On macOS, install the Xcode command line tools (`xcode-select --install`) and
Rust from <https://rustup.rs>. Then run `make app`. This builds
`target/Liftplan.app`, which you can drag to your Applications folder. You
can also run `sudo make install` to put the `liftplan` command in
`/usr/local/bin`. To open a WIF file, use Open, or drag the file onto the
Liftplan window. Double-clicking a `.wif` file in Finder doesn't open it in
Liftplan yet. The macOS build hasn't been tested much, so please report any
problems.

Other make targets:

- `make test` runs the tests.
- `make run` builds and starts Liftplan.
- `make clean` deletes the build output.
- `make tarball` builds the Linux release tarball in `target/`.
- `make notices` rebuilds `dist/THIRD-PARTY-LICENSES.txt`. Run it after you
  change any dependency.

## Running Liftplan

```sh
liftplan                 # opens the file you used last
liftplan draft.wif       # opens draft.wif
liftplan --help          # shows the options
```

You can also drag a WIF file onto the Liftplan window to open it.

On Linux, WIF files get the file type `application/x-wif`. WIF has no
official file type, so Liftplan defines this one. Your desktop treats a file
as WIF when its name ends in `.wif`, or when its first line is `[WIF]`.

## Where Liftplan keeps files

Settings live in `~/.config/liftplan/`. If you set `$XDG_CONFIG_HOME`,
Liftplan uses `$XDG_CONFIG_HOME/liftplan` instead. On Windows the folder is
`%APPDATA%\liftplan`. Liftplan saves your loom settings there. It also
remembers the last file you opened, and opens it again at the next start.

Liftplan loads loom drivers from each of these folders that exists:

1. `looms/` next to the program (used by portable and Windows installs)
2. `<prefix>/share/liftplan/looms/` (used by `make install`)
3. `Contents/Resources/looms/` inside `Liftplan.app` (used on macOS)
4. `~/.config/liftplan/looms/` (for your own drivers)
5. `looms/` in the current folder (handy when you run from the source code)

## Keyboard shortcuts

| Keys | What they do |
|---|---|
| Ctrl+Z | Undo |
| Ctrl+Y or Ctrl+Shift+Z | Redo |
| I | Turn the insert tool on or off (Edit mode) |
| Delete or Backspace | Turn the delete tool on or off (Edit mode) |
| Esc | Turn off the insert or delete tool |
| F | Show or hide the fabric view |
| G | Show or hide grid lines |
| N | Show or hide numbers |
| Ctrl+0 | Zoom to 100% |
| Ctrl+9 | Zoom to fit the whole draft |
| Ctrl+scroll wheel, or pinch | Zoom |
| Space+drag, or middle-button drag | Move the view |
| Ctrl+click in the treadling | Add or remove a treadle on that pick |

## License

Copyright (C) 2026 <sofar@foo-projects.org>

Liftplan is free software. You can share it and change it under the terms of
the GNU General Public License, version 3 or (at your option) any later
version. The full text is in [LICENSE](LICENSE).

Some parts come from other people:

- `looms/compudobby4.lua` is based on
  [DrawBoy](https://github.com/MtnViewJohn/DrawBoy) by Mark Lentczner and
  John Horigan. The file keeps their BSD 2-Clause license notice.
- The test files in `tests/wif/` have their own licenses (MIT and
  CC BY 4.0). See `tests/wif/ATTRIBUTION.md`.
- `dist/THIRD-PARTY-LICENSES.txt` lists the license of every outside library
  and font built into the program.

AVL and Compu-Dobby are trademarks of their owners. Liftplan has no link to
AVL Looms, and AVL does not endorse it. This README uses those names only to
say which looms Liftplan works with.
