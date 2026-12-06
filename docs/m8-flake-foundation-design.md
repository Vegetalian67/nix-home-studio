# M8 — Flake Foundation design and boundary review

Status: **L2 READ-ONLY VERIFIED 2026-11-17**; see `docs/m8-flake-foundation.md`
Date: 2026-11-17
Inputs: `docs/product-roadmap.md` §11, `docs/architecture.md`, current
`discovery.rs`, `proc.rs`, bridge/app/GUI flow, and the M7 closeout evidence.

This document resolves D8.1–D8.4 and defines the smallest static-only model that
M9–M12 can reuse. It deliberately does **not** add evaluation, network access,
processes, or a write path.

## 1. Decisions D8.1–D8.4

### D8.1 — Data acquisition: static files only

M8 reads two files as bytes:

- `<root>/flake.nix`
- `<root>/flake.lock`

No other data source is used. In particular M8 does **not** call:

- `nix flake metadata`, `nix flake show`, `nix eval`, `nix build`, or any other
  Nix subcommand;
- a registry or GitHub API;
- the network;
- the Nix store for evaluation.

Reading files is not evaluation. A fact is reported as **static** only when it
comes from the text/AST of `flake.nix` or the JSON of `flake.lock`.

“Not statically determinable” means at least:

- a value produced by a function call (`import`, `callPackage`, `mapAttrs`,
  `builtins.*`) rather than a literal;
- a dynamically constructed attribute name (`${...}`, `"${...}"`, `//`, `or`);
- an output whose shape depends on evaluating `nixpkgs` or a Home Manager
  library;
- a remote input whose content is not present in the lock file;
- a lock entry that cannot be matched to an input without evaluation;
- any `flake.lock` version/format this build does not understand.

Such facts are returned with `state: "unknown"` / `evaluated: false` plus a
stable reason code. They are never silently dropped and never guessed. “Not
found” means the parser did not find a supported static declaration; it does not
mean “does not exist on disk/evaluation”.

Any future evaluation/network/store call requires a separate review (D8.1
step 2) and is a stop condition for this design.

### D8.2 — Layering

| Layer | Owns |
| --- | --- |
| `nhs-core` | The `FlakeSnapshot`/`LockFact` model, stable enums/codes, static parsing policy and parser (`flake::parse`), unknown/partial classification, JSON shape/version |
| `nhs-adapter` | Reads only the two root files through `FsView` (size/symlink checks) and hands bytes to core; never parses into a second schema |
| `nhs-app` | A `FlakeState`/`FlakeView` derived from core reports/events; revision and stale-result rules; no GUI model |
| `nhs-gui` | Serialization of the core result to `UiState.flake` and rendering; no business decisions |
| GUI JS | Display only; no parsing, no Nix call, no update button |

The adapter must not define a second flake schema or parse Nix. Core is the only
authority for field names, reason codes, parser policy and JSON version. M9–M12
consume the core model.

### D8.3 — Read-only

M8 adds **no** write path. It never creates, modifies, renames or deletes
`flake.nix`, `flake.lock`, `home.nix`, `configuration.nix`, `hosts/`, the
profile, or any user file. It does not run `nix flake update`, `home-manager
switch`, rollback, GC, or any activation command.

The existing write path (EditEngine → diff → validation → review → apply) is not
extended. A read-only Flake page has no edit/update/refresh-via-Nix control.

### D8.4 — Honesty and provenance

Every fact carries provenance:

```rust
pub enum FactSource { Static, Host }

pub struct Provenance {
    pub source: FactSource,
    pub evaluated: bool,   // always false in M8, including host facts
}
```

Flake/lock facts use `source: "static"`. Host architecture/OS facts use
`source: "host"` and are never described as flake facts. Compatibility facts
carry both `host_provenance` and `flake_provenance`; the summary provenance
states that compatibility is a static/host comparison, not an evaluated flake
result.

The JSON shape always includes `source` and `evaluated: false`. Unknown facts
carry `state: "unknown"` plus a stable code from the fixed
`UnknownCode` set (fallback: `unknown` for genuinely new cases) and a human
reason. The UI shows a visible “Static, not evaluated” marker and never presents
static structure as evaluated outputs. A missing file/lock entry is reported as
`missing`/`unreadable`/`malformed`/`too_large` with the exact scope; it is not
reported as “does not exist” globally.

## 2. Core data model

Stable Rust names (draft v1; field names are the JSON contract):

