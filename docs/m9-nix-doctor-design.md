# M9 — Nix Doctor: design and boundary review

Status: **L2 READ-ONLY VERIFIED (fixtures) 2026-11-17**; real-tool and
real-desktop acceptance **L3 NOT RUN** (`docs/m9-nix-doctor.md`)
Date: 2026-11-17
Source of scope: `docs/product-roadmap.md` §5 domain E, §7, §12
Predecessor: M8 Flake Foundation (`docs/m8-flake-foundation.md`)

M9 adds an independent, core-owned diagnostic service for Home Manager
configuration files. It does not add an activation path, does not replace the
existing validation/build diagnosis, and does not make any external tool a hard
dependency.

**Root boundary (M9 normative).** Doctor applies **only** to user configuration roots:

- `Layout::ClassicHome { .. }`
- `Layout::FlakeHome { .. }`

`Layout::FlakeNixos { .. }` — including `/etc/nixos/flake.nix` detected as a
system root — is **not** scanned by M9. The GUI shows the stable state
`system_root_not_supported` with a short reason that NixOS system diagnosis
needs its own safety review. In that state Doctor runs no tool, reads no file
for Doctor, produces zero diagnostics, and never renders a clean result.
`capabilities.doctor` is false for that layout.

A future NixOS-root Doctor requires a separate design covering read-only system
paths, permissions and the Domain C boundary; it is not part of M9.

## 1. Scope decision per tool

| Tool | M9 scope | What M9 does | What M9 does not do |
| --- | --- | --- | --- |
| `nixfmt` | (a) run and use output | Formats the current bytes on stdin and returns a candidate file body. M9.1 shows it as a preview; M9.5 is the required last M9 slice that turns it into a reviewed format change. | Never passes a file path to `nixfmt`; never lets it write in place; no repository-wide formatter integration. |
| `statix` | (a) run and parse | `statix check` on the bounded file inventory, structured diagnostics, line/column. | No `statix fix`, no `statix single`, no auto-apply of suggestions. Suggestions may be displayed as text only. |
| `deadnix` | (a) run and parse | `deadnix` read-only scan, structured diagnostics for unused bindings. | Never `--edit`/`-e`; no auto-fix. |
| `nixd` | (b) availability assessment only | PATH inventory as `Found { version: Unknown }` or `Absent`, and a clear “LSP is not started” statement. No version probe and no process. | No process, no allowlist entry, no LSP client, no JSON-RPC, no hover/completion/rename/diagnostic protocol, no project evaluation. |
| `nil` | (b) same as `nixd` | Same PATH-only inventory; no process and no allowlist entry. | Same. |

“Integration assessment” for `nixd`/`nil` means exactly: resolve the executable
from the recorded `PATH`, record `Found { version: Unknown }` or `Absent`, and
show that this build does not start an LSP server. There is **no process and no
allowlist entry** for either tool in M9. A version probe would require a
separate reviewed slice with the exact flag/output shape cited; `nixd` with no
arguments starts a stdio LSP server and can hang, so an unverified probe is not
acceptable. Assessment does **not** mean parsing LSP diagnostics or claiming
editor integration. A future LSP client needs its own design, process model,
lifecycle/cancellation model and security review.

`nixfmt` does not produce lint diagnostics; its output is a candidate body.
`statix` and `deadnix` produce diagnostics only in M9. The existing
`nix build --dry-run` validation and its `Diagnosis` remain the only build-error
explanation path; Doctor must not duplicate or replace it.

## 2. Verified tool facts and evidence

No tool is installed on the real host, so no local `--help` was available. The
following was checked against upstream source/README on 2026-11-17 and is
labelled with its status.

