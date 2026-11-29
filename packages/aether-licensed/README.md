# aether-licensed

Offline Ed25519 licence verification, clock-rollback guard, hardware fingerprint,
and status reporting for Project AetherOS. Ships as `aether-licensed` (systemd
daemon) and `aether-lic` (CLI). Licensed Apache-2.0.

## Guarantee

A licence problem never blocks local files or base login. Every status reports
`local_access: true`. A problem only removes paid feature flags:

| State | Trigger | Paid features | Local access |
|-------|---------|---------------|--------------|
| `licensed` | valid, unexpired, hardware and clock checks pass | enabled | yes |
| `grace` | expired less than 14 days ago | enabled (`grace_days_left` shown) | yes |
| `degraded` | expired more than 14 days ago, clock rollback or tamper, hardware mismatch, fingerprint unavailable | disabled | yes |
| `unlicensed` | no licence, bad signature, invalid licence | disabled | yes |

## Licence token

```
AETHER1.<base64url(payload JSON)>.<base64url(Ed25519 signature)>
```

The signature covers the exact payload bytes, so no JSON canonicalisation is
needed. Verification uses `verify_strict` and runs before the payload is parsed.

Payload fields: `license_id`, `tenant_id`, `oem_slug`, `max_seats`, `issued_at`,
`expires_at`, optional `hardware_hash` (64 lowercase hex), optional
`feature_flags`. Unknown fields are rejected. Each string is checked against an
allowlist. Token size is limited to 16 KiB and payload to 8 KiB.

The verification root is embedded at build time from a public key file. Only
the public half is ever in the repository or the binary.

## Clock guard

The anchor at `/var/lib/aetheros/.clock_anchor` records the highest time this
device has accepted (`high_water`). It is written atomically with mode 0600.
Its checksum detects accidental or casual edits. A root attacker can still
recompute the checksum, so the root-owned file is the real protection here.

- A reading more than 300 s before `high_water` is a rollback. The anchor never
  moves backwards.
- With NTP consensus, that time is authoritative and the anchor moves forward
  to it.
- Offline, forward movement from the wall clock is capped at 2 days per cycle, so
  one bad read cannot push the anchor far ahead.
- The first boot records the wall clock.
- A tampered anchor is never reset automatically. It degrades to `clock_tampered`
  until an administrator removes it.

Time consensus comes from SNTP to three public servers. Two or more answers must
agree within 10 s, and the median is used. Each reply must echo a random 64-bit
nonce, which defeats replays, and kiss-o'-death replies are refused.

## Hardware fingerprint

SHA-256 over `aetheros-hwid-v1`, `product_uuid`, the MAC of the first physical
NIC, and the serial of the first physical disk. Raw identifiers are never sent
anywhere; only the digest is compared with `hardware_hash`.

Path safety for `/sys` and `/dev` lookups:

- Each path is resolved with `canonicalize`. A real location outside the sysfs
  or dev root is refused, even through a symlink.
- Virtual NICs (no `device/` link) and loopback are skipped. All-zero MACs are
  not used.
- Disk candidates are real `/dev` nodes, never symlinks. Loop, ram, and dm
  devices are skipped.
- Attribute files are read with a 256-byte cap and validated by character set.

## D-Bus and CLI

`org.aetheros.License1` on the system bus, object `/org/aetheros/License1`.
One method: `GetStatus() -> a{ss}`. It is read-only, takes no arguments, and the
bus policy allows only that call for ordinary users.

```bash
aether-lic status            # asks the daemon; falls back to a local read
aether-lic status --json     # machine-readable
aether-lic status --local    # read-only evaluation, no daemon
aether-lic verify FILE       # check a token against the embedded root
aether-lic install FILE      # root only: verify, then install to /etc/aetheros/license.lic
```

Exit codes: `0` success (including `unlicensed`, which never blocks use), `1`
runtime error, `2` usage error or refused licence.

## Build and test

```bash
make test-licensed           # unit and integration tests (88 across 8 files)
make lint-licensed           # rustfmt --check and clippy -D warnings
make build-licensed-dev      # .deb with the committed development root key
make verify-licensed-deb     # layout, permissions and key-hygiene checks
make build-licensed LICENSE_ROOT_PUB=/path/vendor-root.pub   # release
```

`build.rs` refuses a release build (`AETHER_RELEASE_BUILD=1`) that uses the
development key. The development key's private half is kept outside the
repository and must never sign production licences.

## Administrator runbook

- Install a licence: `sudo aether-lic install /path/licence.lic`. The daemon applies it on its next hourly cycle, or after `systemctl restart aether-licensed`.
- A `clock_tampered` state means the anchor failed its checksum. Confirm the
  device clock is correct, then remove `/var/lib/aetheros/.clock_anchor` as root
  and restart the service. Features return on the next cycle. This is deliberate:
  an automatic reset would let an attacker clear the guard.
- A `hardware_mismatch` state means the licence is bound to other hardware.
  Issue a new licence for this machine.

## Known gaps (not in this phase)

- **Time:** plain NTP cross-check, not NTS. NTS authentication is a later step.
- **Seats:** `max_seats` is reported but not enforced. Seat registration needs the
  fleet control plane (Phase 5).
- **Anchor integrity:** a checksum, not a keyed MAC. Root compromise defeats it.
- **Non-root status:** `aether-lic status --local` run without root cannot read
  the root-only fingerprint or anchor. It reports `fingerprint_unavailable` or an
  I/O error. The daemon's answer is authoritative.
- **Live verification:** the daemon and D-Bus were exercised on a private session
  bus and by one-shot runs. Boot under systemd PID 1 and the real system bus policy
  have not been run in this environment.
