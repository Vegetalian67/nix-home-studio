# M12 Lock & Export — L2 acceptance record

Status: **M12 L2 ACCEPTED — L3 PARTIAL (real-host export, no snapshot corpus)**
Date: 2026-11-22 (L2); 2026-12-05 (partial L3 addendum)
Baseline HEAD: `01722d3`
Design: `/home/ysz/orca/projects/project-reviews/NHS-M12-DESIGN.md`
SHA-256 `27af297368ddddd5740273fca9d915d71365e1ec8b64ae80f82f3332e8d82a7c`
Evidence level: **L2 plus a partial L3 read-only export**; full L3 (real
snapshot corpus, GUI/import, desktop) not run.

## Commands

All commands were run one at a time, no parallel cargo/check-all.

| # | Command | Exit | Result | Log |
| --- | --- | --- | --- | --- |
| 1 | `CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test -p nhs-core --test export` | 0 | **25 passed / 0 failed** | `/var/tmp/nhs-m12-f-export.log` |
| 2 | `CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test -p nhs-cli` | 0 | **46 passed / 0 failed** (6 suites) | `/var/tmp/nhs-m12-f-cli.log` |
| 3 | `CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test --workspace` | 0 | **663 passed / 0 failed** (36 suites) | `/var/tmp/nhs-m12-f-workspace.log` |
| 4 | workspace clippy `--all-targets -- -D warnings` | 0 | green | `/var/tmp/nhs-m12-f-clippy.log` |
| 5 | `cargo fmt --all --check` | 0 | green | `/var/tmp/nhs-m12-f-fmt.log` |
| 6 | `sh crates/nhs-gui/scripts/check-all.sh` | 0 | all checks passed | `/var/tmp/nhs-m12-f-check-all.log` |
| 7 | `node crates/nhs-gui/scripts/check-migration.js` | 0 | migration DOM checks pass | `/var/tmp/nhs-m12-f-check-migration.log` |
| 8 | `node crates/nhs-gui/scripts/check-i18n.js` | 0 | 2 languages, 436 keys each | `/var/tmp/nhs-m12-f-check-i18n.log` |
| 9 | purity grep on `crates/nhs-core/src/export.rs` | 0 | `purity: no forbidden APIs` | `/var/tmp/nhs-m12-f-purity.log` |

## A1–A15

| # | Result | Evidence |
| --- | --- | --- |
| A1 | **通过** | `ExportV1` private fields, `Serialize` only; private `ExportV1Wire` with `deny_unknown_fields`; `strict_wire_rejects_unknown_and_missing_fields` and `strict_wire_rejects_wrong_format_and_versions` pass. |
| A2 | **通过** | `serialized_export_has_only_machine_base_flake`: no top-level flake; `machine.base.flake` is the source. |
| A3 | **通过** | `strict_wire_rejects_wrong_format_and_versions`; `nested_machine_decode_failure_is_not_a_panic` returns `MachineProfile`, no panic. |
| A4 | **通过** | `tamper_matrix_is_rejected` covers machine/flake/snapshot/redaction/created/digest and version fields; `digest_tamper_is_rejected` covers digest changes. |
| A5 | **通过** | `export_is_deterministic_for_a_fixed_clock`: identical bytes/digest at fixed clock; different clock changes digest. |
| A6 | **通过** | `numeric_edges_are_not_lossy`: `2^53−1` bound, above-bound `DigestUnavailable`, negative/float `Decode`, machine float not valid. |
| A7 | **通过** | `snapshot_export_empty_is_no_snapshots`, `snapshot_export_projects_complete_records`, `snapshot_export_drops_resolved_from_and_backups`, `snapshot_export_relativizes_and_escapes_paths`, `snapshot_export_rejects_unknown_record_version`, `snapshot_export_rejects_non_utf8_paths`; `export_damaged_snapshot_fails_without_partial_output`. |
| A8 | **通过** | `redact_removes_user_and_adds_unknown`, `redact_preserves_other_profile_facts`, `redact_clears_flake_raw_and_url`, `redact_clears_input_original_raw_and_lock_original_url`, `redact_scrubs_distribution_pretty_name`, `redact_scrubs_snapshot_error`. |
| A9 | **通过** | `redact_refuses_unremovable_secret` returns `SensitiveData`. |
| A10 | **通过** | `redact_report_lists_included_excluded_cleared` asserts all three report arrays and stable paths. |
| A11 | **通过** | `export_json_decodes_and_verifies_without_writing`, `export_collects_snapshots_and_drops_backups`, `export_damaged_snapshot_fails_without_partial_output`; CLI self-check decode/verify. |
| A12 | **通过** | `export_restore_is_refused_and_reads_nothing`: exit 3, empty stdout, separate-safety-review message. |
| A13 | **通过** | Purity grep: no `std::fs`, `std::process`, `std::env`, `SystemTime`, `TcpStream`, or `Command` in `export.rs`. |
| A14 | **通过** | No GUI/import/restore implemented; `STATE_VERSION` is 9 in bridge and app; M10/M11 contracts unchanged by M12-F. |
| A15 | **通过（L3 附录）** | L3 is partial: real-host read-only export passed; snapshot corpus/import/GUI/restore remain NOT RUN below. |

## Decision

All A1–A15 pass for L2. **M12 L2 ACCEPTED. L3 PARTIAL.**

Scope limits: fixture profiles/snapshots and a fixture CLI, plus the partial real-host read-only export below; no real snapshot corpus, no real desktop, no GUI/import, no restore. The export is stdout-only.

## Real-machine status (partial L3)

On 2026-12-05, after the batch commit `8490234`, the built `nhs` binary ran
`nhs export --json` on the real CachyOS host: exit 0, 2425-byte export,
`no_snapshots` (0 records), redaction report 7 included / 2 excluded / 1
cleared (`host.user`), digest computed and verified by the CLI's internal
strict decode. Details and sanitization boundary are in
`docs/m10-m12-l3-read-only.md`.

This covers real-machine export of a real profile with no snapshot history. It
does not cover a real snapshot corpus, import/restore, the real desktop, or a
second machine.

## Explicitly not verified (L3)

- Real snapshot history/corpus; the run used `no_snapshots`.
- Import/restore; restore remains refused by design and needs a separate safety
  review.
- Real flake/lock corpus; the host has no flake root.
- Real desktop rendering; GUI export/import.
- Any switch, rebuild, rollback, GC, or user-config write.

The 2026-11-22 acceptance pass made no commit/push/tag; the batch was committed
as `8490234` on 2026-12-05. No pre-existing change was reset, reverted, or
cleaned.
