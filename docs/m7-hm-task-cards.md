# M7 (hm) — Home Manager daily experience: task cards

Status: **WP1 and WP2 implemented 2026-11-09; WP3.0 design finalized 2026-11-13;
WP3.1 and WP3.2 implemented 2026-11-14; WP3.3 implemented 2026-11-15; WP3.4,
WP4, WP5 and WP6–WP8 implemented 2026-11-16. Read-only real-host closeout
passed 2026-11-16; the real write path (plan/validate/apply/diff/backup) is
still unverified because this host has no editable configuration. See
`docs/m7-real-host-closeout.md`.** Source of scope:
`docs/product-roadmap.md` §10. This file turns the eight scope items into work
packages with an observable acceptance test. It does **not** reopen `M7-gens`
(generations, packaging, isolation E2E) and does not add an activation path.

## Boundary (applies to every WP)

- No `home-manager switch`, no rollback execution, no `nixos-rebuild`, no `sudo`.
- No new process program; `proc.rs` keeps `Nix` + `HomeManager` and the existing
  `build` usage.
- Writes still go only through the existing EditEngine path (diff, backup,
  conflict guard, snapshot). A WP that only reads must not add a write path.
- Package ownership is read from a parsed NHS managed block. No name, path,
  binary or generation similarity may stand in for it.
- Every WP must name the daily step it improves. If it cannot, it is not done.
- GUI changes need a real-desktop check; fixture/DOM-only evidence is labelled
  as such.

## WP1 — Layout recognition and guidance

**Daily step:** after opening the app, the user knows which Home Manager layout
was found, what NHS may edit, and what to do when nothing usable was found.

**Current evidence:** `discovery.rs` classifies `classic-home`, `flake-home`,
`flake-nixos`, `profile-only` and `unknown`; `bridge.rs` exposes `kind`,
`editable`, `root`, `main_file`, `generations`. The GUI shows a generic
`notice_unknown`; the concrete `Unknown { reason }` and the candidate attempts
are not shown.

**Change:**
- expose the `Unknown` reason and the ambiguity candidates to the GUI (no new
  detection rule, no new file reads);
- one plain-language panel per layout: what it is, what is editable, what is
  read-only and why;
- `profile-only` keeps the existing creation hint and generation list;
- `unknown` shows the reason plus one next step, never a guess.

**Acceptance (done 2026-11-09):**
- `DiscoveryInfo.reason` carries the engine wording; `check-discovery.js`
  renders five kinds and asserts the unknown reason appears verbatim.
- Five explanations in both languages; `check-i18n.js` key parity passes.
- `check-a11y.js` still passes; full `check-all.sh` passes.
- Real desktop: the app started on a scratch HOME; an empty HOME shows the
  profile-only explanation and read-only notice. Fixture classic/flake runs are
  covered by the DOM test, not claimed as real-machine acceptance.

**Not in WP1:** creating `home.nix`, parsing flake inputs, editing `flake.nix`.

## WP2 — Configuration status

**Daily step:** the user can answer “what am I editing, where does it live, is it
editable, and which generation is current?” without reading Nix files.

**Current evidence:** the Discover screen shows kind, editable, root, main file
and a generation count. `generation_state()` already resolves the current
generation from the `home-manager` profile symlink, but `DiscoveryInfo` does not
carry it, and `Layout::generations()` is only populated for `profile-only`.

**Change:**
- add `current_generation` (id and link) from the adapter's read-only
  `generation_state()`, for every layout;
- add the read-only reason (layout kind plus engine wording) instead of a
  generic notice;
- show the exact file NHS would edit, or “none” with the reason.

**Acceptance (done 2026-11-09):**
- `Discovery` carries a read-only `GenerationState` for every layout; core test
  asserts `current == Some(3)` for the profile-only fixture.
- `DiscoveryInfo` exposes `current_generation` and `current_generation_link`;
  the generation count now comes from that snapshot rather than only
  `Layout::ProfileOnly`.
- 2026-11-09 验收时，`--check` 在真实主机上报告 `profile-only`、3 generations、
  current `3`、link `…/home-manager-3-link`，与当时的 `readlink` 一致；当前
  2026-11-10 基线见 `docs/product-roadmap.md` §3（4 generations / current 4）。
- `check-discovery.js` asserts the label and link; no process or write added.

**Not in WP2:** generation switching, rollback buttons, history changes.

