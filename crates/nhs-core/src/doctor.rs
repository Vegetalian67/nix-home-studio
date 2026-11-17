//! Read-only Nix Doctor: bounded file inventory, tool availability and
//! structured diagnostics.
//!
//! This module never writes. It reads only regular `.nix` files under the user
//! configuration root and invokes only the three runnable Doctor programs
//! through [`crate::proc`]. `nixd` and `nil` are inventory-only and are never
//! started.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::discovery::Layout;
use crate::edit::diff;
use crate::edit::hash::Sha256;
use crate::env::EnvView;
use crate::fs::FsView;
use crate::proc::Stream;
use crate::proc::{CancelToken, CommandSpec, Program, Runner};

pub const DOCTOR_FORMAT_VERSION: u32 = 1;

const SKIP_DIRS: [&str; 5] = [".git", ".direnv", "node_modules", "result", "target"];
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
const MAX_FILES: usize = 128;
const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
const TOTAL_BUDGET: Duration = Duration::from_secs(30);
const CAPTURE_BYTES: u64 = 2 * 1024 * 1024;

/// The five tools Doctor reports on. Only the first three are runnable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolId {
    Nixfmt,
    Statix,
    Deadnix,
    Nixd,
    Nil,
}

impl ToolId {
    pub const ALL: [Self; 5] = [
        Self::Nixfmt,
        Self::Statix,
        Self::Deadnix,
        Self::Nixd,
        Self::Nil,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nixfmt => "nixfmt",
            Self::Statix => "statix",
            Self::Deadnix => "deadnix",
            Self::Nixd => "nixd",
            Self::Nil => "nil",
        }
    }

    #[must_use]
    pub fn is_runnable(self) -> bool {
        matches!(self, Self::Nixfmt | Self::Statix | Self::Deadnix)
    }

    #[must_use]
    pub fn program(self) -> Option<Program> {
        match self {
            Self::Nixfmt => Some(Program::Nixfmt),
            Self::Statix => Some(Program::Statix),
            Self::Deadnix => Some(Program::Deadnix),
            Self::Nixd | Self::Nil => None,
        }
    }
}

/// Where the Doctor root boundary puts the detected layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoctorRoot {
    /// A user Home Manager configuration root that Doctor may read.
    User(PathBuf),
    /// A NixOS system root: M9 does not read it.
    SystemRootNotSupported,
    /// Profile-only or unknown layouts have no user configuration root.
    NoConfigRoot,
}

