# M10/M12 — L3 read-only real-machine record

Status: **L3 PARTIAL (read-only subset); M11 L3 NOT RUN**
Date: 2026-12-05
Base: M10–M12 L2 batch `8490234` on `m10-m12-l2-batch`, later merged to `master` as `8cd712a`; the L3 run predates the merge.
Boundary: read-only. No switch, rollback, GC, apply, or user-config write.

This record follows `docs/gate-levels.md` §2. It covers only the real-machine,
read-only facts that can be collected on the development host. It is not a
full L3 acceptance: M11 still needs a real second machine, and the GUI/desktop
path was not launched.

## Environment

- Distribution: CachyOS (`ID=cachyos` from `/etc/os-release`).
- Nix: 2.35.4 on `PATH` (`/usr/bin/nix`).
- Home Manager: present via `nix run` from a profile generation; no
  `home-manager` binary on `PATH`, so its version is not probed.
- Layout: profile-only; no editable Home Manager configuration and no flake
  root on this host.
- Snapshot history: none.

## Commands

| # | Command | Exit | Result | Output |
| --- | --- | --- | --- | --- |
| 1 | `CARGO_TARGET_DIR=/var/tmp/nhs-target cargo build -p nhs-cli` | 0 | binary built | `/var/tmp/nhs-target/debug/nhs` |
| 2 | `nhs profile --json` | 0 | 1638-byte profile | `/var/tmp/nhs-l3-profile-20261205.json` |
| 3 | `nhs export --json` | 0 | 2425-byte export; internal `ExportV1::decode` + `verify_digest` passed | `/var/tmp/nhs-l3-export-20261205.json` |

Command 3 is the stronger decode evidence: `nhs export` decodes the embedded
real `MachineProfileV1` through the strict wire and verifies the export digest
before printing. A successful exit proves the real profile and export both
passed those gates.

## Facts observed

| Fact | State | Note |
| --- | --- | --- |
| `base.host.os` / `arch` | known | real host values; not repeated here |
| `base.config.layout` | `profile_only` | no editable config / flake root |
| `base.toolchain.nix.presence` | `present` | `/usr/bin/nix` |
| `base.toolchain.nix.version` | `known` | `2.35.4` |
| `base.toolchain.nix.invocation` | `on_path` | — |
| `base.toolchain.home_manager.presence` | `present` | via `nix run` |
| `base.toolchain.home_manager.version` | `unknown` | `not_probed` |
| `base.toolchain.home_manager.invocation` | `via_nix_run` | — |
| `base.flake` | `absent` | no real flake root |
| `base.packages` | `not_applicable` | profile-only layout has no declarative list |
| `nix_profile` | `known` | 8 package names collected from `nix profile list --json` |
| `host_extras.distribution` | `known` | `ID=cachyos` |
| `host_extras.kernel` | `known` | real kernel release; not repeated here |
| profile unknowns | 0 | — |
| export snapshots | `no_snapshots` | 0 records; no snapshot history exists |
| export redaction | 7 included / 2 excluded / 1 cleared | cleared field: `host.user` |
| export digest | computed | `digest_version=1`; prefix `3dae0f5e3d1d` |

## What this proves

- Real-host read-only collection works end to end: `nhs profile --json` exits 0
  with real CachyOS/Nix facts and bounded probes.
- The real profile survives strict decode and digest verification through
  `nhs export`'s internal self-check.
- Export redaction removes the real username (`host.user`) and keeps a
  reproducible included/excluded/cleared report.
- `M10 L3` is partially satisfied for host/Nix/profile facts.

## What remains unverified

- Real Home Manager binary version (only `nix run` invocation detected).
- Real flake/lock corpus; flake dimension is `absent` on this host.
- Real snapshot history; export ran with `no_snapshots`.
- Real desktop GUI (Tauri window) for profile/migration/export views.
- M11 L3: requires a real second machine; still **NOT RUN**.
- M12 L3: import/restore and real snapshot export remain blocked by design or
  missing corpus; no GUI/import is implemented.

## Sanitization

Raw JSON is kept only under `/var/tmp/`; this record does not paste the
username, absolute home paths, package names, or the full digest. The export
itself clears `host.user` before serialization.
