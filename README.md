# Nix Home Studio

[![CI](https://github.com/Vegetalian67/nix-home-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/Vegetalian67/nix-home-studio/actions/workflows/ci.yml)

**A desktop app that makes Nix usable for people who are not NixOS users.**

Use Nix's package library from any Linux distribution, build a Home Manager
configuration you can read, review the exact diff, and keep a record of what was
applied — without memorising the Nix command line first.

Status: **0.1.0 technical preview**, Linux only (`x86_64-linux` is the only
built platform). It writes configuration but does **not** activate it yet;
activation is the next milestone. macOS is planned, not supported in 0.1.0.

## Why this exists

A typical Ubuntu or Fedora desktop has a small repository and a cluttered home
directory. Nix solves both — reproducible environments, 100,000+ packages, no
dependency conflicts — but its interface is a language, a CLI and a set of
conventions. Nix Home Studio is the missing front end for the common case:

- find a package without learning `nix search`;
- add it to a Home Manager module without hand-editing Nix;
- see the diff and validate the result in a scratch copy before anything is
  written;
- keep a read-only history of generations and snapshots;
- export a machine profile for comparison and migration planning (rebuilding a
  machine from it is M18, not in 0.1.0).

The product targets **any Linux distribution**, not only NixOS. NixOS system
configuration is out of scope by design.

## What works today

| Capability | Where | Status |
| --- | --- | --- |
| Environment discovery (`nix`, Home Manager, profile, layouts) | GUI + `nhs discover` | Working |
| Curated package catalogue (129 packages, 12 categories) | GUI + `nhs search` | Working |
| Full nixpkgs search snapshot (opt-in, large) | `nhs search --full` | Working, CLI only |
| Module generation, per-file diff, review gate | GUI + CLI | Working |
| Scratch-copy validation | GUI + CLI | Working |
| Guarded file writes with snapshots (never activates) | GUI + `nhs apply` | Working; real editable Home Manager config not exercised on this host |
| Generation and snapshot history | GUI | Read-only |
| Flake view (`flake.nix` / `flake.lock`, static parse) | GUI | L2 verified; no evaluation |
| Nix Doctor (`nixfmt`, `statix`, `deadnix`; `nixd`/`nil` presence) | GUI | L2 verified; needs a Home Manager config root |
| Machine profile JSON | `nhs profile --json` | L2 verified, partial L3 |
| Cross-machine migration comparison and plan | GUI | Read-only; L3 deferred |
| Lock / export | `nhs export --json` | stdout only; restore refused |

“L2” means fixture and read-only verification. It is not real-machine
acceptance; the exact gaps are listed in [Verification](#verification).

## What it deliberately does not do (0.1.0)

- **It never runs `home-manager switch`.** The confirmation token exists in the
  core but is never granted; `nhs apply --switch` is refused with exit code 3.
  Activation is designed as an explicit, reviewed step in M13.
- **It does not roll back.** History is read-only; the one-step Home Manager
  rollback is described in a data structure but no control executes it.
- **It does not touch NixOS system configuration.** Detection only; no `sudo`,
  no `nixos-rebuild`.
- **It does not promote a profile install into a declarative one yet.** Today
  the two modes are separate; the guided transaction that writes
  `home.packages`, validates it, activates it and removes the profile copy is
  designed for M13.
- **No macOS build.** The architecture keeps platform-specific code behind an
  adapter, but only Linux is built and tested.
- **No `.deb`, AppImage or Flatpak.** Nix is the delivery mechanism.

## Try it

Requirements: a working Nix installation with flakes enabled, Linux
`x86_64-linux`, and a desktop session.

```sh
git clone https://github.com/Vegetalian67/nix-home-studio
cd nix-home-studio
nix run .#nhs-gui          # desktop app
nix run .#nhs-cli -- discover --json
```

The GUI is a wrapped Nix package: GTK and WebKitGTK come from the Nix store, so
the host distribution does not need to provide them.

## Install

0.1.0 installs into a Nix profile. From a checkout:

```sh
nix profile add .#nhs-gui        # app, desktop entry and icon
nix profile add .#nhs-cli        # `nhs` command
# Older Nix: `nix profile install` instead of `nix profile add`.
```

A declarative install works today if you add the flake as an input yourself:

```nix
{
  inputs.nix-home-studio.url = "github:Vegetalian67/nix-home-studio";
  # ...
  home.packages = [ inputs.nix-home-studio.packages.${pkgs.system}.nhs-gui ];
}
```

The guided version of this — profile → declarative promotion — is **not in
0.1.0**. When it lands, it will write the package into the managed
`home.packages` block, validate and activate it, and only then remove the
profile copy; a failure keeps the profile install intact.

## Safety model

- One write path: GUI → app → core → adapter. The GUI source is scanned by tests
  to prove it never touches files or starts processes.
- Apply requires a built plan, a successful validation of that exact revision
  and an acknowledged diff; the gate is re-checked on confirmation, and the same
  revision cannot be written twice.
- Validation runs in a scratch copy; a failed run keeps the copy and records the
  attempt.
- External processes come from a closed allowlist: `nix`, `home-manager`,
  `nixfmt`, `statix`, `deadnix`. No shell, no `nix-env`.
- The Nix Doctor format fix re-reads and hash-checks the file, re-runs `nixfmt`
  on those exact bytes, validates, and writes through the same edit engine.
- Export writes nothing: output is stdout only, and `--restore` is refused.

## Verification

This is a technical preview with honest gaps. Fixture, container and Xvfb
results are not presented as real-machine acceptance.

| Area | Status |
| --- | --- |
| Rust test suite | 708 tests (663 workspace + 45 GUI), 2026-12-05 |
| CI | run `47541852318`: `gates` and `nix flake` pass |
| Nix build, CLI + GUI | `x86_64-linux`, CachyOS host and Ubuntu 24.04 container |
| Native desktop session | CachyOS verified; **Ubuntu desktop not verified** |
| Real Home Manager write path | Not verified on this host (no editable Home Manager configuration); scratch-copy and fixture runs only |
| Nix Doctor | L2 (fixtures); real tools and real-config desktop L3 not run |
| Flake view | L2; no real flake corpus on the development host |
| Machine profile | Partial L3: real host/Nix facts; HM version and desktop not verified |
| Migration | L3 deferred (needs a second machine); no execution path |
| Export | Partial L3: real export with `no_snapshots`; import/restore not implemented |
| `aarch64-linux` | Flake evaluation only; not built or tested |
| Accessible scaling / screen reader | Not fully verified; see `docs/m66-accessibility-report.md` |

## Architecture

| Path | Responsibility |
| --- | --- |
| `crates/nhs-core` | Discovery, catalogue, module generation, edit engine, validation, doctor, profile, migration, export |
| `crates/nhs-app` | Flow and safety gate; no filesystem, process or toolkit access |
| `crates/nhs-adapter` | The only place a front end touches the world |
| `crates/nhs-cli` | Headless front end (`nhs`) |
| `crates/nhs-gui` | Tauri 2 + WebKitGTK desktop application |
| `crates/nhs-gui-spike-*` | Historical toolkit prototypes, not the product path |
| `docs/` | Roadmap, strategy, ADRs, gate levels and per-milestone acceptance records |

## Build and test

```sh
CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test --workspace
CARGO_TARGET_DIR=/var/tmp/nhs-gui-target cargo test --manifest-path crates/nhs-gui/Cargo.toml
sh crates/nhs-gui/scripts/check-all.sh
```

Headless GUI checks:

```sh
nhs-gui --check        # discovery state as JSON
nhs-gui --flow-check   # whole flow against a throw-away HOME and fake toolchain
```

## Roadmap

The authoritative route is [`docs/product-roadmap.md`](docs/product-roadmap.md).
The next milestones are activation and profile → declarative promotion (M13),
first-run onboarding (M14), dotfiles/XDG management (M15) and Ubuntu-native
acceptance (M16). macOS is deferred until the Linux experience is solid.

## Licence

Apache-2.0 (`LICENSE`). `NOTICE` records the NixBox-derived code and the rule
that `nix-home-manager-gui` is a design reference only; no code from it is
included. The icon uses Larry Ewing's Tux; attribution is in
`crates/nhs-gui/icons/README.md`.