## WP3 — Package flow

**Daily step:** search, add, and explicitly remove packages in the NHS-managed
Home Manager configuration, with duplicate/conflict notices, before a plan is
built.

**Current evidence:** curated catalogue, per-package checkbox, selected count,
plan builder. `App::selected` is the entire plan input: a plan rewrites the
sidecar block to exactly the checked rows, so unchecking is the only removal and
a managed row the user did not search for is deleted by omission. The sidecar is
read only inside `flow::prepare`, to be rewritten; its contents never reach the
app. The settings block is regenerated from `App::settings`, which the GUI never
populates. (Code-read 2026-11-11; the settings consequence re-checked 2026-11-13
by reading `module::rewrite` and `service.rs`. WP3.0 ran no build.)

### WP3.0 — Design decisions (finalized 2026-11-13)

**Invariants**

1. A package is NHS-managed only if it was parsed from a `Valid` sidecar managed
   block. Nothing else grants ownership.
2. A plan never removes content the session did not read back: the managed
   packages seed the desired set, and the settings block is preserved.
3. `Invalid` has no write path: no add, no remove, no plan.
4. Attributes compare by exact string. Names, paths, binaries and generations
   are never evidence of identity.
5. The `prepare` → stage → validate → review → apply gate and the single write
   path are unchanged. WP3 adds no activation, switch, rollback or GC.

**Ownership classes**

- `NhsManaged(attr)` — an attribute in a `Valid` sidecar managed block.
- `CatalogCandidate(attr)` — an entry in the compiled curated catalogue. It is a
  candidate, not installed and not managed.
- `Unknown` — everything else: entries in the user's `home.nix`, `nix profile`
  packages, distribution packages, other sidecars, and attributes NHS cannot
  attribute. Never removable, never claimed as detected.
- The axes are independent: a package can be managed, a candidate, both, or
  neither. Display order sorts by `attr` byte value, matching
  `module::normalize_packages`.

**Inventory states**

| State | Meaning | Add / Remove / Plan |
| --- | --- | --- |
| `Valid { packages }` | The default sidecar path exists, parses into the supported shape, and the main file confirms the import | allowed; `packages` is the managed set |
| `Absent` | The default sidecar path does not exist, on an editable layout | add allowed (creates the file); nothing to remove |
| `Invalid { detail }` | The file exists but is unreadable, non-UTF-8, unparsable, missing/repeated/misordered markers, not exactly one `home.packages` list of plain `pkgs.<attr>`, holds an interior comment, repeats an attribute, or the main file does not confirm the import | refused |
| `None` (view only) | The layout is not editable (`flake-nixos`, `profile-only`, `unknown`) | refused by the existing `LayoutNotEditable`; never rendered as `Absent` |

- `Absent` and `Invalid` are different states and different sentences. Only
  `Absent` may say “no NHS-managed packages yet”.
- `Valid` also requires the import rule: the main file names the sidecar as the
  plain relative path NHS writes. An existing but unimported sidecar is
  `Invalid`, not `Absent`: adding one package would activate the stale block,
  and removing would edit a file Home Manager never reads.
- Duplicates inside the block are `Invalid`, not silently deduplicated: the
  rewrite would collapse them, which is data loss.
- Reuse, not reimplementation: `module::locate_markers`, the managed-block shape
  guard and `import`'s element matcher are shared with the rewrite path.

**Desired set**

`managed` = inventory packages (`Valid`) or `[]` (`Absent`);
`ExplicitRemovals ⊆ managed`; `ExplicitAdditions ∩ managed = ∅`;
`DesiredPackages = (managed − ExplicitRemovals) ∪ ExplicitAdditions`, sorted by
attribute and de-duplicated.

- Both sets are keyed by exact attr. Add on a removed attr cancels the removal;
  Remove on an added attr removes the addition. The same attr is never in both
  sets.
- Add and Remove are different user operations. Remove means “remove from the
  NHS-managed Home Manager configuration”; it never uninstalls and never claims
  to.
- A search query, filter or page change never touches `managed`,
  `ExplicitAdditions` or `ExplicitRemovals`, and never invalidates a plan.
- A managed package outside the current catalogue is still managed: it is listed
  from the inventory by attribute, without catalogue metadata.
- Every `Add`/`Remove` event bumps the revision and clears the plan, validation,
  review and confirmation, exactly like a selection change today — including a
  no-op (Already managed, Already added), so there is one rule. The GUI does not
  dispatch those no-ops, because the control shows the state.
