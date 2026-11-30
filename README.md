# Project AetherOS

A Debian-based, white-label desktop and workstation OS. The distribution name, colours, assets and APT channels all come from one `brand.yaml`, so a vendor can ship its own branded build from the same source.

Licensed under the Apache License 2.0. See [LICENSE](LICENSE).

## Status

| Component | State |
|-----------|-------|
| `theme-builder/` (`aether-theme`) | Implemented and tested: manifest validation, branding render, `.deb` metapackage |
| `packages/aether-licensed` | Implemented and tested: Ed25519 licences, clock guard, grace period, D-Bus status |
| `packages/aether-agent` | Implemented and tested: non-personal heartbeat (11 allowlisted fields), channel switcher, daily timer |
| `apt-repo/` | Implemented and tested: signed canary, stable and oem suites; one-way promotion; real `apt-get` signature check |
| `fleet-dashboard/` | Implemented and tested: licence signing (Ed25519), seats, heartbeat, rollout; PostgreSQL 16 backend; React dashboard |
| `packages/aether-ai-assistant` | Implemented and tested: loopback `ask-os`, tool allowlist, polkit-gated changes. Real model inference not run here (see package README) |
| `build/`, `installer/` (live-build, Calamares) | Phase 6 |

## Quick start

```bash
make test            # run unit tests
make validate-brand  # validate the example brand manifest
make build-theme     # build build/out/aetheros-branding-desktop_1.0_all.deb
```

Requires Python 3.11+, `PyYAML`, `jsonschema`, and `dpkg-deb` for packaging.

## Creating a white-label brand

Copy `theme-builder/examples/default-brand.yaml` next to its assets, edit the values, then run `make validate-brand BRAND=path/to/brand.yaml`. See `theme-builder/aether_theme/brand.schema.json` for every field and its constraints.
