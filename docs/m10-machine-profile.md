# M10 Machine Profile — L2 acceptance record

Status: **M10 L2 ACCEPTED — L3 PARTIAL (read-only host/Nix facts)**
Date: 2026-12-05
Baseline HEAD: `01722d3`
Evidence level: **L2 plus a partial L3 read-only run**; full L3 (real Home
Manager version, real flake corpus, real desktop) not run.
Boundary: read-only machine profile collection. No Apply, no execute, no switch,
no rollback, no GC, no user-config write.

This record closes the M10 bookkeeping gap: the implementation shipped in the
same working-tree batch as M11/M12 (2026-11-22), but the roadmap still said
“已定义，未开始” and M10 had no acceptance record. Acceptance criteria A1–A10
are derived from the M10 scope in `docs/product-roadmap.md` §13 and the tests
that actually exist; nothing was added to the code by this pass.

## Commands run

All commands were run one at a time on 2026-12-05, with no concurrent cargo or
`check-all.sh`.

| # | Command | Exit | Result | Log |
| --- | --- | --- | --- | --- |
| 1 | `CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test --workspace` | 0 | **663 passed / 0 failed** (36 suites; includes 75 M10 tests) | `/var/tmp/nhs-review-20261205/01-workspace-test.log` |
| 2 | `CARGO_TARGET_DIR=/var/tmp/nhs-gui-target cargo test --manifest-path crates/nhs-gui/Cargo.toml` | 0 | **45 passed / 0 failed** (8 suites; batch regression) | `/var/tmp/nhs-review-20261205/02-gui-test.log` |
| 3 | workspace clippy `--all-targets -- -D warnings` | 0 | green | `/var/tmp/nhs-review-20261205/03-workspace-clippy.log` |
| 4 | GUI clippy `--all-targets -- -D warnings` | 0 | green | `/var/tmp/nhs-review-20261205/04-gui-clippy.log` |
| 5 | `cargo fmt --all --check` | 0 | green | `/var/tmp/nhs-review-20261205/05-fmt-all.log` |
| 6 | `cargo fmt --manifest-path crates/nhs-gui/Cargo.toml --check` | 0 | green | `/var/tmp/nhs-review-20261205/06-fmt-gui.log` |
| 7 | `sh scripts/test-e2e-isolation.sh` | 0 | 55 passed / 0 failed / 1 skipped | `/var/tmp/nhs-review-20261205/07-e2e.log` |
| 8 | `sh crates/nhs-gui/scripts/check-all.sh` | 0 | all checks passed; source scan: writes confined to scratch tree, no process spawns | `/var/tmp/nhs-review-20261205/08-check-all.log` |
| 9 | `node crates/nhs-gui/scripts/check-migration.js` | 0 | nine dimensions, digest gate, no execution control | `/var/tmp/nhs-review-20261205/09-check-migration.log` |
| 10 | `node crates/nhs-gui/scripts/check-i18n.js` | 0 | 2 languages, 436 keys each | `/var/tmp/nhs-review-20261205/10-check-i18n.log` |

The 2026-11-22 M11/M12 logs remain the original acceptance evidence; the
2026-12-05 re-run shows the same tree still reproduces.

## A1–A10

