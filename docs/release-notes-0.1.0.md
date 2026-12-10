# Nix Home Studio 0.1.0 — technical preview

Status: **technical preview; tagged `0.1.0` on 2026-12-10**. No binary assets
are attached; install from source or the flake. A GitHub Release page is not
created for this tag. Repository baseline before the release commit: `88b070d`
(2026-12-10).
The M10–M12 L2 batch `8490234` was merged to `master` and pushed as `8cd712a`
on 2026-12-05; later commits are CI, icon and documentation only. The CI Nix
evidence below was recorded at `d9cf9e4` (2026-12-06). The previous
`master`/M9 close-out was `01722d3`.

## Highlights

- Separate Nix packages for the `nhs` CLI and `nhs-gui` desktop application.
- Snowflake-and-penguin application icon: SVG source plus rendered PNGs from
  16×16 through 512×512, installed through the hicolor theme and declared in
  the Tauri metadata.
- CLI discovery, planning, validation, build-only apply, curated package
  search, `nhs profile --json`, and stdout-only `nhs export --json`.
- Tauri desktop workflow for package selection, module generation, per-file
  diff review, scratch-copy validation, guarded file writes, and read-only
  generation/snapshot history.
- Read-only Flake view (M8): static `flake.nix`/`flake.lock` parsing and six
  sections; no evaluation, network, store, or write path.
- Nix Doctor (M9): bounded read-only nixfmt/statix/deadnix diagnostics,
  PATH-only presence detection for `nixd`/`nil` (detected, never executed), and
  M9.5's reviewed nixfmt format apply (preview → diff → validation →
  confirmation → single write path). The page is available only when a Home
  Manager config root is discoverable (`ClassicHome`/`FlakeHome`); a
  profile-only layout shows a disabled entry with the reason.
- Machine Profile (M10): `ProfileV1`/`MachineProfileV1`, bounded read-only
  probes (2 s / 64 KiB / cancel), and `nhs profile --json`.
- Migration (M11): read-only nine-dimension comparison, digest-bound migration
  plan, step decline, and a GUI migration page; no Apply or execution.
- Lock & Export (M12): strict export decode/digest, snapshot projection and
  redaction, and stdout-only `nhs export`; restore is refused.
- `nhs` and `nhs-gui` expose `--help` and `--version`; the GUI handles them
  before GTK startup. Unknown GUI arguments are rejected with exit code 2.
- Package metadata declares only `x86_64-linux`; Cargo/Tauri/Nix version drift
  is checked during packaging validation.

## Install

Requires a working Nix installation on Linux. From a checkout of this source:

```sh
nix build .#nhs-cli
nix build .#nhs-gui
nix profile add .#nhs-cli        # Nix 2.35+
nix profile add .#nhs-gui
# Older Nix: use `nix profile install` instead.
```

The CLI and GUI are separate derivations. The GUI is a wrapped Nix package
whose GTK/WebKitGTK runtime is supplied through the Nix store; it is not a
standalone binary bundle.

## Safety boundaries

- The application does not run `home-manager switch` and does not activate a
  configuration.
- NixOS system configuration is detection-only; no `sudo` or
  `nixos-rebuild` path is provided.
- History is read-only. There is no rollback control or rollback execution
  path; `RollbackPlan` only describes the supported previous-generation
  command.
- Nix Doctor diagnostics are read-only. M9.5's nixfmt format apply is the only
  reviewed write and goes through preview → diff → validation → confirmation →
  single write path.
- Machine Profile collection is read-only; probes are bounded and cancellable.
- Migration comparison and planning are read-only; there is no Apply or
  execute control.
- Export is read-only and writes nothing: output is stdout only, redaction
  removes the user field, and `export --restore` is refused with exit code 3.
- `nix-env` is not in the process allowlist.
- Apply writes only through the guarded edit engine after validation and
  review; validation runs against a scratch copy.

## Support matrix