| Fact | Source | Status |
| --- | --- | --- |
| `deadnix` flags include `-e/--edit` (writes files), `-f/--fail`, `-o/--output-format <human-readable|json>`, `-V/--version`; JSON is feature-gated by `json-out`. | <https://raw.githubusercontent.com/astro/deadnix/master/README.md>; <https://raw.githubusercontent.com/astro/deadnix/master/src/main.rs> | Verified in upstream master |
| `deadnix` JSON is one object per file on stdout: `{"file": "...", "results": [{"message": "...", "line": n, "column": n, "endColumn": n}]}`; file read/parse errors can produce `results` with only `message`. | <https://raw.githubusercontent.com/astro/deadnix/master/src/report.rs>; `src/main.rs` | Verified in upstream master |
| `statix check` accepts one target path; `--stdin` makes it read one file from stdin; `--format`/`-o` accepts `stderr`, `errfmt`, and `json` only when built with the `json` feature; `statix check` exits 1 when findings exist. | <https://github.com/nerdypepper/statix> (README); `bin/src/config.rs`, `bin/src/lint.rs`, `bin/src/traits.rs` | Verified in upstream master |
| `statix errfmt` is one line per diagnostic: `file>line:column:W|E|I:code:message`. | `bin/src/traits.rs` (upstream master) | Verified in upstream master |
| `statix` JSON includes `file` and `report[]` with `note`, `code`, `severity`, `diagnostics[]` (`at.from/to.line/column`, `message`, optional `suggestion.at/fix`); it is pretty-printed JSON for one `--stdin` file. | `bin/src/traits.rs` (upstream master) | Verified in upstream master |
| `nixfmt < input.nix` reads stdin and writes formatted content to stdout; `nixfmt file.nix` would write the file, which M9 never invokes. | <https://raw.githubusercontent.com/NixOS/nixfmt/master/README.md> | Verified in upstream master |
| `nixfmt` version flag and exact version output | not inspected locally or in a pinned CLI reference | **Unverified** |
| `nixd --version`, `nil --version` and their exact output | not inspected locally or in a pinned CLI reference | **Unverified** |
| Host currently has none of the five tools on `PATH` | established task fact; not re-investigated here | Given |

Design risks from this table:

1. `statix` and `deadnix` JSON output may be absent in the package a user has.
   M9 must never treat that as “no findings”. It reports an explicit
   `unsupported_output`/`json_unavailable` state.
2. `statix errfmt` is the verified baseline because it is available in every
   build; JSON is attempted only as a later parser/capability slice.
3. `nixd`/`nil` are assessment-only; an unverified version flag cannot become a
   claim that the LSP is usable.
4. Upstream `master` is not a pinned release. Implementation must pin the
   documented CLI assumptions in tests with scripted output; runtime output is
   parsed defensively and any shape mismatch is an explicit error.

## 3. Core-owned report model

New module: `crates/nhs-core/src/doctor.rs` (or `doctor/` if the parser grows).
It has no GUI or process knowledge; it accepts observations and produces a
serializable report.

```rust
pub const DOCTOR_FORMAT_VERSION: u32 = 1;

pub enum ToolId { Nixfmt, Statix, Deadnix, Nixd, Nil }
pub enum ToolAvailability {
    Absent,
    Found { path: PathBuf, version: VersionState },
    Unreadable { path: PathBuf, detail: String },
}
pub enum VersionState {
    Known(String),
    Unknown,          // executable found, version probe unavailable/failed
    Unsupported(String),
}
pub enum ToolRunState {
    NotRun,
    Clean,
    Findings,
    Skipped { code: String },
    ToolError { code: String, detail: String },
    Cancelled,
    TimedOut,
    UnsupportedOutput { detail: String },
}

pub enum FileCheckState {
    /// Read and eligible for tool runs; this is not a diagnosis result yet.
    /// M9.5 may add per-tool/per-preview state and must not treat this as
    /// "tool checked and clean".
    Checked { bytes: u64 },
    Skipped { code: String, detail: String },
    Unreadable { detail: String },
}

pub struct FileReport {
    pub path: PathBuf,
    pub state: FileCheckState,
}

pub struct DoctorReport {
    pub format_version: u32,
    pub root: PathBuf,
    pub generated_unix_secs: u64,
    pub state: DoctorState,             // complete | partial | cancelled | failed
    pub tools: Vec<ToolReport>,
    pub files: Vec<FileReport>,
    pub diagnostics: Vec<DoctorDiagnostic>,
    pub limits: DoctorLimits,
    pub unknowns: Vec<DoctorUnknown>,
}

pub struct ToolReport {
    pub id: ToolId,
    pub availability: ToolAvailability,
    pub run: ToolRunState,
    pub command: Option<String>,        // display only, never execution input
    pub elapsed_ms: u64,
}

pub struct DoctorDiagnostic {
    pub tool: ToolId,
    pub code: String,                   // W04, dead-code, etc.
    pub severity: Severity,             // error | warning | info
    pub message: String,
    pub file: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    pub fixable: bool,                  // false in M9 for statix/deadnix
}

pub struct DoctorUnknown {
    pub code: DoctorUnknownCode,        // stable machine code
    pub tool: Option<ToolId>,
    pub detail: String,
}
```

`DoctorState` is `Complete`, `Partial`, `Cancelled`, `Failed`; the GUI also has a
pre-run `NoConfigRoot`/`ToolsAbsent` view state. `Partial` means at least one
tool/file produced evidence and at least one requested tool/file did not; it is
never rendered as a clean result. A budget-stopped run is `Partial`, with every
unrun file/tool pair recorded as `Skipped { code: "budget_exhausted" }`; this is
not a clean result.

