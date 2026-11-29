# aether-ai-assistant

`ask-os` is a local, loopback-only system assistant for Project AetherOS. It answers questions about this machine using a language model that runs on this machine. It can read journal logs, network and disk state, and allowlisted local documents, and it can apply a short list of system settings after explicit approval.

Licensed Apache-2.0.

## Components

| Binary | Runs as | Purpose |
|--------|---------|---------|
| `aether-assistd` | the logged-in user (systemd user unit) | Loopback API on `127.0.0.1:8765`. Starts `llama-server` on demand and unloads it after 5 idle minutes. |
| `ask-os` | the user | CLI. Accepts a question and optional piped logs. Prompts for approval of privileged changes in a terminal. |
| `aether-overlay` | the user | Desktop dialog (zenity) bound to `Super+Space` by a packaged dconf default. |
| `aether-ai-helper` | root, via polkit `pkexec` only | Applies one allowlisted setting. Re-validates every argument. |

## Hardware and model selection

- Reads `/proc/cpuinfo`, `/proc/meminfo`, and DRM sysfs.
- Threads: all but one CPU core, capped at 16.
- SIMD: AVX2, AVX-512F, FMA (x86) or NEON (arm).
- GPU: CUDA when an NVIDIA card and `/dev/nvidiactl` are present, Vulkan when a GPU and a Vulkan ICD are present, otherwise CPU.
- Model: `Qwen3-4B-Instruct-Q4_K_M.gguf` by default. `Qwen3-8B-Instruct-Q4_K_M.gguf` at or above 23 GiB of RAM (the threshold is below 24 GiB because the kernel reserves some memory).
- The model file is not in the package. It lives under `/var/lib/aetheros/models` and ships separately. A missing model is reported as `model_unavailable`. It is never a crash.

## Security model

### Loopback only
- The daemon refuses any listen address that is not `127.0.0.1` or `::1`.
- `llama-server` is always started with `--host 127.0.0.1`.
- Every client in this crate refuses non-loopback addresses before it opens a socket. Hostnames are refused, so DNS cannot redirect traffic. Userinfo tricks (`user@host`) are refused.
- The systemd unit sets `IPAddressDeny=any` and `IPAddressAllow=localhost`, so the kernel also blocks other addresses for the daemon and its children.

