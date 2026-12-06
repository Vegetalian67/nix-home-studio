# NHS-M12 acceptance review

Date: 2026-11-22 (L2 review); 2026-12-05 (partial L3 addendum)
Baseline: `01722d3`
Reviewer: local M12-F acceptance pass
Decision: **ACCEPTED — M12 L2; L3 PARTIAL addendum 2026-12-05**

Design: `/home/ysz/orca/projects/project-reviews/NHS-M12-DESIGN.md`
SHA-256 `27af297368ddddd5740273fca9d915d71365e1ec8b64ae80f82f3332e8d82a7c`

## Gate result

All required commands were run one at a time, with no parallel cargo or
`check-all.sh`.

| Gate | Result | Evidence |
| --- | --- | --- |
| Core export tests | **PASS** | 25 passed / 0 failed; `/var/tmp/nhs-m12-f-export.log` |
| CLI tests | **PASS** | 46 passed / 0 failed; `/var/tmp/nhs-m12-f-cli.log` |
| Workspace tests | **PASS** | 663 passed / 0 failed (36 suites); `/var/tmp/nhs-m12-f-workspace.log` |
| Workspace clippy | **PASS** | exit 0; `/var/tmp/nhs-m12-f-clippy.log` |
| Formatting | **PASS** | exit 0; `/var/tmp/nhs-m12-f-fmt.log` |
| GUI `check-all.sh` | **PASS** | all checks passed; `/var/tmp/nhs-m12-f-check-all.log` |
| Migration DOM | **PASS** | exit 0; `/var/tmp/nhs-m12-f-check-migration.log` |
| i18n | **PASS** | exit 0, 436 keys; `/var/tmp/nhs-m12-f-check-i18n.log` |
| Core purity grep | **PASS** | no forbidden APIs; `/var/tmp/nhs-m12-f-purity.log` |

## A1–A15

| # | Result | Evidence |
| --- | --- | --- |
| A1 | 通过 | `ExportV1` private/Serialize-only + private deny-unknown wire; `strict_wire_*` tests. |
| A2 | 通过 | `serialized_export_has_only_machine_base_flake`. |
| A3 | 通过 | wrong format/version tests + nested machine decode failure test. |
| A4 | 通过 | `tamper_matrix_is_rejected`, `digest_tamper_is_rejected`. |
| A5 | 通过 | `export_is_deterministic_for_a_fixed_clock`. |
| A6 | 通过 | `numeric_edges_are_not_lossy`. |
| A7 | 通过 | `snapshot_export_*`; damaged snapshot CLI test. |
| A8 | 通过 | `redact_*`, including input original raw and lock original url. |
| A9 | 通过 | `redact_refuses_unremovable_secret`. |
| A10 | 通过 | `redact_report_lists_included_excluded_cleared`. |
| A11 | 通过 | `export_json_*`, `export_collects_*`, `export_damaged_*`; self-check decode/verify. |
| A12 | 通过 | `export_restore_is_refused_and_reads_nothing` exit 3. |
| A13 | 通过 | purity grep reports no forbidden APIs. |
| A14 | 通过 | no GUI/import/restore; `STATE_VERSION=9`; M10/M11 contracts untouched. |
| A15 | 通过 | L3 addendum 2026-12-05: real-host export partial; snapshot corpus/import/GUI still NOT RUN. |

## Acceptance status

- **M12 L2: ACCEPTED.**
- **L3: PARTIAL** (real-host export, 2026-12-05); snapshot corpus, import and
  GUI export remain **NOT RUN**.
- Scope: fixture profiles/snapshots and fixture CLI, plus the partial real-host
  export addendum; no real snapshot corpus, real desktop, GUI/import, or restore.
- Export is stdout-only and read-only; no switch, rebuild, rollback, GC, or
  user-config write.
- No source/test/Cargo/CLI/GUI change was made by M12-F. Only the two acceptance
  documents and the roadmap M12 status were written.
- No commit/push/tag; no pre-existing change reset, reverted, or cleaned.

## Explicitly not verified (L3)

- Real snapshot corpus; import; real flake/lock corpus; real Nix/Home Manager.
- Real desktop rendering; GUI export/import.
- Restore implementation; file manifests; activation.

## L3 addendum (2026-12-05)

Real-host `nhs export --json` exited 0 with `no_snapshots`; strict decode, digest and redaction were verified. See `docs/m12-lock-export.md` and `docs/m10-m12-l3-read-only.md`. A real snapshot corpus, import/restore and GUI export remain **NOT RUN**.
