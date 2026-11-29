# SPDX-License-Identifier: Apache-2.0
# Project AetherOS build entry points.

SHELL := /bin/bash
PYTHON ?= python3
BRAND ?= theme-builder/examples/default-brand.yaml
OUT ?= build/out

.PHONY: help test lint secret-scan validate-brand build-theme clean

help:
	@echo "Targets:"
	@echo "  test            run all unit tests"
	@echo "  lint            static checks (pyflakes, byte-compile, shell syntax)"
	@echo "  secret-scan     fail if tracked or new files contain key or token material"
	@echo "  validate-brand  validate BRAND=$(BRAND)"
	@echo "  build-theme     build the <slug>-branding-desktop .deb into $(OUT)"
	@echo "  clean           remove build outputs"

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

clean:
	rm -rf $(OUT) build/work
	find theme-builder -name __pycache__ -type d -prune -exec rm -rf {} +