All fields are serialized with stable names and stable string codes. The report
carries `format_version` independently of `STATE_VERSION`. Unknowns are
first-class; a tool failure is never represented by an empty diagnostics list.

### 3.1 Reusing existing diagnosis

`nhs_core::classify::Diagnosis` stays what it is: one build failure with
`ErrorKind`, summary, static hint and a string location. It is not reused for
lint findings because:

- Doctor needs structured `file/line/column/end` and tool/code fields;
- one run can produce many diagnostics, not one `Diagnosis`;
- a lint warning is not a failed build.

Doctor does reuse the same principles: original text is evidence, unknown shapes
stay unknown, and a static hint is not invented. Build validation continues to
call `classify::diagnose`; M9 does not add a parallel build classifier.

## 4. Process model

### 4.1 Allowlist additions

`Program` is the closed process allowlist. M9 adds exactly three runnable
variants:

```rust
pub enum Program {
    Nix,
    HomeManager,
    Nixfmt,
    Statix,
    Deadnix,
}
```

`Program::ALL` becomes five entries. `from_name` is updated in the same change.
`the_allowlist_is_closed`, the source scan and the forbidden-name tests must
assert the new closed set; no path, shell or arbitrary string constructor is
added. This expansion is a separately reviewed slice, not an incidental GUI
change.

`nixd` and `nil` are **not** added to `Program` in M9. They are inventory-only:
`EnvView::find_on_path` supplies `Found { version: Unknown }` or `Absent`, and
no child process is created. Adding either enum variant with no process would
widen the closed allowlist without a verified invocation, so that is explicitly
out of scope.

### 4.2 `CommandSpec` stdin support

Today `RealRunner` always sets `stdin(Stdio::null())`. `nixfmt` and statix
`--stdin` require input. Add:

```rust
pub struct CommandSpec {
    // existing fields...
    pub stdin: Option<Vec<u8>>,
}
```

- default `None` (current behavior);
- `RealRunner` uses `Stdio::piped()` only when `Some`; a writer thread writes
  and closes stdin so the child cannot deadlock on a full stdin pipe;
- a write failure becomes `RunError::Stdin { program, source }`;
- the child is still in its own process group, timeout/cancel/SIGTERM/SIGKILL
  behavior is unchanged;
- no shell, no `sh -c`, no interpolated command string.

This is the only process-layer change M9 needs. No environment override, no
`nix` option injection, no new store/root access.

### 4.3 Exact command shapes

All commands are passed as separate arguments; `cwd` is the resolved
configuration root; stdout/stderr are captured with a bound. `display()` is for
the UI only.

| Tool | Arguments (no shell) | stdin | Notes |
| --- | --- | --- | --- |
| `nixfmt` | none | current file bytes | Reads stdin, writes formatted body to stdout. No path argument ever. |
| `statix` | `check --stdin --config <resolved root> --format errfmt` | one file body | Baseline verified format. `--config <resolved root>` is always present; a user `statix.toml` at that root is honored read-only. One file per invocation. |
| `statix` (optional JSON slice) | `check --stdin --config <resolved root> --format json` | one file body | Attempt only after capability handling; fallback to errfmt on a clear “json not built” failure; parse pretty-printed JSON. |
| `deadnix` | `--output-format json <absolute file path>` | null | No `--edit`, no `--fail`. One file per invocation to keep attribution and bounds simple. |
| `nixd` | — | — | **No process.** PATH-only inventory; never a server. |
| `nil` | — | — | **No process.** PATH-only inventory; never a server. |

`nixfmt` must not receive the file path because its file form writes in place.
`statix fix` and `deadnix -e/--edit` are never constructed by any code path.

### 4.3.1 Statix stdin identity and line mapping

`statix --stdin` analyzes `ReadOnlyVfs::singleton("<stdin>", ...)`, so both
errfmt and JSON report `file = <stdin>`. M9 must remap that placeholder to the
absolute path of the file whose bytes were written to that invocation; `<stdin>`
must never reach the report or the GUI.

The statix stdin reader joins input lines and loses the final trailing newline;
the analyzed text is still source-relative for line/column mapping. The adapter
writes the exact file bytes, records the original byte length and trailing-newline
presence, and the parser treats the stdin text as the same file for all
locations. A fixture must prove that a diagnostic parsed from
`<stdin>>line:col:...` or `"file":"<stdin>"` is rendered with the real absolute
path and unchanged line/column.

