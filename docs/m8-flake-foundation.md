# M8 — Flake Foundation: implementation and verification

Status: **L2 READ-ONLY VERIFIED 2026-11-17** (fixture HOME and static parsing);
real-machine flake corpus, desktop acceptance, evaluation, network, store and
write path **L3 NOT RUN**
Design: `docs/m8-flake-foundation-design.md` (approved 2026-11-17)
Scope: read-only flake discovery, static `flake.nix`/`flake.lock` facts, and a
separate Flake screen. No evaluation, network, store access, new process, or
user-file write. No flake editor, input update, or migration.

## 1. What was delivered

| Area | Implementation |
| --- | --- |
| Core model | `crates/nhs-core/src/flake.rs`: `FlakeSnapshot`, file/lock/input/output/HM/NixOS/compatibility facts, `source: static\|host` + `evaluated: false`, explicit `Found/Partial/Unknown/MissingLock/Unsupported/TooLarge`, stable `UnknownCode`s |
| `flake.nix` parse | `rnix` AST traversal for `inputs.*.url`/`.follows`, `outputs` literal names, `homeConfigurations.<user>` (quoted keys), `nixosConfigurations.<host>`, literal `imports`/`modules`, `legacyPackages.<system>` and literal system lists |
| `flake.lock` parse | v7 only; root/node order; `original`/`locked`/`inputs`/`follows` edges; missing edge targets, malformed edges, unreachable nodes and cycles become explicit unknown facts; unsupported versions are `Unsupported`, never guessed |
| Adapter | `Session::flake` reads only `<root>/flake.nix` and `<root>/flake.lock`, checks symlink containment, rejects >2 MiB before and after reading, returns no body for non-`Found` states; no process |
| App | `Step::Flake`, `Intent::LoadFlake`, stale-result protection, `flake_available()` from the detected layout |
| GUI | `STATE_VERSION = 6`, `UiState.flake`, `capabilities.flake`, Flake nav step, six read-only sections, static badge, lock order, aggregated per-fact unknowns, no edit/update/switch control |
| Bridge | `{"kind":"flake"}` and `{"kind":"step","step":"flake"}` both accepted |

The six GUI sections are Overview, Inputs, Outputs, Home Manager, NixOS and
Compatibility. Facts the parser cannot establish statically stay
`Partial`/`Unknown` with a reason; they are never rendered as negative facts.

## 2. Tests run

All with the existing target directories (`/var/tmp/nhs-target`,
`/var/tmp/nhs-gui-target`); no new target directory and no cache deletion.

| Command | Result |
| --- | --- |
| `cargo test -p nhs-core --test flake` | 20 passed |
| `cargo test -p nhs-adapter --test session` | 18 passed |
| `cargo test -p nhs-adapter --lib` | 1 passed |
| `cargo test -p nhs-app --tests` | 70 passed |
| GUI contract tests | 15 passed |
| `node check-flake.js`, `check-i18n.js`, other front-end checks | pass |
| `sh crates/nhs-gui/scripts/check-all.sh` | exit 0: fmt, clippy, workspace/GUI tests, headless flows, source scan |

The source scan reports that the new path spawns no process and confines writes
to the flow-check scratch tree.

## 3. Real desktop check (2026-11-17)

Environment: CachyOS, niri/Wayland, real Tauri 2 + WebKitGTK window built at
`crates/nhs-gui`; interaction through AT-SPI, text read from the real rendered
accessibility tree.

### 3.1 Fixture HOME (not a real user flake)

`HOME=/tmp/nhs-m8-home`, with a standard `homeConfigurations."tester"` flake
using `home-manager.lib.homeManagerConfiguration`, `modules = [ ./home.nix ]`,
`nixpkgs.legacyPackages.x86_64-linux`, and a v7 lock containing nixpkgs and
home-manager.

Observed on the real Flake page:

- `Static, not evaluated`; root and `flake.nix`/`flake.lock` states shown.
- Inputs: original refs, `kind: git`, locked revisions, follows edge.
- Outputs: `homeConfigurations · state: partial` (the `homeManagerConfiguration`
  call is dynamic, so the page does not claim evaluated outputs).
- Home Manager: `homeConfigurations.tester`, main file, `home.nix: yes`,
  literal modules.
- NixOS: `none` (the fixture defines no NixOS configuration).
- Compatibility: `host: x86_64/linux · systems: x86_64-linux`, nixpkgs and
  Home Manager revisions.
- Lock nodes in file order.
- Unknowns: only the two `dynamic_expression` reasons; no fabricated facts.

This is a fixture-HOME desktop run, **not** acceptance on a real user flake.

### 3.2 Real host

The host has no editable Home Manager configuration (see
`docs/m7-real-host-closeout.md`). On the real host the Flake nav entry is
disabled and its tooltip says `No flake root was found for this layout.` — not
"backend unimplemented". No Flake page is reachable, which is the designed
unavailable state.

The session was locked during the check, so no screenshot was taken; the
evidence is the real WebKitGTK accessibility tree, not a DOM fixture or Xvfb.
`crates/nhs-gui/scripts/check-flake.js` separately covers the same states at the
DOM level.

## 4. Static-only boundaries (verified by code and source scan)

- Reads only the two root files; no import is followed and no other file is used
  for facts.
- No `nix`/`home-manager` invocation, no evaluation, no network, no store write,
  no lock update, no new process.
- No write path to `flake.nix`, `flake.lock`, `home.nix`, or any user file.
- No new dependency: `rnix` and `serde_json` were already used.

## 5. Known limitations

- The host has no real user flake tree; a real-world flake with remote inputs
  was not read. Static parsing was exercised with fixtures and the fixture HOME.
- Facts reachable only through unsupported dynamic wrappers remain `Partial` or
  `Unknown`; this is deliberate, not a failure to parse.
- `flake.lock` support is v7 only. Older or newer versions are `Unsupported`.
- `ordered_node_ids` reads the lock JSON text for key order only; it never
  decides flake facts.
- The unavailable GUI state is represented by a disabled nav entry on the real
  host; the in-page unavailable panel is covered by the DOM check, not by a
  real-host click (the entry cannot be entered by design).
- AT-SPI exposes the page as real controls but the locked session prevented a
  screenshot; no claim of pixel-level visual acceptance is made.
