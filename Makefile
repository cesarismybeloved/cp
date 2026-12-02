# cp-rs build and install.
#
#   make              build the release binary
#   make fmt          format the source with rustfmt (build does not do it)
#   make dev          build the debug binary
#   make test         run the test suite
#   make clippy       run clippy (warnings are shown, not fatal)
#   make check        test + clippy
#   make install      install to $(PREFIX)/bin/$(BINNAME)
#   make uninstall    remove $(PREFIX)/bin/$(BINNAME)
#   make clean        remove build output
#
# Variables (override on the command line or in the environment):
#   PREFIX    default /usr/local. Termux sets PREFIX itself, and that value is used.
#   BINNAME   default cp-rs. BINNAME=cp replaces the system cp, which affects every
#             script that calls cp, so do it deliberately.
#   DESTDIR   staging root for packagers.
#   CARGO     cargo command to use.

PREFIX  ?= /usr/local
BINNAME ?= cp-rs
CARGO   ?= cargo
BIN     := target/release/cp

.PHONY: all build dev fmt test clippy check install uninstall clean

all: build

build:
	$(CARGO) build --release

dev:
	$(CARGO) build

fmt:
	$(CARGO) fmt

test:
	$(CARGO) test

ever:
	$(CARGO) fmt
	$(CARGO) clippy --all-targets
	$(CARGO) test

clippy:
	$(CARGO) clippy --all-targets

check: test clippy

install: build
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m 755 "$(BIN)" "$(DESTDIR)$(PREFIX)/bin/$(BINNAME)"
	@echo "installed $(DESTDIR)$(PREFIX)/bin/$(BINNAME)"

uninstall:
	rm -f "$(DESTDIR)$(PREFIX)/bin/$(BINNAME)"

clean:
	$(CARGO) clean