`statix check --config <resolved root>` is explicit, not conditional. A
`statix.toml` in the configuration root is honored read-only; M9 does not ignore
it silently and does not write it. A test asserts the exact argv contains that
`--config` value.

### 4.4 Limits, working directory and cancellation

- File inventory: only regular `.nix` files at or below the resolved user
  configuration root. Skip `.git`, `.direnv`, `result`, `node_modules`, `target`
  and symlinks that resolve outside the root. Bound to 128 *candidate .nix
  paths* (including skipped, oversized and unreadable ones), 2 MiB per file,
  16 MiB total. Once the candidate bound is reached, the walk stops and emits
  one aggregate `file_limit` unknown for the unscanned tail; the report keeps
  at most `max_files` file reports (+ O(1)), never one entry per tail file.
- One run per file per tool; the report records skipped files with a stable
  reason instead of silently dropping them.
- `cwd`: canonical user configuration root. For `statix`, `--config <resolved root>`
  is always passed explicitly; a user `statix.toml` at that root is honored
  read-only. There is no conditional fallback to implicit discovery.
- `deadnix` receives an absolute path; it is invoked once per file so a
  directory recursion cannot escape the inventory.
- Timeouts: 10 s per file/tool invocation; 30 s total doctor wall-clock budget.
  These are defaults, not hard-coded in every caller; limits live in one
  `DoctorLimits`.
- Budget consequence: 128 files × 3 runnable tools = 384 possible invocations,
  which cannot fit a 30 s total budget in the worst case. When the total budget
  is exhausted, every remaining file/tool pair is recorded as
  `budget_exhausted`/`skipped`, the run state becomes `partial`, and the UI says
  the result is incomplete. It is never reported as clean or complete. The
  budget check happens before each spawn; an in-flight invocation may finish or
  be cancelled by the existing timeout.
- Output cap: 2 MiB per stream per invocation. `Outcome.truncated` is never
  parsed; it produces `output_truncated` and a partial report.
- Cancellation: one `CancelToken` shared by the run; timeout/cancel kill the
  process group. Reports from already completed files remain, state becomes
  `cancelled` and the UI says it is incomplete.
- Environment: inherited as today. M9 does not set `NIX_*`, does not change
  `HOME`, and does not add network access. `NO_COLOR` is not needed for structured
  JSON/errfmt; no environment field is added.

### 4.5 Exit-code mapping

| Tool | Exit | Meaning in M9 |
| --- | --- | --- |
| `statix` | 0 | clean |
| `statix` | 1 | findings; parse stdout; not a tool failure |
| `statix` | other | `tool_exit(code)`; if stdout is valid structured output it may still be retained as evidence, otherwise no diagnostics |
| `deadnix` | 0 | success; no findings is normal because M9 does not pass `--fail` |
| `deadnix` | 101 (JSON feature absent) | Upstream panics when `-o json` is used without `json-out`; map to `unsupported_output` with the tool row in error, never zero diagnostics. |
| `deadnix` | other | `tool_exit(code)`; no `--edit` occurred |
| `nixfmt` | 0 | formatted body is candidate evidence |
| `nixfmt` | other | `format_error`; stdout is not used as a candidate |
| version probes (nixfmt/statix/deadnix only) | 0 | parse version; failure sets `Unknown`, not `Absent`; nixd/nil are not probed |

Cancellation and timeout take precedence over exit status. A non-zero exit never
becomes “no issues” and never becomes a guessed diagnostic. In particular, the
deadnix JSON-feature panic is a tool error (`unsupported_output`), not an empty
findings list.

## 5. Availability and version policy

Availability is sampled once per Doctor run; there is no hidden permanent cache.

| State | Meaning | UI |
| --- | --- | --- |
| `Absent` | `EnvView::find_on_path` found no executable with the allowlisted name | Tool row with install guidance; run continues with remaining tools |
| `Found { version: Known(v) }` | executable found and version probe parsed (nixfmt/statix/deadnix) | tool row, version |
| `Found { version: Unknown }` | executable found; version flag/output not verified or failed; always the state for nixd/nil (PATH only) | tool row; `version_unknown` warning |
| `Found { version: Unsupported(detail) }` | version output exists but is not parseable/compatible | tool row; no claim that the tool is usable |
| `Unreadable { path, detail }` | execution/path resolution failed for a reason other than absence | explicit error, no guessed version |

M9 has **no verified minimum versions**. The design deliberately does not invent
one. Compatibility policy for M9.1:

- record the version when it can be parsed;
- if unknown, still attempt the tool because the structured-output parser is the
  real compatibility gate;