/// Resolve the root boundary from the detected layout without reading a file.
#[must_use]
pub fn root_for_layout(layout: &Layout) -> DoctorRoot {
    match layout {
        Layout::FlakeHome { root, .. } => DoctorRoot::User(root.clone()),
        Layout::ClassicHome { main_file } => {
            main_file.parent().map_or(DoctorRoot::NoConfigRoot, |root| {
                DoctorRoot::User(root.to_path_buf())
            })
        }
        Layout::FlakeNixos { .. } => DoctorRoot::SystemRootNotSupported,
        Layout::ProfileOnly { .. } | Layout::Unknown { .. } => DoctorRoot::NoConfigRoot,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionState {
    Known(String),
    Unknown,
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum ToolAvailability {
    Absent,
    Found {
        path: PathBuf,
        version: VersionState,
    },
    Unreadable {
        path: PathBuf,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum FileCheckState {
    /// The file was read and is eligible for tool runs. This is not a
    /// diagnosis result; M9.5 may add per-tool/preview state.
    Checked {
        bytes: u64,
    },
    Skipped {
        code: String,
        detail: String,
    },
    Unreadable {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileReport {
    pub path: PathBuf,
    pub state: FileCheckState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorDiagnostic {
    pub tool: ToolId,
    pub code: String,
    pub severity: Severity,
    pub message: String,
    pub file: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    pub fixable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorUnknown {
    pub code: String,
    pub tool: Option<ToolId>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatPreview {
    pub file: PathBuf,
    pub changed: bool,
    /// SHA-256 of the exact bytes this preview was produced from.
    pub expected_sha256: Sha256,
    /// Unified diff for the read-only preview; empty when unchanged.
    pub diff: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoctorState {
    Complete,
    Partial,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolReport {
    pub id: ToolId,
    pub availability: ToolAvailability,
    pub run: ToolRunState,
    pub command: Option<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorLimits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub per_tool_timeout_ms: u64,
    pub total_budget_ms: u64,
    pub max_capture_bytes: u64,
}

impl Default for DoctorLimits {
    fn default() -> Self {
        Self {
            max_files: MAX_FILES,
            max_file_bytes: MAX_FILE_BYTES,
            max_total_bytes: MAX_TOTAL_BYTES,
            per_tool_timeout_ms: u64::try_from(TOOL_TIMEOUT.as_millis()).unwrap_or(10_000),
            total_budget_ms: u64::try_from(TOTAL_BUDGET.as_millis()).unwrap_or(30_000),
            max_capture_bytes: CAPTURE_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub format_version: u32,
    pub root: PathBuf,
    pub generated_unix_secs: u64,
    pub state: DoctorState,
    pub tools: Vec<ToolReport>,
    pub files: Vec<FileReport>,
    pub diagnostics: Vec<DoctorDiagnostic>,
    pub previews: Vec<FormatPreview>,
    pub limits: DoctorLimits,
    pub unknowns: Vec<DoctorUnknown>,
}

impl DoctorReport {
    /// True when no runnable tool is available at all.
    #[must_use]
    pub fn all_runnable_absent(&self) -> bool {
        self.tools
            .iter()
            .filter(|tool| tool.id.is_runnable())
            .all(|tool| matches!(tool.availability, ToolAvailability::Absent))
    }
}

#[derive(Debug, Clone)]
struct FileInput {
    path: PathBuf,
    bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct Inventory {
    files: Vec<FileInput>,
    reports: Vec<FileReport>,
    unknowns: Vec<DoctorUnknown>,
    root_unreadable: bool,
    limit_hit: bool,
}

/// Run one bounded, read-only Doctor pass over a user configuration root.
///
/// The caller must have checked [`root_for_layout`]; this function performs no
/// write and no `nix`/`home-manager` invocation.
#[must_use]
#[allow(clippy::indexing_slicing)]
pub fn run(
    fs: &dyn FsView,
    env: &EnvView,
    runner: &dyn Runner,
    root: &Path,
    limits: &DoctorLimits,
    cancel: &CancelToken,
) -> DoctorReport {
    let root = fs.canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let generated_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut tools: Vec<ToolReport> = ToolId::ALL
        .into_iter()
        .map(|id| ToolReport {
            id,
            availability: availability(env, id),
            run: ToolRunState::NotRun,
            command: None,
            elapsed_ms: 0,
        })
        .collect();
    let mut inventory = inventory(fs, &root, limits);
    let mut diagnostics = Vec::new();
    let mut previews = Vec::new();
    let mut unknowns = std::mem::take(&mut inventory.unknowns);
    let mut state = DoctorState::Complete;
    let started = Instant::now();
    let mut budget_exhausted = false;
    let mut cancelled = false;
    let mut processed = std::collections::HashSet::new();

    for file in &inventory.files {
        if budget_exhausted || cancelled {
            break;
        }
        for id in [ToolId::Nixfmt, ToolId::Statix, ToolId::Deadnix] {
            let Some(program) = id.program() else {
                continue;
            };
            let Some(tool_index) = tools.iter().position(|tool| tool.id == id) else {
                continue;
            };
            if !runnable(&tools[tool_index].availability) {
                continue;
            }
            if cancel.is_cancelled() {
                cancelled = true;
                state = DoctorState::Cancelled;
                break;
            }
            if started.elapsed() >= Duration::from_millis(limits.total_budget_ms) {
                budget_exhausted = true;
                if let Some(report) = inventory
                    .reports
                    .iter_mut()
                    .find(|report| report.path == file.path)
                {
                    report.state = FileCheckState::Skipped {
                        code: "budget_exhausted".to_string(),
                        detail: "the total Doctor budget stopped this file".to_string(),
                    };
                }
                unknowns.push(DoctorUnknown {
                    code: "budget_exhausted".to_string(),
                    tool: Some(id),
                    detail: format!("{} was not run", file.path.display()),
                });
                break;
            }
            let spec = command(id, program, &root, file, limits);
            let tool_started = Instant::now();
            tools[tool_index].command = Some(spec.display());
            let mut sink = |_stream: Stream, _line: &str| {};
            let outcome = runner.run(&spec, cancel, &mut sink);
            tools[tool_index].elapsed_ms =
                u64::try_from(tool_started.elapsed().as_millis()).unwrap_or(u64::MAX);
            match outcome {
                Err(error) => {
                    tools[tool_index].run = ToolRunState::ToolError {
                        code: "tool_error".to_string(),
                        detail: error.to_string(),
                    };
                    state = DoctorState::Partial;
                    unknowns.push(DoctorUnknown {
                        code: "tool_error".to_string(),
                        tool: Some(id),
                        detail: error.to_string(),
                    });
                }
                Ok(outcome) => {
                    if outcome.cancelled {
                        cancelled = true;
                        tools[tool_index].run = ToolRunState::Cancelled;
                        state = DoctorState::Cancelled;
                        break;
                    }
                    if outcome.timed_out {
                        tools[tool_index].run = ToolRunState::TimedOut;
                        state = DoctorState::Partial;
                        unknowns.push(DoctorUnknown {
                            code: "timeout".to_string(),
                            tool: Some(id),
                            detail: "the tool exceeded its time limit".to_string(),
                        });
                        continue;
                    }
                    if outcome.truncated {
                        tools[tool_index].run = ToolRunState::UnsupportedOutput {
                            detail: "output exceeded the capture limit".to_string(),
                        };
                        state = DoctorState::Partial;
                        unknowns.push(DoctorUnknown {
                            code: "output_truncated".to_string(),
                            tool: Some(id),
                            detail: "no diagnostics were parsed from truncated output".to_string(),
                        });
                        continue;
                    }
                    let parsed = match id {
                        ToolId::Nixfmt => parse_nixfmt(file, &outcome),
                        ToolId::Statix => parse_statix(file, &outcome),
                        ToolId::Deadnix => parse_deadnix(file, &outcome),
                        ToolId::Nixd | ToolId::Nil => unreachable!(),
                    };
                    match parsed {
                        ParseResult::Clean => {
                            if tools[tool_index].run == ToolRunState::NotRun {
                                tools[tool_index].run = ToolRunState::Clean;
                            }
                        }
                        ParseResult::Findings(found) => {
                            if found.is_empty() {
                                if tools[tool_index].run == ToolRunState::NotRun {
                                    tools[tool_index].run = ToolRunState::Clean;
                                }
                            } else {
                                tools[tool_index].run = ToolRunState::Findings;
                                diagnostics.extend(found);
                            }
                        }
                        ParseResult::Preview(preview) => {
                            tools[tool_index].run = ToolRunState::Clean;
                            previews.push(preview);
                        }
                        ParseResult::Error(code, detail) => {
                            tools[tool_index].run = ToolRunState::ToolError {
                                code: code.clone(),
                                detail: detail.clone(),
                            };
                            state = DoctorState::Partial;
                            unknowns.push(DoctorUnknown {
                                code,
                                tool: Some(id),
                                detail,
                            });
                        }
                        ParseResult::Unsupported(detail) => {
                            tools[tool_index].run = ToolRunState::UnsupportedOutput {
                                detail: detail.clone(),
                            };
                            state = DoctorState::Partial;
                            unknowns.push(DoctorUnknown {
                                code: "unsupported_output".to_string(),
                                tool: Some(id),
                                detail,
                            });
                        }
                    }
                }
            }
        }
        if !cancelled && !budget_exhausted {
            processed.insert(file.path.clone());
        }
    }
    if budget_exhausted {
        state = DoctorState::Partial;
    }
    if inventory.root_unreadable {
        state = DoctorState::Failed;
    } else if !matches!(state, DoctorState::Cancelled)
        && (inventory.limit_hit
            || inventory.reports.iter().any(|report| {
                matches!(
                    report.state,
                    FileCheckState::Skipped { .. } | FileCheckState::Unreadable { .. }
                )
            }))
    {
        state = DoctorState::Partial;
    }
    // Any file that exists but was not reached after a budget stop or cancel is
    // explicitly skipped, never silently omitted. Completed files keep their
    // checked state and their diagnostics.
    if budget_exhausted || cancelled {
        let code = if cancelled {
            "cancelled"
        } else {
            "budget_exhausted"
        };
        let detail = if cancelled {
            "the run was cancelled before this file completed"
        } else {
            "the total Doctor budget stopped this file"
        };
        for report in &mut inventory.reports {
            if !processed.contains(&report.path)
                && matches!(report.state, FileCheckState::Checked { .. })
            {
                report.state = FileCheckState::Skipped {
                    code: code.to_string(),
                    detail: detail.to_string(),
                };
            }
        }
    }
    let runnable_all_absent = tools
        .iter()
        .filter(|tool| tool.id.is_runnable())
        .all(|tool| matches!(tool.availability, ToolAvailability::Absent));
    if !runnable_all_absent
        && tools
            .iter()
            .filter(|tool| tool.id.is_runnable())
            .any(|tool| matches!(tool.availability, ToolAvailability::Absent))
    {
        state = match state {
            DoctorState::Cancelled | DoctorState::Failed => state,
            _ => DoctorState::Partial,
        };
    }
    DoctorReport {
        format_version: DOCTOR_FORMAT_VERSION,
        root,
        generated_unix_secs,
        state,
        tools,
        files: inventory.reports,
        diagnostics,
        previews,
        limits: limits.clone(),
        unknowns,
    }
}

fn runnable(availability: &ToolAvailability) -> bool {
    matches!(
        availability,
        ToolAvailability::Found { .. } | ToolAvailability::Unreadable { .. }
    )
}

fn availability(env: &EnvView, id: ToolId) -> ToolAvailability {
    let Some(path) = env.find_on_path(id.name()) else {
        return ToolAvailability::Absent;
    };
    // M9 deliberately does not probe versions: nixfmt's flag is unverified and
    // nixd/nil must never be executed. A found executable is `Unknown` until a
    // separately reviewed probe exists.
    ToolAvailability::Found {
        path,
        version: VersionState::Unknown,
    }
}

fn command(
    id: ToolId,
    program: Program,
    root: &Path,
    file: &FileInput,
    limits: &DoctorLimits,
) -> CommandSpec {
    let timeout = Duration::from_millis(limits.per_tool_timeout_ms);
    let mut spec = CommandSpec::new(program, root)
        .with_timeout(timeout)
        .with_max_capture(limits.max_capture_bytes);
    match id {
        ToolId::Nixfmt => {
            spec = spec.with_stdin(file.bytes.clone());
        }
        ToolId::Statix => {
            spec = spec
                .args([
                    OsString::from("check"),
                    OsString::from("--stdin"),
                    OsString::from("--config"),
                    root.as_os_str().to_os_string(),
                    OsString::from("--format"),
                    OsString::from("errfmt"),
                ])
                .with_stdin(file.bytes.clone());
        }
        ToolId::Deadnix => {
            spec = spec.args([
                OsString::from("--output-format"),
                OsString::from("json"),
                file.path.as_os_str().to_os_string(),
            ]);
        }
        ToolId::Nixd | ToolId::Nil => {}
    }
    spec
}

enum ParseResult {
    Clean,
    Findings(Vec<DoctorDiagnostic>),
    Preview(FormatPreview),
    Error(String, String),
    Unsupported(String),
}

fn parse_nixfmt(file: &FileInput, outcome: &crate::proc::Outcome) -> ParseResult {
    if !outcome.status.success() {
        return ParseResult::Error(
            "format_error".to_string(),
            first_nonempty(&outcome.stderr).unwrap_or_else(|| "nixfmt failed".to_string()),
        );
    }
    let formatted = outcome.stdout.clone();
    let Ok(old) = std::str::from_utf8(&file.bytes) else {
        return ParseResult::Unsupported("the file is not valid UTF-8".to_string());
    };
    let changed = formatted != old;
    ParseResult::Preview(FormatPreview {
        file: file.path.clone(),
        changed,
        expected_sha256: Sha256::of_bytes(&file.bytes),
        diff: if changed {
            diff::unified(old, &formatted, &file.path.to_string_lossy())
        } else {
            String::new()
        },
    })
}

fn parse_statix(file: &FileInput, outcome: &crate::proc::Outcome) -> ParseResult {
    if !outcome.status.success() && outcome.status.code() != Some(1) {
        return ParseResult::Error(
            "tool_error".to_string(),
            first_nonempty(&outcome.stderr)
                .unwrap_or_else(|| format!("statix exited with {:?}", outcome.status.code())),
        );
    }
    let mut diagnostics = Vec::new();
    for line in outcome.stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match parse_statix_line(line, file) {
            Ok(diagnostic) => diagnostics.push(diagnostic),
            Err(detail) => return ParseResult::Error("bad_output".to_string(), detail),
        }
    }
    if diagnostics.is_empty() && outcome.status.code() == Some(1) {
        return ParseResult::Error(
            "bad_output".to_string(),
            "statix exited 1 without parseable diagnostics".to_string(),
        );
    }
    ParseResult::Findings(diagnostics)
}

fn parse_statix_line(line: &str, file: &FileInput) -> Result<DoctorDiagnostic, String> {
    // file>line:column:W|E|I:code:message
    let (reported_file, rest) = if let Some(rest) = line.strip_prefix("<stdin>>") {
        ("<stdin>", rest)
    } else {
        line.split_once('>')
            .ok_or_else(|| format!("statix line has no file separator: {line}"))?
    };
    let mut parts = rest.splitn(4, ':');
    let line_no = parts
        .next()
        .ok_or_else(|| "statix line has no line".to_string())?;
    let column = parts
        .next()
        .ok_or_else(|| "statix line has no column".to_string())?;
    let severity = parts
        .next()
        .ok_or_else(|| "statix line has no severity".to_string())?;
    let code_message = parts
        .next()
        .ok_or_else(|| "statix line has no code/message".to_string())?;
    let (code, message) = code_message
        .split_once(':')
        .ok_or_else(|| "statix line has no code/message separator".to_string())?;
    let line_no = line_no
        .parse::<u32>()
        .map_err(|_| "statix line is not a number".to_string())?;
    let column = column
        .parse::<u32>()
        .map_err(|_| "statix column is not a number".to_string())?;
    let severity = match severity {
        "W" => Severity::Warning,
        "E" => Severity::Error,
        "I" => Severity::Info,
        other => return Err(format!("unknown statix severity {other:?}")),
    };
    Ok(DoctorDiagnostic {
        tool: ToolId::Statix,
        code: code.to_string(),
        severity,
        message: message.to_string(),
        file: if reported_file == "<stdin>" {
            file.path.clone()
        } else {
            PathBuf::from(reported_file)
        },
        line: Some(line_no),
        column: Some(column),
        end_line: None,
        end_column: None,
        fixable: false,
    })
}

fn parse_deadnix(file: &FileInput, outcome: &crate::proc::Outcome) -> ParseResult {
    if outcome.status.code() == Some(101) {
        return ParseResult::Unsupported(
            "deadnix was built without JSON output support".to_string(),
        );
    }
    if !outcome.status.success() {
        return ParseResult::Error(
            "tool_error".to_string(),
            first_nonempty(&outcome.stderr)
                .unwrap_or_else(|| format!("deadnix exited with {:?}", outcome.status.code())),
        );
    }
    let mut diagnostics = Vec::new();
    for line in outcome.stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => {
                return ParseResult::Error(
                    "bad_output".to_string(),
                    "deadnix emitted invalid JSON".to_string(),
                )
            }
        };
        let reported_file = value
            .get("file")
            .and_then(serde_json::Value::as_str)
            .map_or_else(|| file.path.clone(), PathBuf::from);
        let Some(results) = value.get("results").and_then(serde_json::Value::as_array) else {
            return ParseResult::Error(
                "bad_output".to_string(),
                "deadnix JSON has no results array".to_string(),
            );
        };
        for result in results {
            let message = result
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unused declaration");
            let line = result
                .get("line")
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok());
            let column = result
                .get("column")
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok());
            let has_location = line.is_some() && column.is_some();
            diagnostics.push(DoctorDiagnostic {
                tool: ToolId::Deadnix,
                code: if has_location {
                    "dead-code".to_string()
                } else {
                    "deadnix_file_error".to_string()
                },
                severity: if has_location {
                    Severity::Warning
                } else {
                    Severity::Error
                },
                message: message.to_string(),
                file: reported_file.clone(),
                line,
                column,
                end_line: None,
                end_column: result
                    .get("endColumn")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                fixable: false,
            });
        }
    }
    if diagnostics.is_empty() {
        ParseResult::Clean
    } else {
        ParseResult::Findings(diagnostics)
    }
}

fn first_nonempty(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn inventory(fs: &dyn FsView, root: &Path, limits: &DoctorLimits) -> Inventory {
    let mut out = Inventory::default();
    let canonical_root = fs.canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut queue = VecDeque::from([canonical_root.clone()]);
    let mut total_bytes = 0_u64;
    let mut candidates = 0_usize;
    'walk: while let Some(dir) = queue.pop_front() {
        let entries = match fs.read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                if dir == canonical_root {
                    out.root_unreadable = true;
                }
                out.unknowns.push(DoctorUnknown {
                    code: "file_unreadable".to_string(),
                    tool: None,
                    detail: format!("{}: {error}", dir.display()),
                });
                continue;
            }
        };
        for path in entries {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let is_symlink = fs.is_symlink(&path);
            if fs.is_dir(&path) {
                if is_symlink {
                    if out.reports.len() >= limits.max_files {
                        note_file_limit(&mut out, limits.max_files);
                        break 'walk;
                    }
                    let resolved = fs.canonicalize(&path).unwrap_or_else(|_| path.clone());
                    let outside = !resolved.starts_with(&canonical_root);
                    let code = if outside {
                        "symlink_outside"
                    } else {
                        "symlink_dir_skipped"
                    };
                    let detail = if outside {
                        "the symlink directory resolves outside the configuration root"
                    } else {
                        "symlinked directories are not traversed"
                    };
                    out.reports.push(FileReport {
                        path,
                        state: FileCheckState::Skipped {
                            code: code.to_string(),
                            detail: detail.to_string(),
                        },
                    });
                    out.unknowns.push(DoctorUnknown {
                        code: code.to_string(),
                        tool: None,
                        detail: detail.to_string(),
                    });
                    continue;
                }
                if SKIP_DIRS.contains(&name) {
                    continue;
                }
                queue.push_back(path);
                continue;
            }
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("nix"))
            {
                continue;
            }
            // Every `.nix` candidate counts, including skipped, oversized and
            // unreadable ones. Once the bound is reached, one aggregate unknown
            // stands for the whole unscanned tail.
            if candidates >= limits.max_files {
                note_file_limit(&mut out, limits.max_files);
                break 'walk;
            }
            candidates = candidates.saturating_add(1);
            if out.reports.len() >= limits.max_files {
                note_file_limit(&mut out, limits.max_files);
                break 'walk;
            }
            if is_symlink {
                let resolved = fs.canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !resolved.starts_with(&canonical_root) {
                    out.reports.push(FileReport {
                        path,
                        state: FileCheckState::Skipped {
                            code: "symlink_outside".to_string(),
                            detail: "the symlink resolves outside the configuration root"
                                .to_string(),
                        },
                    });
                    out.unknowns.push(DoctorUnknown {
                        code: "symlink_outside".to_string(),
                        tool: None,
                        detail: "a .nix symlink resolves outside the configuration root"
                            .to_string(),
                    });
                    continue;
                }
            }
            let metadata = match fs.metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    out.reports.push(FileReport {
                        path: path.clone(),
                        state: FileCheckState::Unreadable {
                            detail: error.to_string(),
                        },
                    });
                    out.unknowns.push(DoctorUnknown {
                        code: "file_unreadable".to_string(),
                        tool: None,
                        detail: format!("{}: {error}", path.display()),
                    });
                    continue;
                }
            };
            if !metadata.is_file {
                continue;
            }
            if metadata.len > limits.max_file_bytes {
                out.reports.push(FileReport {
                    path: path.clone(),
                    state: FileCheckState::Skipped {
                        code: "file_too_large".to_string(),
                        detail: format!("the file is {} bytes", metadata.len),
                    },
                });
                out.unknowns.push(DoctorUnknown {
                    code: "file_too_large".to_string(),
                    tool: None,
                    detail: format!("{} is {} bytes", path.display(), metadata.len),
                });
                continue;
            }
            total_bytes = total_bytes.saturating_add(metadata.len);
            if total_bytes > limits.max_total_bytes {
                out.reports.push(FileReport {
                    path,
                    state: FileCheckState::Skipped {
                        code: "total_limit".to_string(),
                        detail: "the total byte limit was reached".to_string(),
                    },
                });
                out.unknowns.push(DoctorUnknown {
                    code: "total_limit".to_string(),
                    tool: None,
                    detail: "the total byte limit was reached".to_string(),
                });
                continue;
            }
            match fs.read_bytes(&path) {
                Ok(bytes) => {
                    if std::str::from_utf8(&bytes).is_err() {
                        out.reports.push(FileReport {
                            path,
                            state: FileCheckState::Unreadable {
                                detail: "the file is not valid UTF-8".to_string(),
                            },
                        });
                        continue;
                    }
                    out.reports.push(FileReport {
                        path: path.clone(),
                        state: FileCheckState::Checked {
                            bytes: metadata.len,
                        },
                    });
                    out.files.push(FileInput { path, bytes });
                }
                Err(error) => {
                    out.reports.push(FileReport {
                        path: path.clone(),
                        state: FileCheckState::Unreadable {
                            detail: error.to_string(),
                        },
                    });
                    out.unknowns.push(DoctorUnknown {
                        code: "file_unreadable".to_string(),
                        tool: None,
                        detail: error.to_string(),
                    });
                }
            }
        }
    }
    out
}

fn note_file_limit(out: &mut Inventory, max_files: usize) {
    if out.limit_hit {
        return;
    }
    out.limit_hit = true;
    out.unknowns.push(DoctorUnknown {
        code: "file_limit".to_string(),
        tool: None,
        detail: format!(
            "the inventory stopped after {max_files} candidate entries; the tail was not scanned"
        ),
    });
}

impl From<io::Error> for DoctorUnknown {
    fn from(error: io::Error) -> Self {
        Self {
            code: "file_unreadable".to_string(),
            tool: None,
            detail: error.to_string(),
        }
    }
}