- `Add` is limited to curated candidates (exact attr). The full Nixpkgs tier
  stays CLI-only and is not a GUI package source.

**Data flow**

```
sidecar (read-only) ──► Inventory { Valid | Absent | Invalid }
                              │
       catalogue ──► ExplicitAdditions        (curated attr, exact string)
       inventory ──► ExplicitRemovals         (⊆ Valid managed set)
                              │
             DesiredPackages = (managed − removals) ∪ additions
                              │
       Selection { packages: DesiredPackages, settings: KeepExisting }
                              │
                 flow::prepare → stage → validate → review → apply
```

1. Discovery reads the layout; the app requests the inventory; the adapter
   resolves the default sidecar path, reads the sidecar and the main file's
   imports, and returns one state.
2. The GUI renders the managed list read-only (WP3.1), then a per-row Add or
   Remove (WP3.2). Add/Remove mutate only the two explicit sets.
3. At plan time the adapter re-reads the inventory **in the same operation** and
   builds the desired set from that fresh read, not from the GUI snapshot.
   `BuildPlan` carries the revision and the two explicit sets; it never carries a
   package list composed from a possibly stale snapshot. A removal that is no
   longer in the fresh managed set refuses the plan (`inventory_changed`): the
   file changed outside NHS, so the user re-checks. A fresh `Invalid` refuses it
   (`inventory_invalid`). An addition that became managed externally is harmless:
   the union holds one copy. Both failures carry the fresh inventory; the app
   replaces its snapshot, discards the plan/validation/review and bumps the
   revision before showing the refusal.
4. `flow::prepare` renders or rewrites exactly as today. For a package plan the
   settings block is **preserved verbatim** (`SettingsMode::KeepExisting`),
   because the GUI has no settings editor and regenerating it from an empty list
   would erase settings. The CLI keeps `Replace` for `--set`.
5. Validation, review and apply are unchanged. A successful apply re-reads the
   inventory, clears both explicit sets and bumps the revision. If that re-read
   yields nothing (the layout can no longer be resolved), the inventory becomes
   `Unknown` rather than keeping the pre-apply snapshot; the user re-checks. A
   failed apply changes neither the inventory nor the sets.

**Lifecycle**

| Trigger | Inventory | Explicit sets |
| --- | --- | --- |
| `Discovered`, layout identity changed | request a fresh read | cleared (they referred to another configuration) |
| Discovery failed | `Unknown` | kept; the plan/validation/review/confirmation are voided because the layout is unreadable |
| `Discovered`, same layout (Re-check / Refresh) | request a fresh read | kept until the read returns; a removal the fresh `Valid`/`Absent` snapshot no longer lists is pruned, and the revision moves if anything was pruned; a shape change (`Absent`↔`Valid`, or a fresh `Invalid`) voids the derived plan even when the desired set is unchanged |
| Plan request with a fresh `Invalid` / removed target | snapshot replaced by the fresh state | kept until the user re-checks; the Re-check control stays visible for a valid snapshot too |
| Apply succeeded | fresh read | cleared, revision bumped |
| Apply failed | unchanged | unchanged; no removal is claimed |

**Last package**

- Removing every managed package is allowed when the inventory is `Valid`: the
  plan rewrites the block to `home.packages = [ ];`, keeps the sidecar file and
  the import line, and shows the removal in the diff. No plan deletes the
  sidecar or the import.
- “Never selected a package” and “explicitly removed all packages” are different
  states. The former stays `EmptySelection` (nothing requested); the latter has
  a non-empty `ExplicitRemovals` and produces a reviewable plan.
- `Absent` with no additions is `EmptySelection`; there is nothing to remove.

**Sidecar parse failure**

- `Invalid` is fail-closed: no managed list is presented as a package inventory,
  the Add/Remove controls are absent, and a plan request is refused with a
  stable `inventory_invalid` readiness key plus the engine's own reason. A plan
  staged before the file became invalid is refused at apply time by the existing
  expected-hash conflict guard; WP3 adds no second check.
- No automatic repair: NHS does not rewrite, rename, back up or “fix” the
  damaged sidecar. Recovery is an external repair followed by the GUI's
  Re-check action, which dispatches the existing discovery request and re-reads
  the inventory; the state becomes `Valid` only through a later successful
  read. A plan request while the snapshot is `Invalid` stays refused rather
  than silently re-reading.