- a known-incompatible output shape becomes `unsupported_output`, not a guessed
  result;
- a future slice may add minimum versions after real-host/version evidence and
  must treat them as policy data, not as a hard GUI dependency.

If all five tools are absent, the report is still a valid `Complete` report with
`tools_absent`; the configuration itself is not reported as broken. The GUI
offers install/documentation guidance, never installs anything.

## 6. Doctor run/orchestration model

The adapter owns filesystem/process work; core owns report assembly and policy;
`nhs-app` owns run state, attempt IDs and stale-result rejection.

```mermaid
sequenceDiagram
    participant U as User
    participant A as nhs-app
    participant S as adapter Session
    participant C as nhs-core::doctor
    participant T as tool process

    U->>A: enter Doctor / Check now
    A->>S: Intent::RunDoctor { attempt, limits }
    S->>C: inventory + tool plan
    S->>T: bounded check/format/probe (no shell)
    T-->>S: stdout/stderr/exit/limits
    S->>C: parse observations
    C-->>S: DoctorReport (complete|partial|failed)
    S-->>A: Event::DoctorFinished { attempt, report }
    A->>A: accept only current attempt; else drop stale
    A-->>U: DoctorView
```

- A new run increments `doctor_attempt`; an older `DoctorFinished` is dropped.
- Layout/config-root changes invalidate the report and any format candidate.
- Root eligibility is checked before inventory: only `ClassicHome`/`FlakeHome`
  may start a run. `FlakeNixos` returns `system_root_not_supported` without
  inventory, tool processes or a report body.
- Cancel is a distinct `Intent::CancelDoctor`; it does not mark results as
  complete.
- Doctor is read-only in M9.1. No `nix`/`home-manager` process is added to the
  run.

## 7. Fix/format path

M9 splits read-only diagnosis from writing so the risky part can be reviewed
and tested separately. The reviewed format path is part of M9 acceptance; M9 is
not complete with preview-only formatting.

### M9.1 — read-only

- `nixfmt` output is shown as a **preview diff only**.
- `statix`/`deadnix` suggestions are presentation-only; no `fix`/`--edit`.
- No write path, no plan, no apply control.

### M9.5 — required reviewed `nixfmt` change

A format change is allowed only in the M9.5 slice, which is the final required
M9 slice, and only for editable user roots (`ClassicHome`/`FlakeHome`). A
system root never reaches this path.

1. The adapter re-reads the file and verifies it still matches the hash the
   Doctor report was generated from. A mismatch is `stale_candidate`; nothing is
   staged.
2. Run `nixfmt` again on those exact bytes through the bounded stdin process.
3. Core constructs a `FileChange` via `EditEngine::stage`, then a `Plan` via
   `EditEngine::plan`. The unified diff is shown to the user.
4. The candidate enters the existing validation gate (scratch copy + build
   validation) exactly like a package plan. If validation is unavailable for
   the layout, format apply is disabled with `validation_unavailable`; preview
   remains available.
5. Only explicit user confirmation calls `EditEngine::commit`. No tool writes
   the user file; no bypass path.
6. The app owns a dedicated `DoctorFix` state so a format plan cannot be
   confused with the package-selection plan; it still uses the one
   `EditEngine::commit` write path and records the same snapshot/backup.

M9.5 is required for M9 completion, not an optional extra. It may be delivered
last and gated on M9.1–M9.4, but M9 must not be declared done until it passes
stale-hash, Diff, validation, confirmation and no-tool-write tests. It must not
weaken the single write path. `statix` and `deadnix` do **not** get an apply path
in M9: their fixes are text suggestions only. `nixd`/`nil` never get a fix path.

## 8. GUI contract

### 8.1 State and navigation

- `Step::Doctor`; bridge accepts `{"kind":"doctor"}` and
  `{"kind":"step","step":"doctor"}`.
- `capabilities.doctor` is true only for `ClassicHome`/`FlakeHome` user
  configuration roots; it is false for `FlakeNixos` system roots and is
  independent of tool availability.
- A `FlakeNixos` discovery yields `state = "system_root_not_supported"`, a
  short “NixOS system diagnosis needs its own safety review” reason, zero
  diagnostics, zero processes and no report body. It is not a clean result.
- `STATE_VERSION` becomes `8`; `UiState.doctor: Option<DoctorView>` and `UiState.doctor_fix: Option<DoctorFixView>`.
- `DoctorView` fields: stable `state` code, `report` (or null), `attempt`,
  `has_root`, `format_available`, and `error`. The report carries `tools`,
  `diagnostics`, `files`, `limits` and `unknowns`; cancellation is represented
  by `state: "cancelled"`, not a separate field. Front end never computes
  findings.
