# aether-agent

The AetherOS device agent. Once a day it sends a heartbeat with eleven non-personal fields and applies the APT channel the fleet assigns.

Licensed Apache-2.0.

## What it sends

The payload is a closed allowlist. `aether-agent inspect-payload` prints exactly what would be sent, and nothing else leaves the device.

| Field | Source |
|-------|--------|
| `device_fingerprint_hash` | SHA-256 of DMI UUID, first physical NIC MAC and first physical disk serial (the same digest the licence uses) |
| `license_id` | the verified licence, or `null` |
| `os_version` | `VERSION_ID` from `/etc/os-release` |
| `oem_slug` | the verified licence's OEM, or `null` |
| `apt_channel` | the suite in the channel file, or `unset` |
| `uptime_sec` | `/proc/uptime` (whole seconds) |
| `cpu_load_avg` | the one-minute load from `/proc/loadavg` |
| `ram_used_pct` | from `/proc/meminfo`, integer arithmetic |
| `disk_used_pct` | `df -P /` (fixed arguments, no shell) |
| `license_status` | `licensed`, `grace`, `degraded` or `unlicensed` |
| `last_apt_update` | the mtime of the apt update stamp, or `null` |

It never reads usernames, home directories, shell history, network traffic, file contents or AI prompts. A test plants all of them and checks that none appears in the output.

The server refuses any extra field. Its schema is strict.

## Commands

```bash
aether-agent inspect-payload [--sysroot DIR]    # print the payload; sends nothing
aether-agent heartbeat --endpoint URL            # send it (the timer does this daily)
aether-agent channel show                        # print the current channel
aether-agent channel set canary|stable|oem-SLUG  # root only
```

## Channel switching

A channel name is one of `canary`, `stable` or `oem-<slug>`. The repository URL and keyring come only from `/usr/share/aetheros/brand.json`, which the theme builder writes. A server reply can choose the channel, but it cannot choose a repository. The file is written atomically with mode 0644, and symlinks are refused.

## Endpoint

Set `AETHER_FLEET_ENDPOINT` in `/etc/aetheros/agent.env`. Use `https`. Plain `http` is accepted only for a loopback address, for local testing. Userinfo, whitespace and `..` segments are refused.

The seat token is stored in `/var/lib/aetheros/seat.token` (mode 0600). The licence token is sent only as the `X-Aether-License` header, and only until the device has a seat.

## Packaging

`packaging/build-deb.sh` builds `aether-agent_<version>_<arch>.deb`. It installs the binary, a daily timer (03:17 with up to one hour of jitter, persistent), the APT pin and unattended-upgrades policy as conffiles, and an empty environment template. The postinst only reloads systemd and applies the preset.

## Verification

- 29 Rust tests: payload allowlist, validators, collection from fixture system files, the inspect command, channel validation and writing, and heartbeat transport against a mock server.
- Mutations: dropping `deny_unknown_fields` and allowing plain HTTP to any host each made a test fail.
- The payload from a fixture system is accepted by the fleet server's schema, checked with the server's own code.
- `systemd-analyze verify` passes for the service and the timer.
- `cargo clippy -D warnings`, `cargo fmt --check` and `cargo audit` pass.

## Dependencies

`ed25519-dalek` 3.x. The 2.x line depends on `curve25519-dalek` 4.x, which is affected by RUSTSEC-2026-0620 (an AVX-512 arithmetic bug fixed in 5.1.0).
