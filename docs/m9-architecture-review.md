# M9 architecture review — read-only boundary, job lifecycle, error types

Status: **read-only review; no code changed**
Date: 2026-11-17
Scope: the three high-ROI concerns raised by the independent review, plus the
three M10 gates (ProfileV1, snapshot completeness, subprocess capture bound).
Method: source and test inspection only. No build was run for this review (the
root filesystem is at 99%), so every finding is static evidence, not a
demonstrated exploit.

Each claim is marked **confirmed**, **confirmed with scope limits**, or **not a
defect today**.

---

## 1. Read-only boundary is enforced by convention, not by the public API

**Verdict: confirmed.**

The closed `Program` enum limits *which binaries* can start, but not *what they
are asked to do*, and the write trait is public:

| Hole | Evidence |
| --- | --- |
| Arbitrary argv for any allowlisted program | `crates/nhs-core/src/proc.rs:108` — `CommandSpec` has `pub args`, `pub cwd`, `pub timeout`, `pub stdin`; `arg/args/with_*` are `pub` (`:154-201`) |
| The runner is public | `RealRunner` is `pub` (`proc.rs:321`); `proc` is a `pub mod` and `Runner` is re-exported (`lib.rs:70`), so any dependent crate can `nhs_core::proc::RealRunner::new(env).run(&spec, …)` |
| Activation is publicly constructible | `switch_command` is re-exported (`lib.rs:72`, `switch.rs:67`) and `Confirmation::grant()` is a public constructor with no tie to a UI action (`switch.rs:24-35`). The two-step type forces a convention (“show first”), not a capability check |
| Direct writes are public | `WriteFs` (`fs.rs:124`) exposes `write`, `write_new`, `rename`, `remove_file`, `remove_dir_all`; `impl WriteFs for RealFs` (`fs.rs:166`) is public, and `RealFs` is re-exported (`lib.rs:64`). `EditEngine` is the sanctioned wrapper, but nothing prevents `RealFs.write(path, bytes)` |

The safety gate that appears to protect this is narrower than the claim:

- `tests/safety.rs` scans `crates/nhs-core/src` only (`tests/support/mod.rs:357`
  `core_sources`).
- `check-all.sh:55-63` scans `crates/nhs-gui/src` for `fs::write`/`Command::new`.
  **`crates/nhs-adapter/src` and `crates/nhs-cli/src` are not scanned** for
  direct writes or process creation; they are trusted by convention.

Consequences: the adapter, the CLI, or any future crate (M10 profile export,
M11 migration, M12 lock/export) can start `home-manager switch`, `nix store
delete`, or any other argv combination of the five allowed binaries, and can
write any file, without touching `EditEngine`. The current code does not do
this, but the API does not make it impossible.

Recommended acceptance for Stage B1 (not implemented here): an ordinary
caller cannot construct a write or an activation through the public API —
useful constructors are crate-private, the write trait is not publicly
implementable/usable outside the commit path, and the `switch` command has no
public executable constructor. “No `switch` string in the source” is not the
acceptance test; “no public path constructs it” is.

---

## 2. Prepared / job lifecycle: real gaps in the adapter, currently covered by the app

**Verdict: confirmed with scope limits.**

| Claim | Evidence | Assessment |
| --- | --- | --- |
| `Prepared` has no revision | `crates/nhs-core/src/flow.rs:110-117`: layout, roots, state_dir, plan — no revision or selection identity | Confirmed. The adapter stores it verbatim (`crates/nhs-adapter/src/lib.rs:422-476`) and never records which app revision it came from |
| Adapter apply does not check parameters/slot | `Session::validate(revision, attempt)` (`lib.rs:517-544`) and `Session::apply(revision)` (`lib.rs:552-589`) only require that *some* plan is in the slot; `revision` is used for the event, not compared to the slot | Confirmed. The app's `PlanState`/`ReviewState`/`ApplyState` do check revision (`nhs-app/src/lib.rs:1157-1300`), so today the end-to-end gate holds; the adapter is a second layer that cannot refuse a mismatched call on its own |
| Shared cancel token + reset | One `CancelToken` per session (`lib.rs:41`, `reset_cancel` `:109`); `nhs-gui/src/service.rs` resets before every job (`:173,186,199,207,217,225`) | Confirmed as a design property. Today `dispatch` refuses any event while a job runs (`service.rs:127-130`), so a reset cannot hit an in-flight job; the flag can only be cleared between jobs. Per-job tokens are still the better invariant for future concurrent jobs (M10 export can be long-running) |
| DoctorFix already follows the stronger shape | `PreparedDoctorFix` binds `attempt`, layout, root, path, hash and plan (`lib.rs:44-51`); validate/apply filter by attempt (`:280-283`, `:324-327`) | Positive counter-example: the M9.5 path shows what the package path lacks |

The package-plan flow and the format flow have different identities — package
plans are revision-bound and reviewable as a set; format plans are
attempt/file/hash-bound. Sharing one state machine would blur that. The review
recommendation is therefore “shared invariants, not shared machine”:

1. every job has an id and its own cancel token;
2. validate/apply verify the id;
3. apply verifies the prepared revision/layout/plan against the request;
4. stale/cancelled/mismatched results have explicit states.

---

