# M11 migration — L2 acceptance record

Status: **M11 L2 ACCEPTED — L3 NOT RUN (DEFERRED)**
Date: 2026-11-22
Baseline HEAD: `01722d3`
Evidence level: **L2 only; L3 NOT RUN / DEFERRED** (no second machine; see
`docs/m11-l3-prerequisites.md`)
Boundary: read-only migration analysis. No Apply, no execute, no switch, no rollback, no GC.

This record follows `docs/gate-levels.md`. All required commands below were
rerun for this acceptance pass, one at a time, with no concurrent cargo or
`check-all.sh`. The earlier P3D rejection is superseded by the P3C rework.

## Commands run

| # | Command | Date | Exit | Passed/failed | Log |
| --- | --- | --- | --- | --- | --- |
| 1 | `CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test --workspace` | 2026-11-22 | **0** | **633 passed / 0 failed** (35 suites) | `/var/tmp/nhs-m11-p3d-rerun-workspace.log` |
| 2 | `CARGO_TARGET_DIR=/var/tmp/nhs-gui-target cargo test --manifest-path crates/nhs-gui/Cargo.toml` | 2026-11-22 | **0** | **45 passed / 0 failed** (8 suites) | `/var/tmp/nhs-m11-p3d-rerun-gui.log` |
| 3 | workspace clippy `--all-targets -- -D warnings` | 2026-11-22 | **0** | green | `/var/tmp/nhs-m11-p3d-rerun-clippy-ws.log` |
| 4 | GUI clippy `--all-targets -- -D warnings` | 2026-11-22 | **0** | green | `/var/tmp/nhs-m11-p3d-rerun-clippy-gui.log` |
| 5 | `cargo fmt --all --check` | 2026-11-22 | **0** | green | `/var/tmp/nhs-m11-p3d-rerun-fmt-all.log` |
| 6 | `cargo fmt --manifest-path crates/nhs-gui/Cargo.toml --check` | 2026-11-22 | **0** | green | `/var/tmp/nhs-m11-p3d-rerun-fmt-gui.log` |
| 7 | `sh scripts/test-e2e-isolation.sh` | 2026-11-22 | **0** | **55 passed / 0 failed / 1 skipped** | `/var/tmp/nhs-m11-p3d-rerun-e2e.log` |
| 8 | `sh crates/nhs-gui/scripts/check-all.sh` (first) | 2026-11-22 | **0** | all checks passed | `/var/tmp/nhs-m11-p3d-rerun-check-all-1.log` |
| 9 | `sh crates/nhs-gui/scripts/check-all.sh` (second) | 2026-11-22 | **0** | all checks passed | `/var/tmp/nhs-m11-p3d-rerun-check-all-2.log` |
| 10 | `node crates/nhs-gui/scripts/check-migration.js` | 2026-11-22 | **0** | nine dimensions, HM Indeterminate, digest gate, no execution control | `/var/tmp/nhs-m11-p3d-rerun-check-migration.log` |
| 11 | `node crates/nhs-gui/scripts/check-i18n.js` | 2026-11-22 | **0** | 2 languages, 436 keys each | `/var/tmp/nhs-m11-p3d-rerun-check-i18n.log` |

The E2E SIGTERM case now runs its body in a real child script that writes its
own `$$`; the parent signals that pid. This is why the standalone E2E is
55/0/1 and both `check-all.sh` runs exit 0.

## A1–A14

