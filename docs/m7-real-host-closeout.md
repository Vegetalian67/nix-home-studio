# M7 (hm) — real-host closeout

Date: 2026-11-16
Host: CachyOS / niri 26.04, Wayland, 1440×900
Repository baseline: `a045d56` (`feat(m7): complete Home Manager experience WP3-WP8`)
plus the closeout fixes described below.

This record separates three kinds of evidence:

1. automated tests that ran and passed;
2. real-host read-only checks that ran and passed;
3. items that could not be verified on this host.

It does not present fixture, DOM or Xvfb results as real-machine acceptance.

## 1. Host facts

- `home-manager` is **not on `PATH`**.
- Home Manager **is installed in the Nix store**:
  `/nix/store/86nwi02lp209rc0ibnisvs8qivv0h5cv-home-manager-0-unstable-2026-08-06/bin/home-manager`
  (version `26.11-pre`).
- Discovery resolves that store binary (`kind: from-store`), so the earlier
  summary "Home Manager is not installed" was wrong. What is missing is an
  editable configuration file, not the tool.
- The user profile has four generation links:
  `home-manager-1-link` … `home-manager-4-link` under
  `~/.local/state/nix/profiles`.
- Generation 4 is the current profile target, but its store path
  `/nix/store/dhjy8sgh5by7bbbhqw34gkvlxnj819qk-home-manager-generation` is
  **missing** (the link is dangling). The app reports the link and the current
  id exactly as the profile and the engine do; no rollback or repair was
  attempted.

Real engine output (read-only, no arguments beyond the subcommand):

```text
2026-11-10 00:14 : id 4 -> /nix/store/dhjy8sgh5by7bbbhqw34gkvlxnj819qk-home-manager-generation (current)
2026-10-24 23:44 : id 3 -> /nix/store/2ybaklxr64475fy55i457pxrxqg71sjy-home-manager-generation
2026-10-24 23:36 : id 2 -> /nix/store/xhg067a8pls6l91a73vsdwvgbaywbg73-home-manager-generation
2026-10-24 23:35 : id 1 -> /nix/store/wb824vflkdls06mh52za3md87zr1dmf9-home-manager-generation
```

Exit status `0`, empty stderr, both store candidates checked.

## 2. Defects found by the real-host check

The first real run did **not** show agreement. It exposed four defects that the
fixture tests had hidden:

1. **The process call omitted the subcommand.** The adapter ran
   `home-manager` with no arguments; the History screen therefore showed
   `home-manager generations failed`. Fixed by making the approved call exactly
   `.arg("generations")`; the fake runner now asserts that exact argument list.
2. **The parser took the date as a generation id.** The real output starts with
   `2026-11-10`; the old "first numeric token" rule produced ids such as
   `20261110` and made every cross-check disagree. Fixed to require an explicit
   `id <number>` token (with the older `* <number>` form as a fallback).
3. **History re-resolved `home-manager` through `PATH` only.** Discovery and
   validation used the store binary, but History did not, so a store-only host
   always showed `not found on PATH`. Fixed with a shared
   `Session::env_with_toolchain` used by both validation and history.
4. **The profile-only notice told an installed user to install Home Manager.**
   Replaced with a notice that says no editable `home.nix` / `flake.nix` was
   found, that installed generations remain visible in History, and that a
   configuration file is needed to edit packages.

Each fix has a regression test or a DOM assertion; see §4.

## 3. Real desktop check

The debug GUI was built into the existing `/var/tmp/nhs-gui-target` and launched
on the real niri session. The window was a real WebKitGTK window; screens were
reached through AT-SPI button actions, not by changing the app state.

| Screen | Result |
| --- | --- |
| Discover | Real window rendered; `Read-only layout` notice now says generations remain visible; layout `no Home Manager configuration`; `Editable: no (read-only)`; `Generations: 4`; resolved current generation `4`; generation link shown. |
| Packages | Opened; curated catalogue search is offline; package editing is correctly unavailable because the layout has no editable configuration file. |
| History | Opened; table lists generations 1–4 with links and targets; status line: `home-manager generations agrees: ids 1, 2, 3, 4; current 4.` |
| Plan & diff / Validate / Confirm | Not exercised: disabled or unavailable for a profile-only layout. |
| Build log | Not exercised: no build was started. |

No real `apply`, `switch`, `rollback`, GC, install or removal was run. The app
wrote no configuration files during this check.

The real desktop run also confirmed that the History screen shows the explicit
unavailable state when the engine call fails; after the fixes it shows agreement.

## 4. Automated evidence after the fixes

- `CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test -p nhs-adapter --test session`
  → 15 passed, including:
  - the exact `home-manager generations` argument list;
  - store-only toolchain resolution for History;
  - a real-shape line beginning with a date, asserting ids `[3]` and current
    `Some(3)`, not the date.
- `node crates/nhs-gui/scripts/check-discovery.js` → profile-only notice no
  longer says “Install Home Manager” and states that installed generations are
  visible.
- `node crates/nhs-gui/scripts/check-i18n.js` → 2 languages, 241 keys each.
- Full gate:
  `GUI_TARGET=/var/tmp/nhs-gui-target WS_TARGET=/var/tmp/nhs-target sh crates/nhs-gui/scripts/check-all.sh`
  → exit 0, all checks passed.

## 5. What remains unverified

- **Real write path**: this host has no editable Home Manager configuration, so
  a real plan, validation on the real config, diff review, apply, backup and
  conflict handling were not run. WP3.2, WP4, WP5 and WP6 remain
  fixture/E2E-tested only.
- **Real build failure diagnosis**: no real `home-manager build` failure was
  produced on this host.
- **Flake-home real screen**: this host has no `flake.nix` with
  `homeConfigurations.<user>`, so the WP8 assessment was verified by DOM
  fixtures, not on a real flake configuration.
- **Current generation 4 is dangling**: the engine and profile agree on id 4,
  but its store target is missing. The app does not repair or roll it back; a
  future rollback feature must treat this state explicitly.

## 6. Closeout judgement

- Read-only real-host closeout: **passes** for discovery, the profile-only
  notice, Packages availability and the WP7 History cross-check.
- M7 as a whole is **not fully real-machine accepted**: the write path and
  real build-failure path still need a host with an editable Home Manager
  configuration.
- Recommended status: keep M7 open until that host check, or close it explicitly
  as “implementation complete; read-only real-host verified; write path
  fixture-only”. Do not describe the E2E/fixture results as real-machine
  acceptance.