## 3. Domain errors cross layers as strings

**Verdict: confirmed.**

- The adapter constructs stable-looking codes as `String` in
  `Event::DoctorFixFailed { code, detail }` (`nhs-adapter/src/lib.rs:196-344`).
- The app maps them by literal string comparison
  (`nhs-app/src/lib.rs:1595-1596`: `"stale_candidate"`,
  `"validation_unavailable"`), and derives the Doctor status by matching
  `"format_error"`, `"bad_output"`, `"budget_exhausted"`,
  `"output_truncated"` (`:1780-1803`).
- Apply failures carry only `ApplyResult::Failed { message }`; validation
  failures carry `String` messages. Core owns real error enums
  (`EditError`, `ValidationError`), but the adapter flattens them before the
  app sees them.

The codes are currently consistent because one reviewer wrote both sides; the
risk is that a rename or a new producer compiles fine and silently changes the
GUI state. This is the weakest of the three today, but it is also the cheapest
to fix before M10/M11 add more error paths.

Recommended shape for Stage B3: a domain `OperationError { kind, revision/job/
path, detail, source }` produced by core/adapter and matched by enum, with
`kind` serialized only at the GUI boundary.

---

## 4. M10 gates that do not exist yet

### 4.1 ProfileV1 — absent, as expected

No `ProfileV1`, machine-profile or export type exists in `crates/` or `docs/`
(today's `Layout::ProfileOnly` is a Home Manager profile layout, not the M10
profile). `STATE_VERSION` is a GUI state counter (`crates/nhs-gui/src/bridge.rs`,
currently `8`), not a persisted format. **M10 must define its own versioned
format and must not reuse `STATE_VERSION`.** Nothing to fix now; a design gate.

### 4.2 Snapshot enumeration: failure is rendered as “none”

**Verdict: confirmed (two sites).**

| Site | Behaviour |
| --- | --- |
| `crates/nhs-adapter/src/lib.rs:783-804` (`snapshots()`) | `read_dir` error ⇒ `Vec::new()`; each `store.load(id).ok()` drops unreadable or wrong-version records. History cannot tell “no snapshots” from “the snapshot directory could not be read”. The doc comment already calls this an M6.1 integration gap |
| `crates/nhs-core/src/edit/snapshot.rs:163-193` (`last_applied()`) | `read_dir` error ⇒ `Ok(None)`; unreadable records are skipped. “No applied snapshot” and “cannot read snapshots” are the same answer |

Related, same pattern: `discovery::generation_links` returns an empty list on
`read_dir` failure (`crates/nhs-core/src/discovery.rs:508`), and
`toolchain::find_home_managers_in_store` returns empty on store read failure
(`crates/nhs-core/src/toolchain.rs:601`). Those are degradation paths, but an
empty list is not an honest “unknown”.

For M10 export/lock this must become three states (complete / partial /
unreadable), because a silently incomplete snapshot set would make an export
look reproducible when it is not.

### 4.3 Subprocess output retention is unbounded by default

**Verdict: confirmed.**

- `CommandSpec.max_capture_bytes: Option<u64>` defaults to `None`
  (`proc.rs:124-134, 140-150`); the doc comment states that retention is
  unbounded unless the caller sets a bound.
- Bounded today: Doctor (`doctor.rs:568`) and the full catalogue
  (`fullcatalog.rs:231`).
- Unbounded today: `validation::build_command` (`validation.rs:309+`), so a
  long `nix build`/`home-manager build` log is retained in full while also
  streamed to the log pane.

The GUI's log buffer is bounded, but the retained `Outcome` is not. A single
pathological build can hold a large string in memory. A default bound (large
enough for the classifier, plus an explicit “retain everything” opt-in) would
close this without changing behaviour for normal logs.

---

## 5. What this review does not establish

- No dynamic demonstration: no argv was run, no file was written, no build was
  performed. Findings are source-level.
- The GUI/Tauri process boundary limits what the webview can trigger; the
  read-only API risk is about *our own* future code and modules, not about an
  external attacker driving the webview.
- Feature regressions were not investigated; M9's tests were not rerun for this
  review (the last full gate was green at commit `677fa72`/`3b987a8`).

## 6. Suggested sequencing (not dispatched)

1. **Stage B1 — read-only boundary.** Narrow the public API first: private
   argv constructors, a crate-private runner, no public executable `switch`
   constructor, and a write capability that ordinary layers cannot hold.
   Acceptance is an API/compile test, not a string scan.
2. **Stage B2 — job invariants.** Bind the package `Prepared` to a revision and
   make adapter validate/apply refuse a mismatch; keep the two state machines
   separate; per-job cancel tokens only if concurrent jobs are introduced.
3. **Stage B3 — domain errors.** Introduce `OperationError` and remove
   cross-layer string matching, with the GUI serializing `kind` at the edge.
4. **Stage C — disk audit.** Read-only inventory of `/`, `/nix`, profiles,
   generations and GC roots; decide GC separately. No GC, `cargo clean` or cache
   deletion has been performed.
5. **Stage D — M10 design**, with ProfileV1, completeness semantics and
   lock/export safety as explicit gates.

Each stage should land as an independent, reviewable change with the full gate
green; combining B1–B3 in one push would make M9 regressions hard to attribute.