| # | Result | Evidence | Scope limit |
| --- | --- | --- | --- |
| A1 | **通过** | `ProfileV1` strict decode: `profile_round_trips_through_json`, `decode_rejects_version_two`, `decode_rejects_version_zero`, `decode_rejects_foreign_format`, `decode_rejects_unknown_top_level_field`. | Fixture JSON only. |
| A2 | **通过** | `profile_encoding_is_byte_deterministic`, `machine_profile_encoding_is_byte_deterministic`. | Fixed fixture values. |
| A3 | **通过** | `MachineProfileV1` private fields, `Serialize` only, strict wire: `machine_profile_round_trips`, `machine_profile_rejects_version_two`, `machine_profile_rejects_foreign_format`, `machine_profile_rejects_unknown_top_level_field`, `machine_profile_rejects_unknown_nested_field`, `machine_profile_rejects_missing_base_field`, `machine_profile_has_no_public_deserialize`. | Fixture JSON only. |
| A4 | **通过** | `os_release_parses_quotes_and_partial_fields`, `os_release_without_id_is_unparsable`, `parse_kernel_release_rejects_nul_and_empty`, `version_line_extracts_token`, `version_line_rejects_garbage`, `distribution_missing_version_id_is_absent`. | Parsing fixtures; no real `/etc/os-release` read in tests. |
| A5 | **通过** | `nix_profile_names_drop_paths_urls_and_traversal`, `nix_profile_keeps_at_in_names`, `nix_profile_sorted_and_duplicates_rejected`, `new_host_string_fields_reject_absolute_and_parent`, `config_layout_drops_reason`. | Fixture `nix profile list --json` output. |
| A6 | **通过** | Adapter probes bounded: `profile_version_probes_record_argv_timeout_and_cap`, `profile_version_probe_failure_is_unknown`, `profile_hm_version_uses_from_store_without_command`, `profile_nix_profile_list_*`, `profile_uses_session_cancel_token`, `profile_makes_no_write_and_no_eval`, `profile_packages_unknown_layout_is_unknown_not_not_applicable`, `profile_os_release_*`. | Fake runner/filesystem; not real Nix. |
| A7 | **通过** | `load_profile` 4 MiB cap and read-only: `load_profile_accepts_valid_json_without_changing_bytes`, `load_profile_rejects_missing_and_invalid_utf8`, `load_profile_rejects_oversize_unknown_fields_and_old_version`, `profile_load_does_not_apply_or_spawn`. | Local file only. |
| A8 | **通过** | CLI: `profile_json_is_a_valid_machine_profile_and_does_not_write_fixture`, `profile_human_output_is_a_summary_not_raw_json`, `profile_unknown_argument_is_usage_failure`. | Fixture HOME; no real host. |
| A9 | **通过** | Core modules (`profile.rs`, `machine_profile.rs`) contain no `std::fs`, `std::process`, `std::env`, `SystemTime`, or network APIs; adapter is the only I/O layer; `check-all.sh` source scan confirms no process spawns in the checked flows. | Source scan, not a formal proof. |
| A10 | **部分通过（L3 只读子集）** | Real-host `nhs profile --json` exit 0; see `docs/m10-m12-l3-read-only.md`. Full L3 remains NOT RUN. | Host/Nix facts only; no HM version, flake corpus, or desktop. |

## Real-machine status (partial L3)

On 2026-12-05, after the batch commit `8490234`, the built `nhs` binary ran on
the real host: `nhs profile --json` exited 0 with a real CachyOS/Nix profile
(Nix 2.35.4, `profile_only` layout, 8 `nix profile` packages, distribution
`cachyos`, Home Manager present via `nix run` with version `not_probed`, flake
absent). The same profile was embedded in `nhs export --json`, whose internal
strict decode and digest verification exited 0. Details, commands and the
sanitization boundary are in `docs/m10-m12-l3-read-only.md`.

This is L3 evidence for host/Nix/profile collection only. It does not cover the
real Home Manager binary version, a real flake/lock corpus, or the desktop.

## Decision

**M10 L2 ACCEPTED. L3 PARTIAL (read-only host/Nix facts).**

M10 does not change `STATE_VERSION`; the GUI state version 9 in the same batch
belongs to M11/M12. M10 is the data-model and CLI prerequisite that M11 A11
consumes via `nhs profile --json`.

## Explicitly not verified (L3)

- Real Home Manager binary version (the host exposes it via `nix run`, so the
  probe is `not_probed`); only the invocation is known.
- Real flake/lock corpus and any flake evaluation; the host has no flake root.
- Real snapshot history for export; `nhs export` ran with `no_snapshots`.
- Real desktop rendering; GUI profile/migration/export views remain L2 fixture
  checks.
- Any activated system, store query, or network access.

The acceptance pass itself made no commit/push/tag; the batch was committed as
`8490234` on branch `m10-m12-l2-batch` on 2026-12-05 (not pushed, not merged).
`docs/product-roadmap.md` records the L2/L3 status.
