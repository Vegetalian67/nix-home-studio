# M9 — Nix Doctor: implementation and verification

Status: **L2 READ-ONLY VERIFIED 2026-11-17** (fixtures); real-tool and
real-config desktop acceptance **L3 NOT RUN**. L2 names the evidence level, not
the absence of writes: M9.5 adds one reviewed `nixfmt` write through the edit
engine.
Design: `docs/m9-nix-doctor-design.md` (approved 2026-11-17, amended for the
M9.5 slice)
Scope: bounded read-only diagnostics with `nixfmt`, `statix`, `deadnix`;
PATH-only presence detection of `nixd`/`nil` (inventory-only, never run); and one
reviewed `nixfmt` change through the existing `EditEngine` write path. No `statix fix`, no `deadnix --edit`, no
`nixfmt <path>`, no shell, no tool installation, no NixOS system-root scan.

## 1. What was delivered

| Area | Implementation |
| --- | --- |
| Core model | `crates/nhs-core/src/doctor.rs`: `DoctorReport`, `ToolReport`, `FileReport`, `DoctorDiagnostic`, `DoctorUnknown`, `FormatPreview`, `DoctorLimits`, stable state/code vocabulary, `STATE_VERSION`-independent `format_version` |
| Process layer | `Program::{Nixfmt, Statix, Deadnix}` join the closed allowlist (five total with `nix`/`home-manager`); `CommandSpec.stdin` with a bounded writer thread and stable `RunError::Stdin`; timeout, cancel, process-group kill and capture caps unchanged |
| Inventory | `.nix` regular files under the resolved user root; skips `.git`, `.direnv`, `result`, `node_modules`, `target`; symlinked files resolving outside are refused; symlinked directories are reported (`symlink_outside` / `symlink_dir_skipped`) and never traversed; 128 candidate files, 2 MiB each, 16 MiB total, one aggregate `file_limit` unknown for the unscanned tail |
| `statix` | `check --stdin --config <resolved root> --format errfmt`, exact argv; `<stdin>>line:col:W\|E\|I:code:message` remapped to the real absolute path; exit 1 is findings, not failure; unparseable output is `bad_output` |
| `deadnix` | `--output-format json <absolute file>`, one file per invocation; exit 101 (JSON feature absent) is `unsupported_output`, never zero findings; location-bearing results are `dead-code` warnings, message-only results are `deadnix_file_error` errors with no invented line |
| `nixfmt` | stdin → stdout only; exit 0 and bounded output becomes a preview diff carrying the source SHA-256; non-zero/truncated is `format_error` |
| Availability | PATH-only `find_on_path`; no version probe, so every found tool is `Found { version: unknown }`; `nixd`/`nil` are inventory-only and never run |
| Adapter | `Session::doctor` runs one bounded pass with a cancel token; `build_doctor_fix` re-reads and hash-checks the file, re-runs `nixfmt` on those exact bytes, and stages an `EditEngine` plan in a dedicated slot; `validate_doctor_fix` uses the same validation gate and toolchain resolution as a package plan; `apply_doctor_fix` re-checks the hash and calls `EditEngine::commit` |
| App | `Step::Doctor`, `Intent::LoadDoctor`/`BuildDoctorFix`/`ValidateDoctorFix`/`ApplyDoctorFix`, attempt-bound stale rejection, root eligibility, and a dedicated `DoctorFixState` separate from the package plan/review/apply states; a Doctor re-run clears the format fix and its review |
| GUI | `STATE_VERSION = 8`, `UiState.doctor`/`doctor_fix`, `DoctorView.format_available`, `"doctor"` and `{"kind":"step","step":"doctor"}` events, nav capability gating with a truthful tooltip, read-only diagnostics page, and an M9.5 Format file → diff → review → validate → apply flow with stale/`validation_unavailable`/`format_error` states |
| Bridge | `{"kind":"doctor_format","path","hash"}`, `doctor_fix_reviewed`, `doctor_fix_validate`, `doctor_fix_apply`; `doctor_fix_*` jobs are cancellable except apply |

Root boundary: only `Layout::ClassicHome` and `Layout::FlakeHome` reach Doctor.
`Layout::FlakeNixos` returns `system_root_not_supported` with no read, process or
report; profile-only/unknown returns `no_config_root`.

## 2. Tests run