```rust
pub const FLAKE_FORMAT_VERSION: u32 = 1;
pub const MAX_FLAKE_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactSource { Static, Host }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub source: FactSource,
    pub evaluated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileState {
    Found,
    Missing,
    Unreadable { code: String, detail: String },
    Malformed { code: String, line: Option<u32>, detail: String },
    Unsupported { code: String, detail: String },
    TooLarge { limit: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFact {
    pub path: PathBuf,
    pub state: FileState,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlakeSnapshot {
    pub format_version: u32,
    pub root: PathBuf,
    pub flake_nix: FileFact,
    pub flake_lock: LockFact,
    pub inputs: Vec<InputFact>,          // sorted by name for the stable UI
    pub outputs: OutputsFact,
    pub home_manager: Option<HomeManagerFact>,
    pub nixos: Option<NixosFact>,
    pub compatibility: CompatibilityFact,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockFact {
    pub path: PathBuf,
    pub state: FileState,
    pub version: Option<u32>,
    pub root_node: Option<String>,       // top-level lock "root" node id
    pub root_inputs: Vec<LockInputEdge>, // root node name -> node id/follows
    pub nodes: Vec<LockNode>,            // preserved in lock-file order
    pub unmatched_nodes: Vec<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockNode {
    pub id: String,
    pub original: Option<LockOriginal>,
    pub locked: Option<LockedRef>,
    pub inputs: Vec<LockInputEdge>,
    pub follows: Vec<FollowEdge>,
    pub state: FactState,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockInputEdge {
    pub name: String,
    pub node: Option<String>,       // node id when the edge is static
    pub follows: Option<String>,    // follows target path when present
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockOriginal {
    pub input_type: Option<String>, // github, git, path, tarball, indirect, flake, ...
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub rev: Option<String>,
    pub reference: Option<String>,
    pub url: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputRef {
    pub raw: String,
    pub input_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedRef {
    pub revision: Option<String>,
    pub nar_hash: Option<String>,
    pub last_modified: Option<u64>,
    pub locked_type: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub reference: Option<String>,
    pub url: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowEdge {
    pub input: String,
    pub target: String,
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactState {
    Found,
    Partial,
    Unknown,
    MissingLock,
    Unsupported,
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownCode {
    DynamicExpression,
    UnsupportedSyntax,
    MissingLockEntry,
    UnmatchedLockNode,
    LockCycle,
    UnsupportedLockVersion,
    TooLarge,
    Unreadable,
    Unknown,
}
impl UnknownCode {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::DynamicExpression => "dynamic_expression",
            Self::UnsupportedSyntax => "unsupported_syntax",
            Self::MissingLockEntry => "missing_lock_entry",
            Self::UnmatchedLockNode => "unmatched_lock_node",
            Self::LockCycle => "lock_cycle",
            Self::UnsupportedLockVersion => "unsupported_lock_version",
            Self::TooLarge => "too_large",
            Self::Unreadable => "unreadable",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownFact {
    pub code: UnknownCode,
    pub scope: String,
    pub detail: String,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFact {
    pub name: String,
    pub original: Option<InputRef>,
    pub locked: Option<LockedRef>,
    pub follows: Vec<FollowEdge>,
    pub kind: InputKind,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    Flake,
    Path,
    Git,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputsFact {
    pub attribute_names: Vec<OutputFact>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFact {
    pub name: String,
    pub state: FactState,
    pub detail: Option<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeManagerFact {
    pub attr: Option<String>,
    pub main_file: Option<PathBuf>,
    pub references_home_nix: Option<bool>,
    pub modules: Vec<PathBuf>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NixosFact {
    pub host: Option<String>,
    pub main_file: Option<PathBuf>,
    pub home_manager_module: Option<bool>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatibilityFact {
    pub host_arch: String,
    pub host_os: String,
    pub host_provenance: Provenance,      // source: Host
    pub declared_systems: Vec<String>,    // static strings only
    pub nixpkgs_revision: Option<String>,
    pub home_manager_revision: Option<String>,
    pub flake_provenance: Provenance,     // source: Static
    pub provenance: Provenance,           // summary: source Host, evaluated false
    pub state: FactState,
    pub unknowns: Vec<UnknownFact>,
}
```

### State and file mapping

`FactState` is exactly `Found | Partial | Unknown | MissingLock | Unsupported |
TooLarge`; it never contains `Static`, `Missing`, or arbitrary strings.
`FileState` is the file-read result; map it as follows:

| FileState | FactState / handling |
| --- | --- |
| `Found` | parser decides `Found`, `Partial`, `Unknown` or `Unsupported` |
| `Missing` | `flake.nix`: no flake facts; `flake.lock`: `MissingLock` for inputs |
| `Unreadable` | `Unknown` (code `unreadable`), no partial claims |
| `Malformed` | `Unsupported`/`Unknown` with the file and line |
| `Unsupported` | `Unsupported` with the stable reason |
| `TooLarge` | `TooLarge`; no content read into the model |