| Environment | 0.1.0 status | Evidence / limitation |
| --- | --- | --- |
| `x86_64-linux`, CLI | Supported for technical preview | Nix build, profile installation and discovery verified on the development host and in the M7.3 Ubuntu 24.04 container; version/help verified in the M7.4.2 temporary profile on CachyOS. Current M10 partial L3: `nhs profile --json` on CachyOS. |
| `x86_64-linux`, GUI | Supported for technical preview | Nix build and runtime dependencies verified; native desktop use verified on CachyOS. M7.4.2 also launched the installed GUI in the active Wayland session. |
| Ubuntu 24.04 native desktop session | Not yet verified | Container build, Xvfb window and headless checks are not equivalent to a native Ubuntu desktop session. |
| `aarch64-linux` | Not supported | Flake evaluation only; no build or runtime verification. Package metadata intentionally excludes it. |
| Other architectures / operating systems | Not supported | Not built or tested. |
| deb / AppImage / Flatpak | Not provided | Install through Nix profiles. |

## Known limitations

- There is no standalone `.deb`, AppImage or Flatpak package.
- Native Ubuntu desktop behaviour is unverified; the verified native desktop is
  CachyOS.
- Screen-reader speech and the full 125%/150%/200% scaling matrix have not been
  completely verified (see `docs/m66-accessibility-report.md`).
- M9's real nixfmt/statix/deadnix binaries and real desktop L3 were not run; acceptance is L2.
- M10 L3 is partial: real host/Nix/profile facts were collected, but the real
  Home Manager version, a real flake/lock corpus, and the desktop were not
  verified.
- M11 L3 is not run and is DEFERRED on a real second machine; M11 has no
  execution path by design.
- M12 L3 is partial: real export succeeded with `no_snapshots`; a real snapshot
  corpus, import/restore, and the GUI export path are unverified.
- The real Home Manager write path (plan/validate/apply/diff/backup) remains
  unverified because this host has no editable Home Manager configuration.
- The isolated M7 end-to-end activation run is test-only evidence, not a
  product capability. The harness deliberately disables user service
  activation and does not validate systemd/D-Bus service activation.

## Verification status for this candidate

- **2026-12-05 gate re-run** on branch `m10-m12-l2-batch`: 663 workspace tests
  and 45 GUI tests passed, 0 failed; isolated E2E 55 passed / 0 failed /
  1 skipped; workspace and GUI clippy green; fmt green; `check-all.sh`,
  migration DOM and i18n checks passed. Logs under
  `/var/tmp/nhs-review-20261205/`.
- **M8/M9**: `SCOPE_CLOSED_L2` 2026-11-17 (L2 accepted, scope delivered; **not**
  gate-levels L4 `CLOSED`); real-tool and real-config L3 not run. See
  `docs/m8-flake-foundation.md` and `docs/m9-nix-doctor.md`.
- **M10**: L2 accepted 2026-12-05 with 75 M10 tests; partial read-only L3 on
  the real host; see `docs/m10-machine-profile.md` and
  `docs/m10-m12-l3-read-only.md`.
- **M11**: L2 accepted 2026-11-22; L3 NOT RUN / DEFERRED; see
  `docs/m11-migration.md` and `docs/m11-l3-prerequisites.md`.
- **M12**: L2 accepted 2026-11-22; partial L3 real-host export with
  `no_snapshots`; see `docs/m12-lock-export.md` and
  `docs/m10-m12-l3-read-only.md`.
- Historical M7.4.1/M7.4.2 evidence remains in `docs/m7*`; the Nix builds are
  covered by the CI run below. A local `nix build .#nhs-gui` (exit 0) installed
  the icon at eight hicolor sizes.
- Remote CI run `47541852318` on `d9cf9e4`: `gates` passed in 2m25s and
  `nix flake` passed in 4m57s (`nix build .#nhs-cli .#nhs-gui`, then
  `nix flake check`). GitHub emits a Node.js 20 deprecation warning for
  `actions/checkout@v4`, `actions/cache@v4`, and `actions/setup-node@v4`; it
  is non-blocking and tracked as a P3 follow-up.

The existing non-blocking flake warnings (missing app `meta` and the deprecated
`nixfmt-rfc-style` alias) and the Actions Node.js 20 deprecation warning are
known P3 items, not claims of a failed build.