Run with the existing target directories (`/var/tmp/nhs-target`,
`/var/tmp/nhs-gui-target`), `CARGO_INCREMENTAL=0`.

| Command | Result |
| --- | --- |
| `cargo test -p nhs-core --test doctor` | 20 passed |
| `cargo test -p nhs-core --test proc` | 13 passed |
| `cargo test -p nhs-core --test safety` | 7 passed |
| `cargo test -p nhs-adapter --test session` | 25 passed |
| `cargo test -p nhs-app --tests` | 78 passed |
| `cargo test --workspace` (gate) | 431 passed total across all suites |
| GUI contract tests | 17 passed |
| `node check-doctor.js`, `check-i18n.js` | pass |
| `sh crates/nhs-gui/scripts/check-all.sh` | exit 0: fmt, clippy `-D warnings`, workspace/GUI tests, headless flows, source scan |

Covered by tests: exact argv and no-shell; statix `<stdin>` remap; exit 1 as
findings; deadnix JSON-absent, bad JSON and message-only results; nixfmt
failure/truncation; timeout, cancel (including cancel winning over the inventory
limit), budget exhaustion; file/count/total limits; symlinked files and
directories; unreadable root; all-tools-absent as `Complete`/`tools_absent`;
stale format hash with no process and no write; format happy path (disk
unchanged before commit, exact file written at commit, snapshot/backup);
validation failure and `validation_unavailable`; review/validate/apply gates;
cross-use refusal between package and format plans; Doctor re-run clearing the
format fix; fake tools that would write a sentinel never being asked to write;
source scan that `fix`/`--edit` argv is never constructed.

## 3. Real-machine status

- No real `nixfmt`, `statix`, `deadnix`, `nixd` or `nil` is installed on this
  host. Every tool interaction above is a scripted fake; positive real-tool
  output and real `statix`/`deadnix` JSON behaviour are **unverified**.
- **Real WebKitGTK desktop check (2026-11-17, fixture HOME, fake tools).** The
  built `nhs-gui` was launched on the real Wayland desktop with
  `HOME=/var/tmp/nhs-m9-desktop/home` and a fake `nixfmt`/`statix`/`deadnix`/
  `home-manager` on `PATH`. Through AT-SPI the Doctor page rendered the five
  tool rows (`nixfmt`/`statix`/`deadnix` found at the fixture paths with
  `version unknown`; `nixd`/`nil` not found, not run), the file preview, the
  `Format file` control, the review checkbox, `Validate formatting` and then
  `Apply formatting`. Applying wrote only the fixture `home.nix`
  (`24.05` → `24.11`), recorded a backup and an `applied` snapshot under the
  fixture state directory, and left the real user HOME and Nix configuration
  untouched. This is a **fixture/fake-tool** desktop check, not a real-tool or
  real-configuration acceptance.
- `check-doctor.js` remains a DOM-level check and must not be reported as
  real-machine acceptance.
- No `home-manager switch`, activation, rollback, GC, installation or
  privileged command was run.
- Version probes are intentionally unimplemented: `nixfmt`'s version flag is
  unverified upstream, and `nixd`/`nil` must never be executed.

## 4. Static, offline and no-write guarantees

- Only the closed five-program allowlist exists; `nixd`/`nil` have no process
  path and `nixos-rebuild` still cannot be expressed.
- `statix fix` and `deadnix --edit` are not in any argv constructor and are
  covered by a source scan.
- `nixfmt` never receives a path argument; the doctor path is stdin/stdout
  only, and the format path writes solely through `EditEngine::commit`.
- No network or store access, no evaluation, no `/etc/nixos` scan, no tool
  installation.
- All file reads are bounded to the resolved user configuration root.

## 5. Known limitations

- Files beyond 128 candidate `.nix` paths are not scanned; the report says so
  with one `file_limit` unknown and stays `partial`.
- Symlinked directories are reported and not traversed; configurations that
  keep modules behind directory symlinks will show those modules as skipped.
- `statix` JSON output is not used (errfmt is the baseline); `deadnix` requires
  a JSON-enabled build, otherwise the tool row is `unsupported_output`.
- Formatting is one file at a time; there is no batch format and no formatting
  of `flake.nix` unless it is inside the Doctor root.
- Doctor does not explain build errors; the existing validation `Diagnosis`
  remains the only path for that.
- Real-tool, real-desktop and cross-distro acceptance remain open, as noted in
  §3.
