# SPDX-License-Identifier: Apache-2.0
# Project AetherOS build entry points.

SHELL := /bin/bash
PYTHON ?= python3
BRAND ?= theme-builder/examples/default-brand.yaml
OUT ?= build/out

LICENSED_DIR := packages/aether-licensed
LICENSE_ROOT_PUB ?=
DEV_OUT ?= build/dev

AI_DIR := packages/aether-ai-assistant
AI_DEB_DIR ?= $(DEV_OUT)

.PHONY: help test lint secret-scan validate-brand build-theme clean \
	test-licensed lint-licensed build-licensed build-licensed-dev verify-licensed-deb \
	test-ai lint-ai build-ai-dev verify-ai-deb

help:
	@echo "Targets:"
	@echo "  test                 run all unit tests (theme-builder)"
	@echo "  lint                 static checks (pyflakes, byte-compile, shell syntax)"
	@echo "  secret-scan          fail if tracked or new files contain key or token material"
	@echo "  validate-brand       validate BRAND=$(BRAND)"
	@echo "  build-theme          build the <slug>-branding-desktop .deb into $(OUT)"
	@echo "  test-licensed        aether-licensed unit and integration tests"
	@echo "  lint-licensed        rustfmt check and clippy with warnings denied"
	@echo "  build-licensed       release .deb; needs LICENSE_ROOT_PUB=<vendor root public key file>"
	@echo "  build-licensed-dev   development .deb with the committed dev root key (never release)"
	@echo "  verify-licensed-deb  verify the aether-licensed .deb in $(AI_DEB_DIR)"
	@echo "  test-ai              aether-ai-assistant unit, integration and packaging tests"
	@echo "  lint-ai              rustfmt check and clippy with warnings denied"
	@echo "  build-ai-dev         development ask-os / aether-assistd .deb into $(DEV_OUT)"
	@echo "  verify-ai-deb        verify the aether-ai-assistant .deb in $(AI_DEB_DIR)"
	@echo "  clean                remove build outputs"

test:
	cd theme-builder && $(PYTHON) -m pytest -q

lint:
	$(PYTHON) -m pyflakes theme-builder/aether_theme theme-builder/tests theme-builder/tools
	$(PYTHON) -m compileall -q theme-builder/aether_theme theme-builder/tests theme-builder/tools
	bash -n scripts/secret-scan.sh

secret-scan:
	bash scripts/secret-scan.sh

validate-brand:
	PYTHONPATH=theme-builder $(PYTHON) -m aether_theme validate $(BRAND)

build-theme:
	PYTHONPATH=theme-builder $(PYTHON) -m aether_theme build-deb $(BRAND) --out $(OUT)

test-licensed:
	cd $(LICENSED_DIR) && cargo test --locked

lint-licensed:
	cd $(LICENSED_DIR) && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings

build-licensed:
	@test -n "$(LICENSE_ROOT_PUB)" || { echo "set LICENSE_ROOT_PUB to the vendor root public key file" >&2; exit 2; }
	cd $(LICENSED_DIR) && AETHER_RELEASE_BUILD=1 AETHER_LICENSE_PUBKEY=$(abspath $(LICENSE_ROOT_PUB)) cargo build --release --locked
	$(LICENSED_DIR)/packaging/build-deb.sh $(OUT)

build-licensed-dev:
	cd $(LICENSED_DIR) && cargo build --release --locked
	$(LICENSED_DIR)/packaging/build-deb.sh $(DEV_OUT)

LICENSED_DEB_DIR ?= $(DEV_OUT)

verify-licensed-deb:
	$(LICENSED_DIR)/packaging/tests/verify-deb.sh $$(ls $(LICENSED_DEB_DIR)/aether-licensed_*.deb | head -1)

test-ai:
	cd $(AI_DIR) && cargo test --locked --no-fail-fast

lint-ai:
	cd $(AI_DIR) && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings

build-ai-dev:
	cd $(AI_DIR) && cargo build --release --locked
	$(AI_DIR)/packaging/build-deb.sh $(DEV_OUT)

verify-ai-deb:
	$(AI_DIR)/packaging/tests/verify-deb.sh $$(ls $(AI_DEB_DIR)/aether-ai-assistant_*.deb | head -1)

clean:
	rm -rf $(OUT) build/work
	find theme-builder -name __pycache__ -type d -prune -exec rm -rf {} +