- Unreadable (IO/permission), non-UTF-8, duplicated attributes, interior
  comments and an unconfirmed import are all `Invalid`, never `Absent`.
- A plan built before the failure is discarded when the invalid state is
  observed; a stale validation or review cannot outlive it (the existing
  revision rule).
- `nix profile` and distribution packages are never enumerated or inferred, so
  their absence from the list says nothing about them.

**Conflict rules**

| Situation | Behavior |
| --- | --- |
| Add an attr already managed | notice `already_managed`; no desired-set change |
| Add an attr already added | notice `already_added`; idempotent, the set holds one copy |
| Same display name, different attr | information notice `same_name`; no identity decision, both may exist |
| Duplicate attr in the catalogue | already rejected at load (`CatalogError::DuplicateAttr`); not a runtime conflict |
| Duplicate display names in the catalogue | not an error; distinct attrs are distinct packages, the notice is per selection |
| Managed attr outside the catalogue | listed by attr; no display name, so no name comparison and no inference |
| Remove an attr not managed | not offered; a defensive event is ignored with `not_managed` |
| User `home.nix`, `nix profile`, distribution | never enumerated, never claimed as detected, never removable |

### WP3.1 — Read-only Managed Inventory

- **Target:** the user sees which packages NHS already manages and whether the
  sidecar is `Valid`, `Absent` or `Invalid`, without any write.
- **Scope:** pure core inventory parser reusing the rewrite guard; read-only
  import matcher; one default-sidecar-path helper shared with `prepare`; adapter
  read; app state and synchronous intent; bridge field and version bump; a
  read-only GUI panel. No plan consumes the result yet.
- **File candidates:** `crates/nhs-core/src/module.rs` (inventory type and
  parser), `crates/nhs-core/src/import.rs` (`sidecar_imported`, shared with
  `inject_sidecar`), `crates/nhs-core/src/flow.rs` (default module path),
  `crates/nhs-core/src/lib.rs` (re-exports), `crates/nhs-adapter/src/lib.rs`
  (`Session::inventory`), `crates/nhs-app/src/lib.rs`
  (`Intent::ReadInventory`, `Event::InventoryRead`, inventory field),
  `crates/nhs-app/src/strings.rs`, `crates/nhs-gui/src/bridge.rs` (inventory
  view, `STATE_VERSION` 4), `crates/nhs-gui/src/service.rs` (synchronous intent
  arm), `crates/nhs-gui/dist/app.js`, `crates/nhs-gui/dist/i18n.js`,
  `crates/nhs-core/tests/module.rs`, `crates/nhs-core/tests/import.rs`,
  `crates/nhs-gui/tests/contract.rs`, new
  `crates/nhs-gui/scripts/check-inventory.js`,
  `crates/nhs-gui/scripts/check-all.sh`.
- **Tests:** valid (sorted, unique, empty), absent, one invalid case per refusal
  class, invalid ≠ absent, unreadable = invalid, duplicate attr = invalid,
  exists-but-not-imported = invalid, imported-and-valid = valid, managed attr
  outside the catalogue is listed, adapter scratch-HOME read writes nothing,
  bridge JSON carries state and packages, DOM renders the four states, i18n
  parity after the version bump.
- **Negative safety:** `Invalid` yields no package list and no action; no
  `nix profile`/distribution enumeration; no name/path inference; the GUI source
  scan still finds no file write and no process spawn; no new write path.
- **Completion:** the Packages screen shows the NHS-managed list read-only with
  its state, and an `Invalid` notice offers Re-check (the existing discovery
  request, no write); a plan request still cannot see the inventory;
  `check-all.sh` passes; the real-desktop check is reported separately from the
  DOM test.

**Acceptance (2026-11-14):**
- `flow::inventory` reads the sidecar through `flow::sidecar`, the same resolver
  `prepare` uses; `module::inventory` reuses the rewrite guards and refuses a
  duplicate attribute instead of collapsing it.
- Core tests cover valid/absent/unreadable/not-imported/computed-import/
  unsupported-text/out-of-catalogue; app tests cover `Pending`,
  `NotApplicable`, a late read and a layout change; adapter and bridge tests
  cover a scratch-HOME read that writes nothing.
