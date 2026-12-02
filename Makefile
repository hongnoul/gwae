BIN    := target/release/gwae
DEV_BIN := target/debug/gwae
CARGO  ?= cargo

CONFIG_DIR  := $(if $(XDG_CONFIG_HOME),$(XDG_CONFIG_HOME)/gwae,$(HOME)/.config/gwae)
CONFIG_FILE := $(CONFIG_DIR)/gwae.toml

.PHONY: build install install-keep reset-config dev dev-build

build:
	$(CARGO) build --release

dev-build:
	$(CARGO) build
	@if command -v codesign >/dev/null 2>&1; then \
		codesign -f -s - "$(DEV_BIN)" >/dev/null 2>&1 || true; \
	fi

dev: dev-build
	trap 'if [ -z "$${NO_INSTALL:-}" ]; then $(MAKE) install-keep || echo "dev-exit install failed (stable gwae unchanged)"; fi' EXIT; \
	if [ "$${WATCH:-1}" = "1" ]; then export GWAE_DEV_WATCH=1; fi; \
	GWAE_DEV_RELOAD=1 "$(DEV_BIN)" $(ARGS)

install: build $(if $(KEEP_CONFIG),,reset-config)
	@dir="$${PREFIX:-}"; \
	receipt="$${XDG_STATE_HOME:-$$HOME/.local/state}/gwae/install.toml"; \
	if [ -z "$$dir" ] && [ -f "$$receipt" ]; then \
		dir="$$(sed -n 's/^dir *= *"\(.*\)"$$/\1/p' "$$receipt" | head -1)"; \
		[ -n "$$dir" ] && [ -d "$$dir" ] && [ -w "$$dir" ] || dir=""; \
	fi; \
	if [ -z "$$dir" ]; then \
		for d in $$(printf '%s' "$$PATH" | tr ':' '\n'); do \
			case "$$d" in *bin) \
				if [ -w "$$d" ] || mkdir -p "$$d" 2>/dev/null; then dir="$$d"; break; fi;; \
			esac; \
		done; \
		[ -n "$$dir" ] || dir="$$(HOME=$$HOME; echo $$HOME/.local/bin)"; \
	fi; \
	mkdir -p "$$dir"; \
	tmp="$$dir/gwae.new"; \
	cp "$(BIN)" "$$tmp"; \
	chmod 755 "$$tmp"; \
	if command -v codesign >/dev/null 2>&1; then \
		codesign -f -s - "$$tmp" >/dev/null 2>&1 || true; \
	fi; \
	mv -f "$$tmp" "$$dir/gwae"; \
	echo "installed gwae -> $$dir/gwae (atomic: cp .new -> codesign -> mv)"; \
	if [ -f "$${XDG_STATE_HOME:-$$HOME/.local/state}/gwae/install.toml" ]; then \
		echo "note: kept existing install receipt (dev install does not claim the upgrade route)"; \
	fi; \
	for other in $$HOME/.local/bin/gwae $$HOME/.cargo/bin/gwae $$HOME/.bun/bin/gwae /opt/homebrew/bin/gwae /usr/local/bin/gwae; do \
		[ -f "$$other" ] && [ "$$other" != "$$dir/gwae" ] || continue; \
		cmp -s "$$dir/gwae" "$$other" && continue; \
		echo "warning: a different gwae is also at $$other; whichever comes first on your PATH wins (PREFIX=$$(dirname $$other) make install-keep to update it)"; \
	done

install-keep:
	@$(MAKE) install KEEP_CONFIG=1

reset-config:
	@if [ -e "$(CONFIG_FILE)" ]; then \
		bak="$(CONFIG_FILE).bak.$$(date +%Y%m%d%H%M%S)"; \
		mv "$(CONFIG_FILE)" "$$bak"; \
		echo "cleared preferences: $(CONFIG_FILE) -> $$bak"; \
	else \
		echo "no preferences at $(CONFIG_FILE); already a first run"; \
	fi
