# SPDX-License-Identifier: GPL-3.0-or-later
# Build and install Liftplan.
#
#   make                      build a release binary
#   sudo make install         install under /usr/local
#   make install PREFIX=~/.local
#   make install DESTDIR=pkgroot PREFIX=/usr   (for packagers)
#   sudo make uninstall
#
# Build with plain `make` as your normal user first. If the program is already
# built, `make install` won't run cargo. Running cargo with sudo would leave
# files owned by root in target/.

CARGO    ?= cargo
PREFIX   ?= /usr/local
DESTDIR  ?=
BINDIR   ?= $(PREFIX)/bin
DATADIR  ?= $(PREFIX)/share
ICONDIR  ?= $(DATADIR)/icons/hicolor
DOCDIR   ?= $(DATADIR)/doc/liftplan
MIMEDIR  ?= $(DATADIR)/mime

NAME     := liftplan
INSTALL  ?= install
ICON_SIZES := 16 24 32 48 64 128 256 512

ifeq ($(OS),Windows_NT)
  EXE    := .exe
  UNAME  := Windows
else
  EXE    :=
  UNAME  := $(shell uname -s)
endif

BIN      := target/release/$(NAME)$(EXE)
# A release tarball has the built program but no source code. Then there is
# nothing to rebuild from, so `make install` uses the program as it is.
ifneq ($(wildcard Cargo.toml),)
SOURCES  := Cargo.toml Cargo.lock build.rs assets/icon-256.png $(wildcard .cargo/config.toml) $(shell find src looms -type f)
endif
DRIVERS  := $(filter-out looms/dobby2.lua,$(wildcard looms/*.lua))
VERSION  := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml 2>/dev/null | head -n 1)

.PHONY: all build test run clean notices install uninstall app tarball version

all: build

build: $(BIN)

$(BIN): $(SOURCES)
	$(CARGO) build --release --locked

test:
	$(CARGO) test --locked

run:
	$(CARGO) run --release --locked

clean:
	$(CARGO) clean

# Build a macOS app bundle, target/Liftplan.app. Drag it to /Applications to
# install it. The drivers go inside the bundle, in Contents/Resources/looms.
# This works on any system, but the program inside only runs on the system
# that built it.
APP     := target/Liftplan.app

app: $(BIN)
	rm -rf "$(APP)"
	$(INSTALL) -d "$(APP)/Contents/MacOS" "$(APP)/Contents/Resources/looms"
	$(INSTALL) -m 755 "$(BIN)" "$(APP)/Contents/MacOS/$(NAME)"
	$(INSTALL) -m 644 assets/icon.icns "$(APP)/Contents/Resources/$(NAME).icns"
	$(INSTALL) -m 644 $(DRIVERS) looms/template.lua.example "$(APP)/Contents/Resources/looms/"
	$(INSTALL) -m 644 README.md LICENSE dist/THIRD-PARTY-LICENSES.txt "$(APP)/Contents/Resources/"
	sed 's/@VERSION@/$(VERSION)/g' dist/Info.plist.in > "$(APP)/Contents/Info.plist"
	@echo "Built $(APP)"

# Rebuild the list of third-party licenses. Run this after you change any
# dependency.
notices:
	python3 dist/third-party-licenses.py

# The Compu-Dobby II driver (looms/dobby2.lua) is built into the program. The
# other drivers go to <prefix>/share/liftplan/looms. The program finds that
# folder by looking next to its own <prefix>/bin folder.
install: $(BIN)
	$(INSTALL) -d "$(DESTDIR)$(BINDIR)"
	$(INSTALL) -m 755 "$(BIN)" "$(DESTDIR)$(BINDIR)/$(NAME)$(EXE)"
	$(INSTALL) -d "$(DESTDIR)$(DATADIR)/$(NAME)/looms"
	$(INSTALL) -m 644 $(DRIVERS) looms/template.lua.example "$(DESTDIR)$(DATADIR)/$(NAME)/looms/"
	$(INSTALL) -d "$(DESTDIR)$(DOCDIR)"
	$(INSTALL) -m 644 README.md LICENSE dist/THIRD-PARTY-LICENSES.txt "$(DESTDIR)$(DOCDIR)/"
ifneq ($(filter Darwin Windows,$(UNAME)),$(UNAME))
	$(INSTALL) -d "$(DESTDIR)$(DATADIR)/applications"
	$(INSTALL) -m 644 dist/$(NAME).desktop "$(DESTDIR)$(DATADIR)/applications/$(NAME).desktop"
	$(INSTALL) -d "$(DESTDIR)$(ICONDIR)/scalable/apps"
	$(INSTALL) -m 644 assets/$(NAME).svg "$(DESTDIR)$(ICONDIR)/scalable/apps/$(NAME).svg"
	for n in $(ICON_SIZES); do \
		$(INSTALL) -d "$(DESTDIR)$(ICONDIR)/$${n}x$${n}/apps" && \
		$(INSTALL) -m 644 assets/icon-$$n.png "$(DESTDIR)$(ICONDIR)/$${n}x$${n}/apps/$(NAME).png" || exit 1; \
	done
	$(INSTALL) -d "$(DESTDIR)$(MIMEDIR)/packages"
	$(INSTALL) -m 644 dist/$(NAME)-mime.xml "$(DESTDIR)$(MIMEDIR)/packages/$(NAME).xml"
	$(refresh_desktop)
endif

# Update the desktop's caches so .wif files open in Liftplan right away. This
# is skipped when DESTDIR is set, because packages run these steps themselves.
# A missing tool is not an error.
define refresh_desktop
	@if [ -z "$(DESTDIR)" ]; then \
		command -v update-mime-database >/dev/null && update-mime-database "$(MIMEDIR)" || true; \
		command -v update-desktop-database >/dev/null && update-desktop-database -q "$(DATADIR)/applications" || true; \
		command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$(ICONDIR)" || true; \
	fi
endef

uninstall:
	rm -f "$(DESTDIR)$(BINDIR)/$(NAME)$(EXE)"
	rm -rf "$(DESTDIR)$(DATADIR)/$(NAME)"
	rm -rf "$(DESTDIR)$(DOCDIR)"
	rm -f "$(DESTDIR)$(DATADIR)/applications/$(NAME).desktop"
	rm -f "$(DESTDIR)$(ICONDIR)/scalable/apps/$(NAME).svg"
	for n in $(ICON_SIZES); do rm -f "$(DESTDIR)$(ICONDIR)/$${n}x$${n}/apps/$(NAME).png"; done
	rm -f "$(DESTDIR)$(MIMEDIR)/packages/$(NAME).xml"
ifneq ($(filter Darwin Windows,$(UNAME)),$(UNAME))
	$(refresh_desktop)
endif

# Print the version from Cargo.toml. The release workflow uses this.
version:
	@echo $(VERSION)

# Build a Linux release tarball, target/liftplan-<version>-linux-<arch>.tar.gz.
# It holds the built program and the files `make install` needs, laid out the
# same way as the source tree. So `sudo make install` works from inside it.
# The files are stored as owned by root, so unpacking with sudo doesn't give
# them to whatever user built the tarball.
TARNAME := $(NAME)-$(VERSION)-linux-$(shell uname -m)
TARDIR  := target/$(TARNAME)

tarball: $(BIN)
	rm -rf "$(TARDIR)" "$(TARDIR).tar.gz"
	$(INSTALL) -d "$(TARDIR)/target/release" "$(TARDIR)/looms" "$(TARDIR)/assets" "$(TARDIR)/dist"
	$(INSTALL) -m 755 "$(BIN)" "$(TARDIR)/target/release/"
	$(INSTALL) -m 644 Makefile README.md LICENSE "$(TARDIR)/"
	$(INSTALL) -m 644 $(DRIVERS) looms/template.lua.example "$(TARDIR)/looms/"
	$(INSTALL) -m 644 assets/$(NAME).svg $(foreach n,$(ICON_SIZES),assets/icon-$(n).png) "$(TARDIR)/assets/"
	$(INSTALL) -m 644 dist/$(NAME).desktop dist/$(NAME)-mime.xml dist/THIRD-PARTY-LICENSES.txt "$(TARDIR)/dist/"
	tar -C target --owner=0 --group=0 --numeric-owner -czf "$(TARDIR).tar.gz" "$(TARNAME)"
	@echo "Built $(TARDIR).tar.gz"