| # | Result | Evidence | Scope limit |
| --- | --- | --- | --- |
| A1 | **通过** | `migration_compares_nine_dimensions_and_plans_without_execution` in workspace log; `check-migration.js` renders target/source fixtures and exits 0. | App/flow and DOM fixtures, not a real machine. |
| A2 | **通过** | `check-migration.js` asserts exactly nine `data-migration-dimension` rows and their fixed order; command exit 0. | Fixture/core order only. |
| A3 | **通过（有范围限制）** | `overall_is_incompatible_or_indeterminate_under_current_m10` in the workspace run; DOM fixture asserts Indeterminate overall. | No complete priority truth-table test; covered outcomes only. |
| A4 | **通过** | App test asserts HM packages `Indeterminate`; `check-migration.js` asserts the HM row says Indeterminate and not Compatible. | Fixture profiles only. |
| A5 | **通过** | Workspace tests `invalid_and_not_applicable_package_states_are_indeterminate` and `version_absent_is_defensive_indeterminate`; `check-migration.js` verifies `flake_unreadable` is visible and no Compatible conclusion for Unknown/Absent. | Does not enumerate every unknown code. |
| A6 | **通过** | `migration::refit_tests::tampered_plan_digest_is_rejected` passes in the workspace run: minimal plan with `Sha256Hex::empty()` has `!verify_digest()`. `plan_verifies_digest_after_decline` and `decline_blocks_dependent_and_changes_digest` also pass. | L2 unit evidence only. |
| A7 | **通过** | `check-migration.js` uses two steps and asserts the `Depends on` header, the empty `—`/empty `data-migration-step-depends-on` first cell, and the second cell value `home_manager_packages`; page still has no Apply/Execute/Switch/Rollback/GC control. | DOM assertion, not a visual desktop capture. |
| A8 | **通过（有范围限制）** | `source_contains_no_write_or_spawn_apis` and `check_mode_writes_nothing` pass in the GUI run/check-all; source read uses only `nhs_adapter::load_profile`; migration page has no execution controls. | No explicit fake-session write-call counter was located; evidence is source scan + read-only tests + no execution control. |
| A9 | **通过** | `check-i18n.js` exit 0: 2 languages, 436 keys each. | Implemented pages only. |
| A10 | **通过** | `check-migration.js` renders a version-8 state and requires the state-format refusal; bridge/app use version 9. | DOM refusal, not a real window. |
| A11 | **通过** | `profile_json_is_a_valid_machine_profile_and_does_not_write_fixture` in the workspace run; `nhs profile --json` output is accepted by `MachineProfileV1::decode`. | Fixture CLI, not real Nix output. |
| A12 | **通过** | Standalone E2E exit 0 with **55 passed / 0 failed / 1 skipped**; `check-all.sh` run twice, both exit 0 (“all checks passed”), logs `...check-all-1.log` and `...check-all-2.log`. | L2 isolation/DOM tests only. |
| A13 | **通过** | `bridge::tests::migration_plan_view_rejects_a_tampered_digest` passes in the GUI run: valid plan `digest_valid=true`; after `tamper_digest_for_test()`, `digest_valid=false` and serialized field is false. `migration_view_is_summary_only_and_plan_digest_is_rust_verified` also passes. | Rust unit/integration evidence, no real desktop. |
| A14 | **通过** | `migration_view_is_summary_only_and_plan_digest_is_rust_verified` in the GUI run rejects `"base"`, `"user"`, `"host_extras"`, and `/home/`; `ProfileSummary` has no raw profile/path/backup fields. | Contract fixture, not a real profile file displayed in a window. |

## Decision

All A1–A14 are satisfied for **L2**. A3 and A8 carry explicit scope limits above;
no item is waived.

**M11 L2 ACCEPTED. L3 NOT RUN / DEFERRED** (blocked on a real second machine;
prerequisites in `docs/m11-l3-prerequisites.md`).

## Explicitly not verified (L3)

- Real second machine; real Nix/Home Manager output; real desktop double-click launch.
- Real `flake.lock` corpus; real activation, rollback, migration execution.
- Real Tauri rendering on the target distribution (Xvfb/DOM counts only as L2).
- **No execution, no switch, no rollback, no GC.**
- L3 start conditions, authorization and sanitized evidence are listed in
  `docs/m11-l3-prerequisites.md`; the blocker is `DEFERRED`, not `INVALID`.