`InputKind` is exactly `Flake | Path | Git | Unknown`. `OutputFact.state` uses
the same `FactState`; a complete static literal is `Found`, a partly understood
set is `Partial`, and a dynamic/unknown value is `Unknown` (never `Static` or
`Missing`).

JSON is a versioned projection of these fields (`format_version: 1`), with
`source`/`evaluated` provenance on every fact and `unknowns` always present.
`Option` fields are `null` for “not statically available”, never silently
omitted. `LockFact.nodes` preserves lock-file order for the raw view; `inputs`
are sorted by name for stable UI. Host facts (`host_arch`, `host_os`) carry
`source: "host"`; lock/flake facts carry `source: "static"`. Missing and
malformed lock data is explicit, never a guessed schema.

### Read bounds and symlinks

The adapter refuses to read either root file above `MAX_FLAKE_FILE_BYTES`
(2 MiB) with `FileState::TooLarge`; core receives no partial buffer. A symlink
at the two exact paths is followed only when its target is within the detected
flake root; an external/remote target is `Unsupported`/`Unreadable`. No other
file is read for M8 facts, no import is followed, and no remote content is
fetched.

## 3. Static parser strategy and limits

The parser uses `rnix` for syntax and the existing `serde_json`/lock reader; it
does not implement a Nix evaluator.

Supported static forms:

- `inputs = { ... }` and `inputs.<name>.url`;
- `inputs.<name>.follows = "..."` and `inputs.<name>.inputs.<local>.follows`;
- `flake.lock` node `original`, `locked`, `inputs` and `follows` edges;
- `outputs = { ... }` and literal output attribute names;
- `flake-utils.lib.eachDefaultSystem` / `forAllSystems` wrappers: expose the
  wrapper name and the attribute set only when the wrapped literal set is
  statically visible; otherwise `Partial` with a reason;
- `homeConfigurations.<user> = ...`, including quoted user attributes;
- `home-manager.lib.homeManagerConfiguration`, `home-manager.lib.homeManagerModules`;
- `nixosConfigurations.<host> = ...` and static `home-manager` module references;
- literal `imports = [ ./home.nix ... ]` / `home.nix` string references;
- comments and ordinary strings are ignored for names; interpolated strings and
  dynamic attr names are unknown;
- path inputs are reported as path inputs, never fetched.

Fallbacks:

| Input shape | Result |
| --- | --- |
| literal attrset | static facts |
| attrset with `//` / `or` / function call | `Partial`; only literal parts exposed |
| `${...}` attr name or URL | `Unknown` with reason |
| `builtins.*`, `import`, `callPackage` for outputs | `Partial`/`Unknown`; not evaluated |
| `flake-utils` dynamic system list | wrapper name only; systems unknown unless literal |
| `flake.lock` missing | `FileState::Missing`, inputs `MissingLock`, no guess |
| malformed lock / unsupported version | `Malformed`/`Unsupported`; no partial input claims |
| lock has extra/unmatched nodes | report unmatched nodes; do not invent inputs |
| unreadable/non-UTF-8 file | `Unreadable` with path and code |
| syntax error | `Malformed` with rnix line if available |

### `flake.lock` v7 fields

The static lock reader exposes the following (unknown versions/fields become
`Unsupported`/`Unknown`, never a guessed schema):

- top-level `version`, `root`, `nodes`;
- `root` node id and the root node's input-name → node-id edges;
- each node's `inputs` edges, including `follows` targets;
- `original` and `locked` objects with `type` (`github`, `git`, `path`, `tarball`,
  `indirect`, `flake`, …), `rev`/`narHash`/`lastModified`, `owner`, `repo`, `path`,
  `ref`/`url` where present;
- unmatched nodes, missing node ids, cycles, and unknown lock versions as
  explicit `unmatched_nodes`/`UnknownFact` entries with stable codes.

Node order is preserved in `LockFact.nodes`; the input summary is sorted by name.
No lock entry is fetched, resolved or evaluated.

No parser path imports a remote flake, reads the store, or executes code.

## 4. GUI contract

A separate read-only **Flake** navigation step is approved, enabled only when
discovery finds a flake root. It is not an edit tab. Sections:

1. **Overview** — root, `flake.nix`/`flake.lock` presence and parse state,
   “Static, not evaluated” badge, last-read timestamp, explicit unknowns.
2. **Inputs** — name, original ref, locked revision, follows edges, kind,
   state; missing/malformed lock entries are labelled.
3. **Outputs** — statically visible attribute names, partial markers, unknown
   reasons; no “evaluated outputs” claim.
4. **Home Manager** — `homeConfigurations.<user>`, main file, whether `home.nix`
   is referenced, statically visible modules.