- `DoctorFixView`: `state`, `attempt`, `file`, `reviewed`, `error`, `plan`
  (unified diff) and `validation`. Its states are `none`, `pending`, `ready`,
  `validating`, `validated`, `validation_failed`, `applying`, `applied`,
  `stale`, `failed` and `validation_unavailable`.
- Entering Doctor requests a run automatically; a `Check now` control re-runs;
  `Cancel` is enabled only while running. The run is bounded and read-only.

### 8.2 States

| Stable code | UI meaning |
| --- | --- |
| `no_config_root` | no user configuration root to scan; no tool is run; no fabricated result |
| `system_root_not_supported` | only a `FlakeNixos` system root was found; no file is read for Doctor, no tool runs, no diagnostics, not clean |
| `tools_absent` | no tool available; config is not called broken |
| `running` | bounded run in progress; cancel available |
| `complete` | all requested tools/files produced a usable result (including clean) |
| `partial` | some evidence exists, some tool/file failed/skipped |
| `cancelled` | user stopped the run; results are incomplete |
| `tool_error` | one or more tools failed; per-tool detail shown |
| `bad_output` | structured output was unreadable; no diagnostics invented |
| `unsupported_output` | tool built without the needed format support |
| `output_truncated` | output exceeded cap; no parse |
| `budget_exhausted` | total budget stopped the run; remaining file/tool pairs are skipped and the run is partial |
| `format_error` | nixfmt failed; no candidate |
| `validation_unavailable` | emitted by M9.5 when the format candidate cannot be validated |

A stale `DoctorFinished` is silently discarded by the attempt counter; there is
no `stale_result` GUI state in M9.1–M9.4. `validation_unavailable` belongs to
M9.5 and is emitted only by the format-fix state.

Per-tool `tool`/`run`/`version` rows are always present, even when absent or
failed. Diagnostics show tool, code, severity, message, file, line/column and
“presentation only” where no fix is offered.

### 8.3 Accessibility and i18n

- New i18n keys in both languages for navigation, states, tool rows, absence
  guidance, diagnostics headings, cancel/check-now, preview-only labels and
  format error.
- `check-doctor.js` covers: no root, system-root-unsupported, tools absent,
  running, complete, partial, cancel, tool error, bad JSON/unsupported output,
  stale-attempt dropping (no GUI state), no edit/apply controls in M9.1, and the
  M9.5 diff/confirm controls only when that slice is enabled.
- Contract test covers `STATE_VERSION` bump, `Step::Doctor`, `doctor` event
  parsing, capability and serialization.
- Real-desktop acceptance is separate; DOM/headless checks are not called
  real-machine acceptance.

## 9. Failure and degradation matrix

| Failure | Stable code | Behavior |
| --- | --- | --- |
| Tool not on PATH | `tool_absent` | Tool row absent; continue other tools; never fail the config |
| Version flag unsupported | `version_unknown` | Tool may still run; version shown unknown |
| Version output bad | `version_unsupported` | No compatibility claim; explicit unknown |
| `statix` JSON feature absent | `json_unavailable` | Baseline errfmt fallback; report which output was used |
| `deadnix` JSON feature absent (upstream panic, exit 101) | `unsupported_output` | Tool row in error; no diagnostics; never zero findings; no human-output guessing |
| Bad JSON / bad errfmt line | `bad_output` | No diagnostics from that output; partial; detail retained |
| Timeout | `timeout` | Tool row timed out; no parse; partial/cancelled |
| Non-zero exit | `tool_exit` | Exit code + retained stderr; no guessed diagnostics |
| File unreadable | `file_unreadable` | File skipped; partial; no file result invented |
| Output cap exceeded | `output_truncated` | No parse; explicit partial |
| Candidate/file limit | `file_limit` | Stop the inventory at `max_files` candidates; emit one aggregate unknown for the unscanned tail; run state is `partial`, never clean. |
| Total budget exhausted | `budget_exhausted` | Remaining file/tool pairs marked skipped; run is `partial`; completed evidence retained |
| User cancel | `cancelled` | Stop process group; current evidence kept; not complete |
| Formatting failure | `format_error` | No candidate; no write |
| File changed before format apply | `stale_candidate` | No plan/commit; ask user to re-run |
| Validation unavailable | `validation_unavailable` | Preview only; no apply |
| No config root | `no_config_root` | No process; no report |

A tool failure is never translated into “no issues”. A missing tool is never
translated into “your configuration is bad”.