- `check-inventory.js` renders the four cases distinctly and asserts Re-check
  dispatches discovery. `STATE_VERSION` becomes 5 with the WP3.2 fields.
- Real desktop: **not run in this round**; the headless `--check` and
  `--flow-check` in `check-all.sh` passed, and the DOM test is labelled as such.

### WP3.2 — Explicit Add and Remove

- **Target:** add and remove packages as explicit operations, including clearing
  the last managed package, with a desired set that preserves everything it did
  not read.
- **Scope:** app explicit sets and events; core desired-set function; core
  `SettingsMode::{KeepExisting, Replace}` (GUI keeps, CLI replaces); plan-time
  inventory re-read and plan failure codes; adapter and service wiring; bridge
  events (`add`, `remove`; `toggle` retired, not aliased); GUI controls. No new
  package source.
- **File candidates:** `crates/nhs-core/src/flow.rs` (`desired_packages`,
  `SettingsMode`, `Selection`), `crates/nhs-core/src/module.rs` (`rewrite`/
  `render` keep-existing branch), `crates/nhs-app/src/lib.rs` (sets,
  `Add`/`Remove`, `InventoryInvalid`/`InventoryPending` refusal codes,
  post-apply lifecycle), `crates/nhs-app/src/strings.rs`,
  `crates/nhs-adapter/src/lib.rs` (`Session::plan` composes from the fresh
  inventory), `crates/nhs-gui/src/service.rs`, `crates/nhs-gui/src/bridge.rs`
  (`STATE_VERSION` 5), `crates/nhs-gui/dist/app.js`,
  `crates/nhs-gui/dist/i18n.js`, `crates/nhs-cli/src/app.rs`
  (`SettingsMode::Replace`), `crates/nhs-core/tests/flow.rs`,
  `crates/nhs-core/tests/module.rs`, `crates/nhs-app/tests/flows.rs`,
  `crates/nhs-gui/tests/contract.rs`.
- **Tests:** desired-set math (managed only, removal, addition, both, empty);
  add-already-managed; add-already-added; remove cancels add and vice versa;
  a search change does not touch the sets or a plan; removing the last package
  produces `home.packages = [ ];` and keeps the file and import;
  explicit-empty versus never-selected (`EmptySelection`); every Add/Remove
  bumps the revision; plan-time inventory changed → `inventory_changed`; fresh
  `Invalid` → `inventory_invalid`; settings block byte-identical after a
  package-only plan; apply success re-reads and clears the sets; apply failure
  keeps them; CLI `--set` still replaces settings; `check-i18n.js` derives the
  new readiness keys and both languages have them.
- **Negative safety:** remove is unavailable for `Unknown`/external entries;
  `Invalid` blocks add, remove and plan; no switch/rollback; the apply gate and
  the `EditEngine` hash/conflict guard are untouched.
- **Completion:** an explicit removal produces a plan diff that removes that
  attribute and nothing else in the block; the last-package case has one
  behavior and a test; a package-only plan cannot erase settings.

**Acceptance (2026-11-14):**
- `flow::desired_packages` is a pure function: managed minus removals, plus
  additions, exact `attr` strings, sorted and de-duplicated; a removal outside
  the fresh managed set is `DesiredSetError::RemovalNotManaged`.
- App: separate `PackageAdded`/`PackageRemoved`; add-on-removed cancels the
  removal (Restore), remove-on-added cancels the addition; every event bumps the
  revision and clears plan, validation, review and confirmation, including the
  documented no-ops; the last managed package is removable; an explicit clear is
  distinct from `EmptySelection`; a fresh `Invalid`/`InventoryChanged` failure
  replaces the snapshot, keeps the sets and voids the derived state; a completed
  re-check prunes a removal that no longer names a managed attr (and clears
  removals when the sidecar is `Absent`), bumping the revision when it prunes;
  a re-check that changes the sidecar shape (`Absent`↔`Valid`, or `Invalid`)
  voids the derived plan/validation/review even when the desired set is
  unchanged; a failed discovery keeps the explicit sets but voids the derived
  state because the layout is unreadable; an addition that became managed is
  kept because the union holds one
  copy, and one Remove on that managed row drops the redundant addition and
  records the removal; a successful apply clears both sets, a failed one keeps
  them, and a successful apply without a fresh read leaves the inventory
  `Unknown`, with a Re-check control on the catalogue screen.
