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
