# cp-rs build and install.
#
#   make              build the release binary
#   make test         run the test suite
#   make clippy       run clippy (warnings are shown, not fatal)
#   make check        test + clippy
#   make install      install to $(PREFIX)/bin/$(BINNAME)
#   make uninstall    remove the installed binary
#   make clean        remove build output
#
# Variables (override on the command line or in the environment):
#   PREFIX    default /usr/local. Termux sets PREFIX itself, and that value is used.
#   BINNAME   default cp-rs. BINNAME=cp replaces the system cp, which affects every
#             script that calls cp, so do it deliberately.
#   DESTDIR   staging root for packagers.
#   CARGO     cargo command to use.

PREFIX  ?= /usr/local
BINNAME ?= cp
CARGO   ?= cargo
BIN     := target/release/cp

.PHONY: all build test clippy check install uninstall clean

all: build

build:
	$(CARGO) fmt
	$(CARGO) build --release

dev:
	$(CARGO) fmt
	$(CARGO) build

test:
	$(CARGO) test

clippy:
	$(CARGO) clippy --all-targets

check: test clippy

install: build
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m 755 "$(BIN)" "$(DESTDIR)$(PREFIX)/bin/cp"
	@echo "installed $(DESTDIR)$(PREFIX)/bin/cp"

uninstall:
	rm -f "$(DESTDIR)$(PREFIX)/bin/cp"

clean:
	$(CARGO) clean