- Adapter: `Session::plan` re-reads the sidecar and builds from that read;
  fresh `Invalid` → `inventory_invalid`, stale removal → `inventory_changed`,
  both carrying the fresh inventory. `SettingsMode::KeepExisting` copies the
  settings interior byte for byte; the CLI keeps `Replace`.
- GUI: Add / Undo add / Remove / Restore dispatch distinct events; a managed
  catalogue row shows `Managed` instead of an executable Add control, so no
  click dispatches a plan-invalidating no-op (the WP3.3 notice wording is still
  out of scope); Add and Remove controls are absent and Generate Plan is
  disabled when the inventory is invalid, pending, or the layout is not editable;
  a valid snapshot and a missing/unknown snapshot both show Re-check, which is
  the path that reconciles a stale removal or unlocks editing after an apply
  without a fresh read; zh/en keys are complete.
- Evidence: before the OMP review, `cargo test --workspace`, the GUI crate's
  tests, clippy and fmt all passed under `sh crates/nhs-gui/scripts/check-all.sh`
  (2026-11-14). After the review fixes, `cargo test -p nhs-app`
  (58 tests, built in a temporary `/tmp` target), every `check-*.js` and
  `cargo check --tests` for the GUI crate pass; the full gate and the GUI test
  binaries were **not re-run** because `/var/tmp` is full, so linking fails with
  `No space left on device`. No pre-existing cache was deleted. Real desktop:
  **not run in this round**.

### WP3.3 — Duplicate and conflict notices

- **Target:** every conflict class is visible, stable and translated, without
  inferring identity.
- **Scope:** one notice model shared by app and bridge; catalogue name lookup;
  wording in both languages; tests. No new ownership rule.
- **File candidates:** `crates/nhs-core/src/catalog.rs` (`entry(attr)` lookup),
  `crates/nhs-core/src/flow.rs` or a small helper (notice computation from the
  explicit sets and inventory), `crates/nhs-app/src/lib.rs` (notice model),
  `crates/nhs-gui/src/bridge.rs`, `crates/nhs-gui/dist/app.js`,
  `crates/nhs-gui/dist/i18n.js`, `crates/nhs-gui/scripts/check-i18n.js` (keys
  stay derived from Rust), `crates/nhs-app/tests/flows.rs`,
  `crates/nhs-gui/tests/contract.rs`.
- **Tests:** `already_managed`, `already_added`, `same_name` (different attr),
  `not_managed`, catalogue duplicate names produce one notice per affected
  selection and never a merge, a managed attr outside the catalogue produces no
  name notice, exact-attr comparison only.
- **Negative safety:** no name/path inference; user `home.nix`, `nix profile`
  and distribution packages are not claimed as detected; a notice never changes
  the desired set.
- **Completion:** every conflict class has one stable key, both translations, a
  test, and a sentence a beginner can act on; duplicates never silently change
  the desired set.

**Acceptance (2026-11-15):**
- `Catalog::entry(attr)` is an exact attribute lookup; it never matches a display
  name or a prefix.
- `nhs-app` owns one `Notice` model with stable codes `already_managed`,
  `already_added`, `same_name` and `not_managed`. Notices are read-only: they
  never change the desired set, ownership or the apply gate.
- `already_managed` and `already_added` are derived for current catalogue hits;
  a defensive add also records the matching notice. A defensive remove of an
  unmanaged attr records `not_managed`.
- `same_name` compares display names only: one notice per affected hit, with the
  managed attrs listed in `related_attrs`; a managed attr outside the catalogue
  has no name and produces no such notice; exact attrs never match themselves.
- A managed attr the user has explicitly removed is shown as Removed/Restore,
  so it produces neither `already_managed` nor a `same_name` related entry; a
  stale transient notice is cleared when the inventory snapshot is refreshed.
- The bridge carries `UiState.notices`; the catalogue renders a translated
  conflict list. `check-i18n.js` derives the four notice keys from
  `NoticeCode::code()`; both languages are complete.
- Tests: app notice classes, duplicate names, outside-catalogue and exact-attr
  cases; contract serialization; DOM notice rendering. `check-all.sh` passes
  (2026-11-15), including clippy, fmt, workspace/GUI tests and the headless
  flows. Real desktop: **not run in this round**.

### WP3.4 — GUI search pagination

- **Target:** reach curated results beyond the first 20 without changing the
  package source.
