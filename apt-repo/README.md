# AetherOS APT repository

Signed multi-channel repository built with reprepro. Packages move one way through three suites: `canary`, then `stable`, then `oem-<slug>`.

Licensed Apache-2.0.

## Files

| Path | Purpose |
|------|---------|
| `channels.yaml` | the channel model and OEM list. It holds no key IDs. |
| `tools/repo.py` | validates the channel file; generates the reprepro configuration and the pin file; checks promotions |
| `setup-repo.sh` | creates or refreshes the repository and exports the public keyring |
| `publish.sh` | uploads a package. Only `canary` accepts uploads. |
| `promote.sh` | moves one exact version one step forward; logs the move |
| `client/aetheros.pref` | APT pins: canary 100 (never automatic), stable 500 |
| `client/50unattended-upgrades-aetheros` | automatic security upgrades from `stable` only; no automatic reboot |
| `client/aetheros.sources` | template for reference; the device agent writes the live file |

## Keys

- The signing key is created and kept outside the repository, in a GnuPG home that only the release operator can read. Its ID comes from `AETHER_REPO_SIGNING_KEY` and its keyring from `GNUPGHOME`. Neither is stored in any file here.
- The public keyring is exported to `public/aetheros-archive-keyring.gpg`. Devices install it at `/usr/share/keyrings/aetheros-archive-keyring.gpg` (or `/etc/apt/keyrings/`) and use it with `Signed-By:`. A repository signed by any other key is refused. Tests verify this.
- A test asserts that no private key or key fingerprint is committed.

## Operating

```bash
export GNUPGHOME=/secure/aetheros-release AETHER_REPO_SIGNING_KEY=<key id>
bash apt-repo/setup-repo.sh /srv/apt/aetheros
bash apt-repo/publish.sh /srv/apt/aetheros canary ./aetheros-foo_1.2_amd64.deb
bash apt-repo/promote.sh /srv/apt/aetheros aetheros-foo 1.2 canary stable
bash apt-repo/promote.sh /srv/apt/aetheros aetheros-foo 1.2 stable oem-acme
```

Promotion refuses a version that is not the source's current version, and refuses any step other than the next one (`canary` to `oem-acme` is refused). Each promotion is appended to `promotions.log` with the time, package, version and step.

## Tests

`make test-apt-repo` runs 31 tests:

- channel model: unsafe slugs, unknown keys, key IDs in the file, cycles, duplicates, allowed and refused promotions
- generated configuration and pins
- an end-to-end run with a throwaway Ed25519 key: build a package, publish, promote, verify the `Release` signature with GPG, run a real `apt-get update` that accepts the signed repository, and check that a second key is rejected with `NO_PUBKEY`. No package index is stored for the untrusted source.
- promotion refused for a version the source does not have; upload refused for `stable`

Mutations: removing the promotion-order check and removing the version check each made a test fail.

## Requirements

`gnupg`, `reprepro`, `dpkg-dev` and `apt`, plus Python 3 with `pytest` and `pyyaml`.