### Session token
- Every action endpoint (`/v1/status`, `/v1/ask`, `/v1/confirm`) requires `Authorization: Bearer <token>`.
- The daemon writes a fresh 256-bit token at startup to `$XDG_RUNTIME_DIR/aether-assistd.token` (mode 0600, in the user's private runtime directory). Without `XDG_RUNTIME_DIR` it falls back to `~/.cache/aether-assistd.token`.
- Without this, any local account could reach the shared loopback port and read this user's documents through the assistant. This was a finding in the review, and it is tested and checked live.
- `/v1/health` stays open. It reveals only the service name.

### Tool calls are an allowlist
- The model can request exactly five tools. Unknown tools and unknown argument fields are rejected.
- Units are checked against `[A-Za-z0-9@._-]`. Priorities are an enum. Numbers have bounds. Search queries are printable and at most 128 bytes.
- Every subprocess is spawned with an absolute program path, an argv array, a cleared environment, and no stdin. No shell is ever used. Output is capped at 8 KiB.

| Tool | Command |
|------|---------|
| `inspect_journal_logs` | `/usr/bin/journalctl --no-pager --output=short-iso -n N [-p P] [-u UNIT] [--since -Nmin]` |
| `check_network_diagnostics` | `/usr/sbin/ip -brief address` |
| `check_disk_and_memory` | `/usr/bin/df -P -x tmpfs`, plus `/proc/meminfo` read directly |
| `search_local_documents` | No process. Reads allowlisted text files under `~/Documents`. |
| `apply_system_setting` | No process. Returns a confirmation request only. |

### Documents
- Only the configured docs root is searched. Symlinks are never followed. Only `txt`, `md`, `log`, `conf`, `csv`, and `rst` are read, at most 1 MiB each, with a depth limit of 4 and a cap of 5000 entries.
- The review ran a mutation check. Making the walker follow symlinks caused a test to fail with `hunter2` shown leaking through a link. The guard is confirmed to bite.

### Privileged changes
- The model can only propose. `apply_system_setting` returns a confirmation id and a human-readable description. Nothing runs yet.
- Approval happens in an interactive terminal only (`ask-os` checks for a TTY). Piped input can never approve, and in a non-interactive run the CLI exits with code 3.
- Each confirmation id is 128 random bits, single-use, and expires after 120 seconds.
- The approved action runs `pkexec /usr/libexec/aetheros/aether-ai-helper apply <setting> <value>`. The polkit action `org.aetheros.ai.apply-setting` has `allow_any=no`, `allow_inactive=no`, and `allow_active=auth_admin`, so each change needs a fresh administrator password. `exec.path` and `exec.argv1` are pinned.
- Settings form a closed list: `vm.swappiness` (0 to 100) and `journal.retention_days` (1 to 365).
- The helper requires euid 0, re-validates its arguments, refuses symlinked drop-ins, writes atomically with mode 0644, and runs only fixed programs.

### Prompt injection
- Logs and tool results are fenced as untrusted data. The system prompt says so.
- A log line that tries to close the fence is neutralised before the model sees it. This is tested.
- Model reasoning blocks (`<think>`) are stripped before any tool call is parsed.
- The tool loop is limited to three steps.
- Logs are capped at 32 KiB, and stdin at 64 KiB.

### Data privacy
- Outbound network: none. The only connection the code makes is to the loopback model server.
- Prompts, logs, and answers are not written to the journal or to disk. The daemon logs status codes only, and this is checked live.
- Model output is not sent anywhere. There is no telemetry path.
- Model weights are never bundled, so the package cannot carry a licence-restricted file.

### Resource lifecycle
- The model loads on first use. After 5 minutes idle, the `llama-server` process is killed, which releases its memory. Tested with a fake runner and an injected clock. Not measured against real RAM.

### Process and input hardening
- HTTP reads are bounded: 8 KiB of headers, 64 KiB of body, 5-second client timeouts, and no chunked request bodies.
- Only `GET`/`POST` routes exist. Wrong methods get 405, unknown routes get 404.

## Verification

- `make test-ai`: 103 tests across 9 test files. The tests for the core assistant were written before implementation. `tests/backend_client.rs` was written after the implementation, to cover the model-client parsing and error paths. The `ask-os --` fix was test-first: its test failed before the change.
- `make lint-ai`: rustfmt and clippy with warnings denied, all targets.
- `make build-ai-dev` and `make verify-ai-deb`: 21 package checks, including helper mode and owner, no setuid, no bundled `.gguf`, no key material, and no maintainer scripts.
- `cargo audit --deny warnings`: 27 dependencies, no advisories.
- Mutation checks: an off-by-one in the idle unload, removing the loopback bind check, and following symlinks each made a test fail.
- Live checks on the real binaries, against loopback: non-loopback listen refused (exit 2); health 200; no-token request 401; wrong token 401; `ask-os` reads the token file and reaches the model path (exit 4 when no model); piped logs reach the daemon; client refuses a non-loopback `--daemon`; unknown route 404; wrong method 405; daemon log contains status codes only.
- `systemd-analyze verify` on the unit with the binary path substituted: passes.
- `xmllint --noout` on the polkit policy: passes, and is also a test.

## Not verified here, and why

- **Real inference.** No GGUF model could be downloaded (Hugging Face is unreachable from the build container), and `llama-server` is not installed. The protocol was tested against a mock OpenAI-compatible server. The `llama-server` flags are unchecked against a real binary.
- **GPU offload.** `-ngl 99` when a GPU is present, with no VRAM check. A small card may fail to load the model. `MemoryDenyWriteExecute=yes` may break driver JIT on CUDA or Vulkan. Both need testing on real hardware.
- **Live polkit.** `pkexec` is not installed here. The policy is XML-validated and its annotations are asserted by tests. Live authentication is not run.
- **systemd enforcement.** The unit is validated, not run. `IPAddressDeny` is not exercised at runtime.
- **Overlay.** `zenity` is not installed. `desktop-file-validate` is not installed. The dialog path is tested with stubs, not a real display.
- **Journal access.** `journalctl` only shows what the user is allowed to read. The tool reports that case. It does not elevate.

## Known limitations

- `Super+Space` is also GNOME's default input-source switch. Users who rely on it must change one binding.
- The daemon is single-threaded. A long generation delays other requests, and a silent client can hold the loop for up to 5 seconds.
- `ask-os` and the overlay read the token file from the caller's runtime directory. A process running as the same user can read it. That is inside the same trust boundary as the files it could already read.
- Confirmation needs a terminal, so the overlay can answer questions but cannot apply changes. This is deliberate.
- `journald` retention is written as a drop-in. Journald is not restarted, so the new value applies on its next start.

## Packaging

`packaging/build-deb.sh` builds `aether-ai-assistant_<version>_<arch>.deb`. It depends on `policykit-1`, `systemd`, `coreutils`, and `iproute2`. It recommends `zenity`, and suggests `llama-server`, which is not yet packaged for AetherOS. It ships no maintainer scripts.
