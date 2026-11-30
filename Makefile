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

AGENT_DIR := packages/aether-agent
AGENT_DEB_DIR ?= $(DEV_OUT)
APT_DIR := apt-repo
FLEET_DIR := fleet-dashboard

.PHONY: help test lint secret-scan validate-brand build-theme clean \
	test-licensed lint-licensed build-licensed build-licensed-dev verify-licensed-deb \
	test-ai lint-ai build-ai-dev verify-ai-deb \
	test-agent lint-agent audit-agent build-agent-dev verify-agent-deb test-apt-repo \
	test-fleet lint-fleet build-fleet audit-fleet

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
	@echo "  test-agent           aether-agent unit, integration and CLI tests"
	@echo "  lint-agent           rustfmt check and clippy with warnings denied"
	@echo "  audit-agent          cargo audit for the agent (deny warnings)"
	@echo "  build-agent-dev      development aether-agent .deb into $(DEV_OUT)"
	@echo "  verify-agent-deb     verify the aether-agent .deb in $(AGENT_DEB_DIR)"
	@echo "  test-apt-repo        channel model, promotion, GPG and real apt-get signature tests"
	@echo "  test-fleet           fleet backend (needs FLEET_TEST_DATABASE_URL) and web tests"
	@echo "  lint-fleet           TypeScript typecheck for backend and web"
	@echo "  build-fleet          compile the backend and build the web bundle"
	@echo "  audit-fleet          npm audit for backend and web (high and above)"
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

test-agent:
	cd $(AGENT_DIR) && cargo test --locked --no-fail-fast

lint-agent:
	cd $(AGENT_DIR) && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings

audit-agent:
	cd $(AGENT_DIR) && cargo audit --deny warnings

build-agent-dev:
	cd $(AGENT_DIR) && cargo build --release --locked
	$(AGENT_DIR)/packaging/build-deb.sh $(DEV_OUT)

verify-agent-deb:
	$(AGENT_DIR)/packaging/tests/verify-deb.sh $$(ls $(AGENT_DEB_DIR)/aether-agent_*.deb | head -1)

test-apt-repo:
	cd $(APT_DIR) && python3 -m pytest -q tests

test-fleet:
	@test -n "$$FLEET_TEST_DATABASE_URL" || { echo "set FLEET_TEST_DATABASE_URL to a disposable PostgreSQL database" >&2; exit 2; }
	cd $(FLEET_DIR) && npm test
	cd $(FLEET_DIR)/web && npm test

lint-fleet:
	cd $(FLEET_DIR) && npm run typecheck
	cd $(FLEET_DIR)/web && npm run typecheck

build-fleet:
	cd $(FLEET_DIR) && npm run build

audit-fleet:
	cd $(FLEET_DIR) && npm audit --audit-level=high
	cd $(FLEET_DIR)/web && npm audit --audit-level=high

clean:
	rm -rf $(OUT) build/work
	find theme-builder -name __pycache__ -type d -prune -exec rm -rf {} +
