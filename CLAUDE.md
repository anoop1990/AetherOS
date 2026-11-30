# Project AetherOS: working rules

Project AetherOS is a Debian-based, white-label desktop OS. First-party code is Apache 2.0 (`SPDX-License-Identifier: Apache-2.0` header on every source file). The root `LICENSE` is the Apache 2.0 text.

## Invariants

- **No secrets in git.** Signing keys, licence private keys, tokens and `.env` files never enter the repository. `.gitignore` covers them and `make secret-scan` runs in CI.
- **Brand data comes only from `brand.yaml`.** Never hard-code `Project AetherOS`, `aetheros` or colours outside `theme-builder/examples/` and tests. Generated output must be byte-identical for identical input.
- **Validate before use.** Brand strings are constrained by `theme-builder/aether_theme/brand.schema.json`. Asset paths must stay inside the brand directory and pass magic-byte checks. Do not loosen these checks to make a build pass.
- **Build output is not source.** `build/out/`, `*.deb`, `*.iso` and `dist/` are gitignored.
- **No unsafe Rust.** `aether-licensed` and `aether-ai-assistant` forbid `unsafe_code`. Changes that need it must be discussed first.
- **The assistant is loopback-only.** No code path may connect off the machine, and prompts are never logged.
- **Devices send non-personal data only.** The heartbeat schema is strict and allowlisted. The server refuses any other field, and no personal data is stored.
- **Repository signing keys never enter git.** Only the public keyring is exported. Packages reach stable only through promotion.
- **Revocation is final.** An administrator's seat revocation cannot be undone by the device.
- **Privileged changes need approval.** The model can only propose. A confirmation from an interactive terminal and a polkit authentication are both required.
- **Licence failures never block the user.** Paid features may be disabled. Local files and base login must stay available.
- **Tests first.** New behaviour starts with a failing test. Run `make test` and `make lint` before claiming a change works.

## Layout

| Path | Purpose |
|------|---------|
| `packages/aether-agent/` | Rust device agent: non-personal heartbeat (11 fields, allowlisted), `inspect-payload`, and the APT channel switcher |
| `apt-repo/` | Signed reprepro repository: canary, stable and oem suites; one-way promotion; pinning and unattended-upgrades policy |
| `fleet-dashboard/` | Node.js and TypeScript control plane (PostgreSQL) with a React dashboard: licences, seats, heartbeats, rollout |
| `theme-builder/` | `aether-theme` CLI: validate manifest, render branding tree, build `<slug>-branding-desktop` `.deb` |
| `packages/aether-ai-assistant/` | Rust loopback AI assistant: `ask-os` CLI, per-user `aether-assistd` daemon, root-only polkit helper, desktop overlay |
| `packages/aether-licensed/` | Rust licence daemon and `aether-lic` CLI: Ed25519 licences, clock guard, fingerprint, grace period, D-Bus status |
| `theme-builder/examples/` | Reference `default-brand.yaml` and its generated assets (`tools/gen_example_assets.py`) |
| `scripts/secret-scan.sh` | Blocks committed private keys and tokens |
| `.github/workflows/` | `ci-packages.yml`, `ci-iso-build.yml`, `ci-apt-publish.yml` |
| `packages/`, `apt-repo/`, `installer/`, `build/` | Later phases (licensing, AI assistant, fleet, APT pipeline, live-build) |

## Commands

```bash
make test            # unit tests (theme-builder)
make lint            # pyflakes + byte-compile + shell syntax
make secret-scan     # key and token patterns over tracked and unignored files
make validate-brand  # validate BRAND=theme-builder/examples/default-brand.yaml
make build-theme     # build build/out/aetheros-branding-desktop_<version>_all.deb
make test-licensed   # Rust tests for aether-licensed
make lint-licensed   # rustfmt check and clippy -D warnings
make build-licensed-dev  # development .deb (committed dev root key; never for release)
make test-ai            # Rust tests for the assistant, including packaging policy
make test-agent         # aether-agent tests
make test-apt-repo      # APT channel model and the end-to-end signed repository
make test-fleet         # fleet backend and web tests (needs FLEET_TEST_DATABASE_URL)
make audit-fleet        # npm audit, high and above
make lint-ai            # rustfmt check and clippy -D warnings for the assistant
make build-ai-dev       # development ask-os / aether-assistd .deb
```

## Git

- Development branch: `claude/aetheros-execution-plan-7hc5h2`.
- Commit messages and pull requests carry the attribution lines required by the session.