- **Scope:** pass the page through the bridge/search event; page controls; the
  page/total text. `catalog::search` already pages and clamps.
- **File candidates:** `crates/nhs-gui/src/bridge.rs` (accept `page`; keep
  `per_page` at 20 unless a UI need appears), `crates/nhs-gui/src/service.rs`,
  `crates/nhs-gui/dist/app.js`, `crates/nhs-gui/dist/i18n.js`, new
  `crates/nhs-gui/scripts/check-catalog.js`,
  `crates/nhs-gui/scripts/check-all.sh`, `crates/nhs-gui/tests/contract.rs`.
- **Tests:** page 1/2 equivalence with a direct `catalog::search`, last page,
  out-of-range page clamped, empty-query browse, total/pages text, the managed
  list and explicit sets unchanged across pages, selected rows survive a page
  change.
- **Negative safety:** curated remains the default tier; no full-Nixpkgs fetch
  in the GUI; no new process.
- **Completion:** a search with more than 20 hits can be browsed to the last
  page in the GUI; the managed list and explicit sets do not move.

**Acceptance (2026-11-16):**
- The bridge accepts `page` and keeps `per_page = 20`; `UiState.catalog` carries
  `page`, `pages`, `per_page`, `total` and the page hits.
- The catalogue shows `Page x of y · n result(s)` and Previous/Next controls;
  the ends are disabled, and a page change dispatches the same query with the
  requested page. A new search starts at page 1.
- Page 2 hits match a direct `catalog::search` page 2; out-of-range pages clamp
  to the last page. The managed list and explicit sets are untouched.
- Tests: contract pagination equivalence/clamp with a non-empty explicit set
  unchanged, new `check-catalog.js` asserting the same non-empty query is carried
  across pages, a new search resets to page 1 and its input query is carried,
  plus i18n keys in both languages.
- Full `check-all.sh` passes; real desktop: **not run in this round**.

## WP4 — Error diagnosis

**Daily step:** a failed build tells the user what to do next, with the raw
output still available.

**Current evidence:** `classify.rs` has 14 stable `ErrorKind` codes; the
validation screen shows a translated label, hint, raw summary, location and the
kept scratch copy.

**Change:**
- review the 14 hints against real build failures; add a “next step” that names
  the file and line when the engine reports one;
- never replace the raw output; keep the scratch-copy path visible;
- add a test per newly worded code; no new parser framework.

**Acceptance:** failing fixture builds map to the intended code and hint; the
raw text is still present; real build failure check on the fixture HOME.

**Acceptance (2026-11-16):**
- A failed validation with an engine-reported location maps the scratch-copy
  path back to the corresponding real configuration path when discovery provides
  a root, and shows a translated next step naming that `path:line:column`. When
  the mapping is unavailable, the next step explicitly says the location is in
  the validation copy and tells the user to fix the corresponding real file, not
  the copy. The original location, raw summary, hint and kept scratch path remain
  visible.
- `check-diagnosis.js` covers the real-config mapping and keeps the raw text;
  the 14 stable `ErrorKind` labels/hints remain derived into both languages.
- Existing fixture validation tests still pass; real build failure on the real
  fixture HOME is **not run in this round** (headless evidence only).

## WP5 — Diff and backup experience

**Daily step:** the user can read a plan, fold large diffs, and understand what
the backup can restore.

**Current evidence:** per-file diff, `+n −m`, 2000-line fold behind
`<details>`, content-addressed backups outside the config tree.

**Change:**
- show backup availability and restore scope next to the planned files;
- keep folding and paths exactly as rendered (no uppercasing);
- explain that a backup is the pre-apply bytes, not a generation rollback.

**Acceptance:** JS test for the backup note and fold; real desktop read of a
multi-file plan; no new restore execution path.

**Acceptance (2026-11-16):**
- The plan screen shows the backup scope next to the planned files: a backup of
  the pre-apply bytes is kept outside the configuration tree; it restores file
  contents, not a Home Manager generation, and rollback remains unavailable.
- `check-diff-fold.js` verifies the note, the 2000-line fold and the preserved
  last line; no restore execution path was added.
- Real desktop read of a multi-file plan: **not run in this round**.

## WP6 — Apply reliability

**Daily step:** a repeated or failed apply cannot silently write twice.

**Current evidence:** `RefusalCode::AlreadyApplied` refuses a revision already
applied; the confirm step reflects readiness. Failure recovery and snapshot
consistency are covered by tests but not by a real daily scenario.