## 10. Static, offline and no-write guarantees

- `statix` and `deadnix` are AST/static analyzers; M9 invokes only their check
  modes, never evaluation or network features. No output is fetched.
- `nixfmt` is run only as `stdin → stdout`; no file argument, so it cannot write
  in place.
- `statix fix` and `deadnix --edit` are not in any command constructor and are
  covered by a source-scan/negative test.
- All file reads are bounded to the configuration tree; explicit file inventory;
  symlinks resolving outside the root are skipped with a reason.
- No `nix`/`home-manager` process is added by M9; no eval, store write, GC,
  install, switch, rollback or privilege escalation.
- M9.1 has no write path at all. M9.5 writes only through `EditEngine`, after
  Diff, explicit confirmation and validation.

Testing evidence required for these guarantees (scripted `Runner`, no real tool
needed):
- argv assertions prove no shell and no file argument for `nixfmt`;
- a fake `statix`/`deadnix` records that `fix`/`--edit` are never passed;
- a fake tool writes a sentinel file; the test proves it is never asked to do so
  and that no user file changes;
- symlink-outside, oversized, unreadable and truncated cases produce explicit
  codes;
- cancellation kills the scripted process group and returns `cancelled`.

## 11. Slice plan and acceptance tests

| Slice | Deliverable | Acceptance |
| --- | --- | --- |
| M9.0 | This design/boundary review | User/CC approves scope, process additions, report codes; no production code |
| M9.1 | Core report model + process additions (`stdin`, three programs) + availability/version + bounded file inventory | Unit tests for the closed allowlist (Nix, Home Manager, nixfmt, statix, deadnix only), exact argv, stdin writer, no shell, file bounds, symlink refusal, all tools absent degrade, version unknown, nixd/nil no process; `cargo test -p nhs-core doctor` + proc tests pass |
| M9.2 | statix errfmt parser with `<stdin>` remap, deadnix JSON-lines parser, nixfmt preview; run state/aggregation | Scripted fixtures: clean, findings, exit 1 findings, `<stdin>` remap to real absolute path, bad output, timeout, cancel, truncation, unsupported/JSON-absent (deadnix panic), budget exhaustion, unreadable file; report state/partial/unknowns; no real tool required |
| M9.3 | App `Step::Doctor`, attempt/stale-result/cancel, root eligibility/capability; adapter `Session::doctor` | App tests: no root, FlakeNixos → `system_root_not_supported` with zero diagnostics/processes, stale attempt dropped, cancel, layout change invalidates; adapter bounded run test; contract test |
| M9.4 | Doctor GUI (read-only) + i18n + `check-doctor.js`; `STATE_VERSION=7` | Front-end check covers all stable states including `system_root_not_supported`; no edit/apply controls; contract passes; full gate |
| M9.5 (required, final slice) | nixfmt candidate → Diff → validation → confirm → `EditEngine::commit`, editable user roots only; `STATE_VERSION=8`, `DoctorFixView` | Stale-hash, Diff, validation, explicit confirmation, backup/snapshot and no-tool-write tests; negative tests for `statix fix`/`deadnix --edit`; system root never offers format apply; M9 is not complete before this passes |

Each slice must leave the app functional when every tool is absent. M9.1–M9.4
must not make a new write path; M9.5 is the only write slice and reuses the
existing one. M9.1–M9.4 may ship as read-only increments, but the **milestone
M9 is complete only after M9.5 passes**; preview-only formatting is not M9
acceptance.

Gate for every implementation slice:
`sh crates/nhs-gui/scripts/check-all.sh` plus the slice-specific tests above;
report what was inspected, what ran, and what remains unverified.

## 12. Explicit non-goals

- LSP client or `nixd`/`nil` protocol integration; no process or allowlist entry for either.
- Installing, downloading, pinning or updating any diagnostic tool.
- Network access, flake evaluation, package builds, store writes, GC, switch,
  rollback or privileged commands.
- Replacing `nix build` validation or its `Diagnosis`.
- Full Nixpkgs exploration or a new package source.
- Repository-wide formatting, editor replacement, in-editor diagnostics,
  watch mode or background scans.
- Applying `statix`/`deadnix` suggestions automatically.
- Treating absent tools as a configuration failure.

## 13. Risks, stop conditions and open questions

### Risks

1. **Process allowlist expansion.** Adding three new names (five entries total)
   increases the executable surface. Mitigation: closed enum, exact-name resolution, no shell, absolute
   path, process group, timeout/cancel, source scan and negative argv tests.
