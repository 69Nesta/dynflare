BIN        := dynflare
PREFIX     ?= /usr/local
BINDIR     ?= $(PREFIX)/bin
SYSCONFDIR ?= /etc
ENVFILE    ?= $(SYSCONFDIR)/$(BIN).env
UNITDIR    ?= /etc/systemd/system
DESTDIR    ?=

CARGO      ?= cargo
TARGET     := target/release/$(BIN)

.PHONY: all build run dry-run install uninstall install-service uninstall-service \
        enable disable status logs clean help

all: build

help:
	@echo "make build              Build the release binary"
	@echo "make run                Run locally (reads .env)"
	@echo "make dry-run            Check once without changing anything"
	@echo "sudo make install       Install $(BIN) to $(BINDIR)"
	@echo "sudo make install-service  Install binary, $(ENVFILE) and the systemd unit"
	@echo "sudo make enable        Enable and start the service"
	@echo "sudo make disable       Stop and disable the service"
	@echo "make status | logs      Service status / follow logs"
	@echo "sudo make uninstall     Remove binary, unit (keeps $(ENVFILE))"
	@echo "Variables: PREFIX=$(PREFIX) DESTDIR=$(DESTDIR)"

build:
	$(CARGO) build --release

run:
	$(CARGO) run --release --

dry-run:
	$(CARGO) run --release -- --dry-run --once

# Install does not build, so cargo never runs as root: `make && sudo make install`.
install:
	@test -x $(TARGET) || { echo "$(TARGET) not found: run 'make' first (without sudo)"; exit 1; }
	install -d $(DESTDIR)$(BINDIR)
	install -m 755 $(TARGET) $(DESTDIR)$(BINDIR)/$(BIN)

install-service: install
	install -d $(DESTDIR)$(UNITDIR)
	sed -e 's|@BINDIR@|$(BINDIR)|g' -e 's|@ENVFILE@|$(ENVFILE)|g' \
		$(BIN).service > $(DESTDIR)$(UNITDIR)/$(BIN).service
	chmod 644 $(DESTDIR)$(UNITDIR)/$(BIN).service
	install -d $(DESTDIR)$(SYSCONFDIR)
	@if [ -e $(DESTDIR)$(ENVFILE) ]; then \
		echo "Keeping existing $(ENVFILE)"; \
	else \
		install -m 600 .env.example $(DESTDIR)$(ENVFILE); \
		echo "Created $(ENVFILE): put your token and zone ID in it"; \
	fi
	@if [ -z "$(DESTDIR)" ]; then systemctl daemon-reload; fi
	@echo "Then run: sudo make enable"

enable:
	systemctl enable --now $(BIN)

disable:
	-systemctl disable --now $(BIN)

status:
	systemctl status $(BIN)

logs:
	journalctl -u $(BIN) -f

uninstall-service:
	@if [ -z "$(DESTDIR)" ]; then systemctl disable --now $(BIN) || true; fi
	rm -f $(DESTDIR)$(UNITDIR)/$(BIN).service
	@if [ -z "$(DESTDIR)" ]; then systemctl daemon-reload; fi

uninstall:
	@if [ -e $(DESTDIR)$(UNITDIR)/$(BIN).service ]; then $(MAKE) uninstall-service; fi
	rm -f $(DESTDIR)$(BINDIR)/$(BIN)
	@echo "Left $(ENVFILE) in place (contains your token); delete it by hand if wanted"

clean:
	$(CARGO) clean
