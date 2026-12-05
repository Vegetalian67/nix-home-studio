# NHS-M11 acceptance review

Date: 2026-11-22
Baseline: `01722d3`
Reviewer: local P3D rerun after P3C rework
Decision: **ACCEPTED — M11 L2 only**

## Scope

M11 read-only migration analysis: target/source `MachineProfileV1` summaries,
nine-dimension comparison, migration plan, and step decline. This review is
**L2 only**. No real-machine L3 evidence exists. No Apply, execution, switch,
rollback, or GC is in scope or was run.

## Gate result

All required commands were rerun one at a time, with no concurrent cargo or
`check-all.sh`.

| Gate | Result | Evidence |
| --- | --- | --- |
| Workspace tests | **PASS** | 633 passed, 0 failed (35 suites); `/var/tmp/nhs-m11-p3d-rerun-workspace.log` |
| GUI tests | **PASS** | 45 passed, 0 failed (8 suites); `/var/tmp/nhs-m11-p3d-rerun-gui.log` |
| Workspace clippy | **PASS** | exit 0; `/var/tmp/nhs-m11-p3d-rerun-clippy-ws.log` |
| GUI clippy | **PASS** | exit 0; `/var/tmp/nhs-m11-p3d-rerun-clippy-gui.log` |
| Formatting (both) | **PASS** | exit 0; `/var/tmp/nhs-m11-p3d-rerun-fmt-*.log` |
| Standalone E2E | **PASS** | 55 passed / 0 failed / 1 skipped; `/var/tmp/nhs-m11-p3d-rerun-e2e.log` |
| `check-all.sh` first | **PASS** | exit 0, all checks passed; `/var/tmp/nhs-m11-p3d-rerun-check-all-1.log` |
| `check-all.sh` second | **PASS** | exit 0, all checks passed; `/var/tmp/nhs-m11-p3d-rerun-check-all-2.log` |
| Migration DOM check | **PASS** | exit 0; `/var/tmp/nhs-m11-p3d-rerun-check-migration.log` |
| i18n check | **PASS** | exit 0, 2 languages / 436 keys; `/var/tmp/nhs-m11-p3d-rerun-check-i18n.log` |

The previous E2E SIGTERM failure is resolved by running the runner body in a real
child script that writes its own `$$`; the parent signals that pid. No assertion
was removed or weakened.

## A1–A14 disposition

Detailed evidence is in `docs/m11-migration.md`.

| Item | Result | Key evidence |
| --- | --- | --- |
| A1 | 通过 | App migration flow test + `check-migration.js` fixtures. |
| A2 | 通过 | Nine migration rows and fixed order asserted by DOM check. |
| A3 | 通过（有范围限制） | `overall_is_incompatible_or_indeterminate_under_current_m10`; no complete priority truth table. |
| A4 | 通过 | HM packages `Indeterminate` in app assertion and DOM. |
| A5 | 通过 | Unknown/Absent not Compatible; `flake_unreadable` visible. |
| A6 | 通过 | `migration::refit_tests::tampered_plan_digest_is_rejected` in workspace run; `!verify_digest()` on empty digest; decline digest changes. |
| A7 | 通过 | `Depends on` column + `data-migration-step-depends-on`; two-step DOM assertions. |
| A8 | 通过（有范围限制） | Source scan and read-only tests; no execution controls. No explicit fake-session write counter. |
| A9 | 通过 | EN/ZH check exit 0, 436 keys each. |
| A10 | 通过 | Version 8 refused; version 9 current. |
| A11 | 通过 | `nhs profile --json` decoded by `MachineProfileV1::decode`. |
| A12 | 通过 | E2E 55/0/1; `check-all.sh` exit 0 twice. |
| A13 | 通过 | `bridge::tests::migration_plan_view_rejects_a_tampered_digest`: true → false; serialized false. |
| A14 | 通过 | Contract test rejects raw profile/user/absolute path/host_extras leakage. |

A3 and A8 are accepted only with the scope limits stated; no item is waived.

## Acceptance status

- **M11 L2: ACCEPTED.**
- **L3: NOT RUN.**
- **No execution, no switch, no rollback, no GC.**
- No source, test, script, Cargo, ledger, or other document was changed by this
  acceptance pass. Only this review and `docs/m11-migration.md` were written.
- No commit/push/tag; no pre-existing change reset, cleaned, or reverted.

## Explicitly not verified (L3)

- Real second machine; real Nix/Home Manager output; real desktop double-click launch.
- Real `flake.lock` corpus; real activation, rollback, migration execution.
- Real Tauri rendering on the target distribution (Xvfb/DOM counts only as L2).