2. **Feature-gated JSON.** `statix` JSON needs `json`; `deadnix` JSON needs
   `json-out`. The verified errfmt/absence behavior is the fallback; no human
   output is parsed by guesswork.
3. **Unpinned upstream docs.** CLI assumptions must be covered by scripted argv
   and output tests; a runtime mismatch is `unsupported_output`, not a crash or
   a false clean result.
4. **`statix` config resolution.** M9 always passes `--config <resolved root>`;
   a user `statix.toml` at that root is honored read-only and is not edited. The
   exact argv test pins this choice; the tool's own discovery semantics remain
   outside NHS's control but are not left implicit.
5. **Tool execution from user `PATH`.** As with `nix`, the user controls the
   executable. M9 only guarantees the name/path contract and bounded run; it
   does not sandbox a malicious binary. This must be stated in the acceptance
   report. `nixd`/`nil` are PATH-inventoried only and are never executed.
6. **Formatting semantics.** Formatting changes are content changes and must not
   skip validation/confirmation; M9.5 is separate so M9.1 cannot accidentally
   write.
7. **NixOS system roots.** M9 does not scan them. A `FlakeNixos` discovery is
   `system_root_not_supported`: no Doctor file read, no process, no diagnostics
   and no clean result. NixOS system diagnosis remains Domain C and needs its
   own safety design before any implementation.
8. **Real host has no tools.** Degradation is the primary real-host acceptance;
   positive diagnostic parsing needs fixture/scripted outputs until a tool is
   intentionally installed by the user.

### Stop conditions (do not proceed; raise to user/CC)

- any need to install or fetch a tool, or to run `nix`/`home-manager` for
  diagnostics;
- any need for network, store writes, GC, switch, rollback or `sudo`;
- a tool invocation that requires a file-argument write mode (`nixfmt file`,
  `statix fix` without `--dry-run`, `deadnix -e`);
- output exceeds limits or cannot be parsed under the verified formats;
- adding a program not in the reviewed allowlist;
- adding a write path other than `EditEngine::commit`;
- GUI work that bypasses Diff/validation/confirmation.

### Open questions

1. Exact `nixfmt`, `nixd`, `nil` version flags/output and minimum versions
   (all unverified here).
2. Whether a future statix JSON capability probe should run once per Doctor
   session or once per file (current design: probe once, then errfmt baseline).
3. Whether the first GUI slice should auto-run on navigation or require
   `Check now`; auto-run is proposed with a cancel control.
4. Future verified version probes for `nixd`/`nil` remain a separate design;
   M9 intentionally has none and no allowlist entry.

Resolved boundary: Doctor is limited to `ClassicHome`/`FlakeHome` user roots.
`FlakeNixos`/system roots are explicitly `system_root_not_supported` in M9; a
future NixOS-root design is a prerequisite for changing this.

## 14. What was inspected for this design

- `docs/product-roadmap.md` §5 domain E, §7, §12 and §17–§18.
- `docs/architecture.md` component boundaries, write flow (§7), recovery and
  process constraints.
- `docs/implementation-plan.md` M4.2/M5.3 context.
- `crates/nhs-core/src/proc.rs` (`Program`, `CommandSpec`, `Runner`,
  `RealRunner`, stdin currently null, cancellation, output retention).
- `crates/nhs-core/src/classify.rs` (`ErrorKind`, `Diagnosis`, structured log
  handling).
- `crates/nhs-core/src/validation.rs` report/limits model and scratch-copy
  validation.
- `crates/nhs-core/src/edit/` (`Plan`, `FileChange`, `EditEngine::stage`,
  `plan`, `commit`, snapshot/backup semantics).
- `crates/nhs-app/src/lib.rs` (`Step`, intents/events, capability and stale
  result patterns) and `crates/nhs-gui/src/bridge.rs` (`STATE_VERSION`,
  capabilities, step/event JSON).
- M8 delivery style in `docs/m8-flake-foundation.md`.
- Upstream CLI READMEs/source for deadnix, statix and nixfmt (links in §2).

## 15. Unverified / not run

- No `nixfmt`, `statix`, `deadnix`, `nixd` or `nil` was installed, run or
  invoked against the real configuration; the host fact says they are absent.
- No real tool JSON/errfmt output was observed. Parsers are designs based on the
  cited upstream source, to be pinned with scripted fixtures in implementation.
- `nixd`/`nil` behavior, version flags and outputs are unverified.
- No GUI/desktop Doctor page exists; all state names are design contracts.
- No `nixflakes check` or full gate was run for this design-only change.
- Real-machine acceptance of degradation and of any future format-apply slice
  remains outstanding.

No production code was changed by this design.