**Change:** add real-scenario tests (apply, second apply refused, changed
selection applyable again) against the fixture HOME; no permission change.

**Acceptance:** the three scenarios pass with the real adapter; no activation.

**Acceptance (2026-11-16):**
- The app gate marks a successful revision as `AlreadyApplied` until a new
  selection/plan starts; the `ApplyState::Applied` record keeps the revision it
  was written from.
- Adapter test `apply_is_consumed_and_a_changed_selection_can_be_applied_again`
  covers success, a refused second apply of the same revision, and a second
  successful apply after a changed selection, all against the fixture HOME.
- No permission, activation, switch, rollback or GC path was added.

## WP7 — Generation and history cross-check

**Daily step:** the History screen agrees with `home-manager generations`.

**Current evidence:** `M7-gens` lists profile symlinks and marks the current
one; the named cross-check is deferred. `home-manager generations` is a process
call; the allowlist already contains `HomeManager`, but the subcommand and
failure policy need review before use.

**Change:** run the cross-check only if the WP review approves a read-only
`home-manager generations` invocation; otherwise parse the same profile
symlinks and state the limitation. Never infer a generation that the profile
does not contain.

**Acceptance:** on the real host, the cross-check reports identical ids/current
or an explicit “engine output unavailable”; no write, no switch.

**Acceptance (2026-11-16):**
- The adapter makes exactly one `home-manager generations` invocation with no
  additional arguments, no shell, no user input, through the existing
  `Program::HomeManager` allowlist, with a ten-second timeout and captured
  output; tests assert the program, the exact `generations` argument and the
  timeout with a fake runner.
- Missing command, nonzero exit, timeout, cancellation or an unparsable/mismatched
  result becomes `GenerationCrossCheck::Unavailable`; it never invents a
  generation. Matching ids/current become `Agree`.
- History uses the same resolved toolchain as validation, so a store-only
  installation (no `home-manager` on `PATH`) is queried too.
- The parser accepts the real line shape
  `2026-11-10 00:14 : id 4 -> … (current)`; the leading date must never be
  parsed as an id.
- Real-host result (2026-11-16): History shows
  `home-manager generations agrees: ids 1, 2, 3, 4; current 4.` No rollback or
  switch control was added. Details and limitations:
  `docs/m7-real-host-closeout.md`.

## WP8 — Flake Home Manager compatibility assessment

**Daily step:** a flake-home user gets an honest statement of what M7 can and
cannot do before M8.

**Current evidence:** discovery text-probes `flake.nix` for
`homeConfigurations.<user>` and imports; there is no inputs/outputs model.

**Change:** a read-only assessment section: detected attr, main file, whether
the flake references `home.nix`, and that input parsing/outputs belong to M8.
No flake evaluation, no `nix flake metadata`, no edits.

**Acceptance:** fixture flake-home shows the attr and the M8 boundary; unknown
or unsupported flake shapes are labelled as such.

**Acceptance (2026-11-16):**
- Discovery records whether the flake text references `home.nix`; the bridge
  exposes `flake_attr` and `flake_references_home_nix` only as facts.
- The discovery screen shows the detected `homeConfigurations.<user>` attr,
  main file, whether `home.nix` is referenced, and an explicit M8
  inputs/outputs boundary; no flake evaluation or metadata call was added.
- `check-discovery.js` covers the supported flake-home assessment; the unknown
  layout still shows the engine reason. The application was launched on the real
  desktop, but the flake-home assessment itself was **not** exercised there:
  this host has no `flake.nix` with `homeConfigurations.<user>`.

## Ordering

1. WP1 + WP2 (read-only discovery/status, highest daily value).
2. WP3.1 → WP3.2 → WP3.3 → WP3.4 (WP3.0 design finalized 2026-11-13;
   WP3.2 depends on the inventory from WP3.1; WP3.4 is independent of 3.2/3.3).
3. WP4 (error diagnosis) and WP5 (diff/backup) on existing flows.
4. WP6 (apply reliability tests).
5. WP7 only after the process-policy review; WP8 as the M8 hand-off note.

## Gate for every WP

`sh crates/nhs-gui/scripts/check-all.sh` plus the WP-specific tests above.
Report what was inspected, what ran, and what remains unverified; no fixture or
Xvfb result is presented as real-machine acceptance.