5. **NixOS** — `nixosConfigurations.<host>`, Home Manager module relation.
6. **Compatibility** — host arch/OS, declared systems, nixpkgs/HM revisions,
   unknowns; no compatibility pass/fail claim beyond static facts.

States:

- **Empty/unavailable**: no flake root; explain that M8 is not applicable.
- **Unreadable**: path + reason; no partial facts.
- **Malformed**: file/line + reason; no partial facts for that file.
- **Unsupported**: version/syntax reason; show what was safely understood only.
- **Static facts**: always show provenance and an “unknowns” panel.
- **Unknown fact**: show the stable code and reason, not an empty row that looks
  like a negative fact.

No edit, update, refresh-via-Nix, switch or rollback control exists. Navigation
is read-only. The page must not spawn a process.

## 5. Slices, tests and acceptance

### Slice 1 — Core model + file/lock facts
Files: new `crates/nhs-core/src/flake/model.rs`/`lock.rs` (names confirmed in
implementation), `nhs-core/src/lib.rs`, tests.
Tests: valid lock, missing lock, malformed JSON, unsupported lock version,
unreadable/non-UTF-8; no-process/no-write source scan.

### Slice 2 — Static flake.nix inputs/outputs
Files: `nhs-core/src/flake/parse.rs` (rnix), tests/fixtures.
Tests: `inputs = {}`, dotted `inputs.nixpkgs.url`, `follows`, path input,
literal outputs, `flake-utils.lib.eachDefaultSystem`, `forAllSystems`, dynamic
interpolation, comments/strings, syntax error.

### Slice 3 — Home Manager / NixOS entry facts
Files: parse module, tests.
Tests: classic flake-home, quoted `homeConfigurations."user"`, `home-manager.lib.homeManagerConfiguration`,
`home.nix` import/reference, modules list, NixOS `nixosConfigurations.<host>` with
HM module, ambiguous/unsupported shape.

### Slice 4 — Compatibility facts
Files: model/parse tests.
Tests: host arch/OS, literal systems, nixpkgs/HM locked revisions, missing
revision -> unknown; no version comparison beyond static equality/unknown.

### Slice 5 — Adapter + app/bridge
Files: `nhs-adapter/src/lib.rs`, `nhs-app/src/lib.rs`, `nhs-gui/src/bridge.rs`.
Tests: adapter reads only the two bounded root files and passes bytes to core;
read-only session event; `UiState.flake` JSON; stale-result revision; no process/
no write.
Versioning: `STATE_VERSION` moves 5 → 6 when `UiState.flake` is added; the JS
renderer defaults missing `state.flake` to the empty/unavailable state, and
contract tests cover both the new field and an older fixture shape.

### Slice 6 — GUI Flake page
Files: `app.js`, `i18n.js`, `check-flake.js`, `check-all.sh`, contract/DOM.
Tests: overview/inputs/outputs/HM/NixOS/compatibility, empty/unreadable/
malformed/unsupported/unknown, static badge and unknowns, lock node order
preserved vs sorted inputs, no edit/update controls, no process invocation
(source scan). Contract tests assert `STATE_VERSION = 6`, `UiState.flake`, and
the JS default for a fixture without `flake`.

Coverage matrix (minimum fixtures): classic flake-home, flake-utils multi-system,
NixOS flake with HM, missing `flake.lock`, malformed `flake.lock`, path input,
`follows`, unparseable/ambiguous flake.

Acceptance for M8: all fixtures produce static facts or explicit unknown
reasons; source scan proves no new process/write; full gate passes; real desktop
remains a separate check.

## 6. Open questions / stop conditions

Stop and request a separate review before:

- any evaluation (`nix eval`, `nix flake metadata/show`) or network/store access;
- any allowlist/process expansion;
- any write to a user file, including `flake.nix`/`flake.lock`;
- parsing a flake form that requires executing Nix or importing a remote file;
- adding a dependency (e.g. a new lock-schema crate) or changing the JSON version
  incompatibly.

Resolved decisions (CC, 2026-11-17):

1. Unknown codes are a fixed `UnknownCode` enum; `unknown` is the only fallback
   for genuinely new cases, and casing/spelling is stable for M9–M12.
2. A separate read-only **Flake** navigation step is approved, enabled only for a
   detected flake root.
3. `flake.lock` node order is preserved for the raw lock view; inputs are sorted
   by name for the stable UI.
4. M8 reports only static revision equality/unknown; version-relation analysis
   is deferred to M10. There is no pass/fail compatibility verdict.

Remaining open questions are only stop conditions (evaluation, network,
allowlist/process expansion, user-file writes, new schema versions). They require
a new review; they do not block this design.

**Design v2 was ready at this point; M8 production code was later implemented —
see `docs/m8-flake-foundation.md`.**
