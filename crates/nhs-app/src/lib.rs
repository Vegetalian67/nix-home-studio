//! The application layer: what the window knows, and what it is allowed to ask for.
//!
//! This crate is the whole of the GUI's *logic* and none of its drawing. It has no
//! toolkit, no filesystem, no processes and no shell: an adapter turns user input
//! into [`Event`]s, calls this state machine, and performs the [`Intent`]s it gets
//! back by calling `nhs-core`. That split is what makes the flows testable without
//! a window, and what lets the toolkit be chosen (M6.2) without touching
//! correctness.
//!
//! Two rules are enforced here rather than trusted to the adapter:
//!
//! * **nothing applies without a reviewed, validated, explicitly confirmed plan**,
//!   and every one of those facts is bound to the revision of the selection it was
//!   produced from — change the selection and the older facts stop counting;
//! * **activation does not exist.** There is no `Intent` for it, [`App::switch_available`]
//!   is always false, and the reason is a string the UI must show.
//!
//! Discovery is requested with [`Event::DiscoverRequested`] and reported back as
//! [`Event::Discovered`]; a layout change invalidates anything built against the
//! old one, exactly as a selection change does.

mod notice;
pub mod strings;

pub use notice::{conflict_notices, notice_for, Notice, NoticeCode};

use std::path::PathBuf;

use nhs_core::catalog::{Catalog, Filters};
pub use nhs_core::discovery::GenerationCrossCheck;
use nhs_core::discovery::{CurrentSource, Discovery, Layout};
use nhs_core::doctor::{self, DoctorReport, DoctorRoot, DoctorState};
use nhs_core::edit::Plan;
use nhs_core::flake::FlakeSnapshot;
use nhs_core::machine_profile::MachineProfileV1;
use nhs_core::migration::{
    compare, plan, with_declined, ComparisonV1, MigrationPlanV1, ProfileInput, Role, StepId,
};
use nhs_core::validation::ValidationReport;
use nhs_core::Sha256;
use nhs_core::{Inventory, Setting};

/// How many log lines the view model keeps before dropping the oldest.
pub const MAX_LOG_LINES: usize = 5_000;

/// Which part of the flow the window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Discover,
    Catalog,
    Plan,
    Validation,
    Confirm,
    BuildLog,
    History,
    Flake,
    Doctor,
    Migration,
}

/// GUI-level migration stage. The plan itself is data; no stage executes it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MigrationStage {
    #[default]
    Idle,
    TargetLoading,
    TargetLoaded,
    SourceLoading,
    SourceLoaded,
    Compared,
    Planned,
    Failed,
}

impl MigrationStage {
    #[must_use]
    pub fn state_code(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::TargetLoading => "target_loading",
            Self::TargetLoaded => "target_loaded",
            Self::SourceLoading => "source_loading",
            Self::SourceLoaded => "source_loaded",
            Self::Compared => "compared",
            Self::Planned => "planned",
            Self::Failed => "failed",
        }
    }
}

/// Read-only M11 migration state. Raw profiles stay in the app; the bridge
/// projects summaries and plan decision data only.
#[derive(Debug, Clone, Default)]
pub struct MigrationState {
    pub target: Option<MachineProfileV1>,
    pub source: Option<MachineProfileV1>,
    pub comparison: Option<ComparisonV1>,
    pub plan: Option<MigrationPlanV1>,
    pub stage: MigrationStage,
    pub error: Option<String>,
}

/// What the Doctor page is showing. This is the GUI-level state, distinct from
/// the report's own `DoctorState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoctorStatus {
    Idle,
    Running,
    Complete,
    Partial,
    Cancelled,
    Failed,
    NoConfigRoot,
    SystemRootNotSupported,
    ToolsAbsent,
    ToolError,
    BadOutput,
    UnsupportedOutput,
    OutputTruncated,
    BudgetExhausted,
    FormatError,
}

impl DoctorStatus {
    #[must_use]
    pub fn state_code(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::NoConfigRoot => "no_config_root",
            Self::SystemRootNotSupported => "system_root_not_supported",
            Self::ToolsAbsent => "tools_absent",
            Self::ToolError => "tool_error",
            Self::BadOutput => "bad_output",
            Self::UnsupportedOutput => "unsupported_output",
            Self::OutputTruncated => "output_truncated",
            Self::BudgetExhausted => "budget_exhausted",
            Self::FormatError => "format_error",
        }
    }
}

/// Stable reasons a reviewed Doctor format fix could fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoctorFixFailure {
    SystemRootNotSupported,
    NoConfigRoot,
    FormatError,
    StaleCandidate,
    ValidationUnavailable,
    ValidationError,
    WorkerStartFailed,
}

impl DoctorFixFailure {
    /// Historical wire/UI strings; keep these byte-for-byte stable.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SystemRootNotSupported => "system_root_not_supported",
            Self::NoConfigRoot => "no_config_root",
            Self::FormatError => "format_error",
            Self::StaleCandidate => "stale_candidate",
            Self::ValidationUnavailable => "validation_unavailable",
            Self::ValidationError => "validation_error",
            Self::WorkerStartFailed => "worker_start_failed",
        }
    }
}

/// The result of one Doctor request. `Report` is the normal path; the other
/// variants are explicit boundary/error outcomes with no report body.
#[derive(Debug, Clone)]
pub enum DoctorResult {
    Report(Box<DoctorReport>),
    NoConfigRoot,
    SystemRootNotSupported,
    Failed { code: String, detail: String },
}

/// Dedicated state for the reviewed `nixfmt` change. It is deliberately
/// separate from `PlanState`/`ReviewState`/`ApplyState`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DoctorFixState {
    #[default]
    None,
    Pending,
    Ready,
    Validating,
    Validated,
    ValidationFailed,
    Applying,
    Applied,
    Stale,
    Failed,
    ValidationUnavailable,
}

impl DoctorFixState {
    #[must_use]
    pub fn state_code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::Validating => "validating",
            Self::Validated => "validated",
            Self::ValidationFailed => "validation_failed",
            Self::Applying => "applying",
            Self::Applied => "applied",
            Self::Stale => "stale",
            Self::Failed => "failed",
            Self::ValidationUnavailable => "validation_unavailable",
        }
    }
}

/// The format-fix state exposed to the UI. The plan is a `FileChange` created
/// by `EditEngine::stage`; no other writer is involved.
#[derive(Debug, Clone, Default)]
pub struct DoctorFix {
    pub state: DoctorFixState,
    pub attempt: u64,
    pub file: Option<PathBuf>,
    pub plan: Option<Plan>,
    pub validation: Option<ValidationReport>,
    pub reviewed: bool,
    pub error: Option<String>,
}

/// Why an action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalCode {
    EmptySelection,
    NoPlan,
    PlanNotReady,
    NotValidated,
    ValidationFailed,
    DiffNotReviewed,
    NotConfirmed,
    LayoutNotEditable,
    AlreadyApplied,
    /// The sidecar is unreadable or unsupported; add, remove and plan are
    /// refused until a later read succeeds.
    InventoryInvalid,
    /// The first inventory read has not finished, so ownership is unknown.
    InventoryPending,
    /// A plan-time fresh read no longer manages a package the user removed.
    InventoryChanged,
    DoctorFixUnavailable,
    DoctorFixNotValidated,
    DoctorFixNotReviewed,
    DoctorFixStale,
}

impl RefusalCode {
    /// A stable, translatable key for this refusal. Front ends map it to their
    /// own wording; the English [`Self::message`] stays for logs and fallbacks.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::EmptySelection => "empty_selection",
            Self::NoPlan => "no_plan",
            Self::PlanNotReady => "plan_not_ready",
            Self::NotValidated => "not_validated",
            Self::ValidationFailed => "validation_failed",
            Self::DiffNotReviewed => "diff_not_reviewed",
            Self::NotConfirmed => "not_confirmed",
            Self::LayoutNotEditable => "layout_not_editable",
            Self::AlreadyApplied => "already_applied",
            Self::InventoryInvalid => "inventory_invalid",
            Self::InventoryPending => "inventory_pending",
            Self::InventoryChanged => "inventory_changed",
            Self::DoctorFixUnavailable => "doctor_fix_unavailable",
            Self::DoctorFixNotValidated => "doctor_fix_not_validated",
            Self::DoctorFixNotReviewed => "doctor_fix_not_reviewed",
            Self::DoctorFixStale => "doctor_fix_stale",
        }
    }

    /// The sentence the UI shows next to the disabled control.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::EmptySelection => strings::EMPTY_SELECTION,
            Self::NoPlan => strings::NO_PLAN,
            Self::PlanNotReady => strings::PLAN_NOT_READY,
            Self::NotValidated | Self::DoctorFixNotValidated => strings::NOT_VALIDATED,
            Self::ValidationFailed => strings::VALIDATION_FAILED,
            Self::DiffNotReviewed | Self::DoctorFixNotReviewed => strings::DIFF_NOT_REVIEWED,
            Self::NotConfirmed => strings::NOT_CONFIRMED,
            Self::LayoutNotEditable => strings::LAYOUT_NOT_EDITABLE,
            Self::AlreadyApplied => strings::ALREADY_APPLIED,
            Self::InventoryInvalid => strings::INVENTORY_INVALID,
            Self::InventoryPending => strings::INVENTORY_PENDING,
            Self::InventoryChanged => strings::INVENTORY_CHANGED,
            Self::DoctorFixUnavailable => strings::DOCTOR_FIX_UNAVAILABLE,
            Self::DoctorFixStale => strings::PLAN_STALE,
        }
    }
}

/// A refusal, ready to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub code: RefusalCode,
    pub message: &'static str,
}

impl Refusal {
    fn new(code: RefusalCode) -> Self {
        Self {
            code,
            message: code.message(),
        }
    }
}

/// Work for the adapter. The adapter is the only thing that touches the world.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Read the layout, toolchain and generations.
    Discover,
    /// Read the sidecar's managed block, read-only (M7-hm WP3.1).
    ReadInventory,
    /// Search the catalogue. `filters` are core's own, so the meaning is shared.
    Search {
        query: String,
        filters: Filters,
        page: usize,
        per_page: usize,
    },
    /// Re-read the inventory and build the plan from it plus the two explicit
    /// sets. It deliberately carries no package list composed from a snapshot:
    /// the adapter reads the file in the same operation.
    BuildPlan {
        revision: u64,
        additions: Vec<String>,
        removals: Vec<String>,
    },
    /// Validate the plan in a scratch copy. `attempt` identifies this run, so a
    /// result from an earlier run cannot overwrite a later one.
    Validate { revision: u64, attempt: u64 },
    /// Write the reviewed plan through `EditEngine::commit`.
    Apply { revision: u64 },
    /// Read generations and past snapshots (read-only).
    LoadHistory,
    /// Read the two root flake files and parse them statically.
    LoadFlake { attempt: u64 },
    /// Read this machine's M10 profile.
    LoadTargetProfile,
    /// Read a user-selected `MachineProfileV1` JSON file.
    LoadSourceProfile { path: PathBuf },
    /// Run one bounded, read-only Doctor pass over the already-approved user
    /// root. The adapter never re-detects or scans a system root.
    LoadDoctor { attempt: u64, root: PathBuf },
    /// Build a format candidate for one changed Doctor preview.
    BuildDoctorFix {
        attempt: u64,
        layout: Layout,
        path: PathBuf,
        expected_sha256: Sha256,
    },
    /// Validate the dedicated format plan in a scratch copy.
    ValidateDoctorFix { attempt: u64 },
    /// Commit the validated format plan through `EditEngine`.
    ApplyDoctorFix { attempt: u64 },
}

/// What came back from the state machine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    pub intents: Vec<Intent>,
    pub refusal: Option<Refusal>,
}

impl Response {
    fn none() -> Self {
        Self::default()
    }

    fn intent(intent: Intent) -> Self {
        Self {
            intents: vec![intent],
            refusal: None,
        }
    }

    fn refuse(code: RefusalCode) -> Self {
        Self {
            intents: Vec::new(),
            refusal: Some(Refusal::new(code)),
        }
    }
}

/// One catalogue row, as the list needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageHit {
    pub attr: String,
    pub name: String,
    /// `None` for curated entries, which carry no version.
    pub version: Option<String>,
    pub description: String,
    pub category: Option<String>,
    /// `None` means unknown; it is shown as unknown, never hidden.
    pub license: Option<String>,
    /// The catalogue's tags; empty means unknown support.
    pub platforms: Vec<String>,
}

/// The catalogue screen's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogView {
    pub query: String,
    pub filters: Filters,
    pub page: usize,
    pub per_page: usize,
    pub total: usize,
    pub pages: usize,
    pub hits: Vec<PackageHit>,
    /// True once a search has returned, so "no results" is distinguishable from
    /// "not searched yet".
    pub searched: bool,
}

impl Default for CatalogView {
    fn default() -> Self {
        Self {
            query: String::new(),
            filters: Filters::default(),
            page: 1,
            per_page: 20,
            total: 0,
            pages: 0,
            hits: Vec::new(),
            searched: false,
        }
    }
}

/// Where the plan for the current revision stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanState {
    /// Nothing requested.
    None,
    /// Waiting for the adapter.
    Pending,
    /// Ready and bound to the current revision.
    Ready,
    /// The adapter could not build it (a refusal from `nhs-core`, or a fresh
    /// inventory that invalidated the request). `code` is stable and translated;
    /// `message` is the engine's wording.
    Failed { code: &'static str, message: String },
}

/// Where the sidecar inventory stands.
///
/// `NotApplicable` is the honest answer for a layout NHS may not edit; it must
/// never be rendered as `Absent`, which means "an editable layout with no
/// sidecar yet".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum InventoryState {
    /// No read has been requested yet.
    #[default]
    Unknown,
    /// A read is in flight.
    Pending,
    /// The layout has no NHS sidecar concept (NixOS, profile-only, unknown).
    NotApplicable,
    /// The last completed read.
    Loaded(Inventory),
}

/// The shape of the last completed read, kept across the `Pending` phase of a
/// re-check so the next read can be compared with what the plan was built on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InventoryClass {
    #[default]
    Unknown,
    NotApplicable,
    Absent,
    Valid,
    Invalid,
}

impl InventoryClass {
    fn of(state: &InventoryState) -> Self {
        match state {
            InventoryState::Loaded(Inventory::Valid(_)) => Self::Valid,
            InventoryState::Loaded(Inventory::Absent) => Self::Absent,
            InventoryState::Loaded(Inventory::Invalid(_)) => Self::Invalid,
            InventoryState::NotApplicable => Self::NotApplicable,
            InventoryState::Unknown | InventoryState::Pending => Self::Unknown,
        }
    }

    /// A plan's file operation depends on whether the sidecar exists. Invalid
    /// fails closed, so it too voids everything derived from the old read.
    fn voids_derived_state(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Absent, Self::Valid) | (Self::Valid, Self::Absent)
        ) || next == Self::Invalid
    }
}

/// A finished validation, bound to the revision it was produced from.
#[derive(Debug, Clone)]
pub struct ValidationView {
    pub revision: u64,
    pub report: ValidationReport,
}

/// What the user said about the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewState {
    NotReviewed,
    Acknowledged { revision: u64 },
}

/// One Home Manager generation, read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationSummary {
    pub id: Option<u32>,
    pub link: PathBuf,
    pub target: Option<PathBuf>,
    /// The generation the `home-manager` profile currently points at.
    pub current: bool,
    /// Whether `current` came from the profile symlink or the highest-id fallback.
    pub current_source: CurrentSource,
}

/// One past edit snapshot, read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSummary {
    pub id: String,
    pub created_unix_secs: u64,
    pub outcome: String,
    pub files: usize,
}

/// The history screen: two lists that must not be mixed up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryView {
    pub generations: Vec<GenerationSummary>,
    pub snapshots: Vec<SnapshotSummary>,
    /// Non-empty when the snapshot directory/records could not be read fully.
    pub snapshots_error: Option<String>,
    /// Result of the single approved read-only `home-manager generations` call.
    pub cross_check: GenerationCrossCheck,
}

impl HistoryView {
    /// Always true: this version has no rollback, so nothing here is an action.
    #[must_use]
    pub fn read_only(&self) -> bool {
        true
    }

    /// The line the UI shows above both lists.
    #[must_use]
    pub fn read_only_reason(&self) -> &'static str {
        strings::HISTORY_READ_ONLY
    }

    /// Stable key for [`Self::read_only_reason`], for a translated UI.
    #[must_use]
    pub fn read_only_code(&self) -> &'static str {
        "history_read_only"
    }

    /// True only when the snapshot list is known to be complete.
    #[must_use]
    pub fn snapshots_complete(&self) -> bool {
        self.snapshots_error.is_none()
    }
}

/// Which pipe a log line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStream {
    Stdout,
    Stderr,
    /// A status line produced by this application, not by the build.
    Status,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub stream: LogStream,
    pub text: String,
}

/// The build log, bounded so a chatty build cannot grow the view without limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildLogView {
    pub lines: Vec<LogLine>,
    /// How many lines were dropped from the front.
    pub dropped: usize,
    pub status: Option<String>,
}

/// How the write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyState {
    Idle,
    Running,
    Applied {
        revision: u64,
        snapshot_id: String,
        written: Vec<PathBuf>,
    },
    Failed {
        revision: u64,
        message: String,
    },
}

/// Why a plan request failed.
///
/// The first two refresh the window's inventory snapshot and invalidate
/// everything derived from it; `Other` is an ordinary build refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanFailureKind {
    /// The fresh sidecar is not a supported managed block.
    InventoryInvalid,
    /// The fresh managed set no longer contains a removal target.
    InventoryChanged,
    /// Any other refusal from core.
    Other,
}

impl PlanFailureKind {
    /// Stable code for the report and the UI.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::InventoryInvalid => "inventory_invalid",
            Self::InventoryChanged => "inventory_changed",
            Self::Other => "plan_failed",
        }
    }

    /// True when the failure carries a fresh inventory that replaces the
    /// snapshot and therefore voids the current revision.
    #[must_use]
    pub fn refreshes_inventory(self) -> bool {
        matches!(self, Self::InventoryInvalid | Self::InventoryChanged)
    }
}

/// The result the adapter reports after `EditEngine::commit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    Applied {
        snapshot_id: String,
        written: Vec<PathBuf>,
        /// The inventory re-read after the write. `None` means the layout could
        /// not be resolved, which the window already treats as not applicable.
        inventory: Option<Inventory>,
    },
    Failed {
        message: String,
    },
}

/// Everything the window knows.
#[derive(Debug)]
pub struct App {
    step: Step,
    discovery: Option<Discovery>,
    discovery_error: Option<String>,
    inventory: InventoryState,
    /// Shape of the last completed read; `Pending` must not erase it.
    inventory_class: InventoryClass,
    catalog: CatalogView,
    /// Curated attributes the user added explicitly, sorted by exact attr.
    additions: Vec<String>,
    /// Managed attributes the user removed explicitly, sorted by exact attr.
    removals: Vec<String>,
    settings: Vec<Setting>,
    /// One event-derived explanation (`not_managed` or a defensive add).
    transient_notice: Option<Notice>,
    /// Identity of the current plan attempt.
    ///
    /// Bumped when the selection changes **and** on every plan request, because
    /// two plans built from the same selection are still two different plans:
    /// a result from the first must not be mistaken for the second.
    revision: u64,
    /// Identity of the current validation attempt, so an older validation that
    /// finishes later cannot speak for a newer one.
    validation_attempt: u64,
    /// The attempt number whose final result was already accepted. A request has
    /// exactly one outcome; anything after it is a duplicate, not an update.
    validation_done: Option<u64>,
    plan: Option<Plan>,
    plan_state: PlanState,
    validation: Option<ValidationView>,
    review: ReviewState,
    confirmed_for: Option<u64>,
    log: BuildLogView,
    apply: ApplyState,
    /// True after a successful apply of the current revision, until a new plan
    /// or selection starts. The `ApplyState::Applied` record keeps its own
    /// revision for the log.
    applied_current: bool,
    history: Option<HistoryView>,
    flake: Option<FlakeSnapshot>,
    flake_attempt: u64,
    doctor: Option<DoctorReport>,
    doctor_status: DoctorStatus,
    doctor_attempt: u64,
    doctor_error: Option<String>,
    doctor_fix: DoctorFix,
    migration: MigrationState,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    #[must_use]
    pub fn new() -> Self {
        Self {
            step: Step::Discover,
            discovery: None,
            discovery_error: None,
            inventory: InventoryState::Unknown,
            inventory_class: InventoryClass::Unknown,
            catalog: CatalogView::default(),
            additions: Vec::new(),
            removals: Vec::new(),
            settings: Vec::new(),
            transient_notice: None,
            revision: 0,
            validation_attempt: 0,
            validation_done: None,
            plan: None,
            plan_state: PlanState::None,
            validation: None,
            review: ReviewState::NotReviewed,
            confirmed_for: None,
            log: BuildLogView::default(),
            apply: ApplyState::Idle,
            applied_current: false,
            history: None,
            flake: None,
            flake_attempt: 0,
            doctor: None,
            doctor_status: DoctorStatus::Idle,
            doctor_attempt: 0,
            doctor_error: None,
            doctor_fix: DoctorFix::default(),
            migration: MigrationState::default(),
        }
    }

    // -- reads -------------------------------------------------------------

    #[must_use]
    pub fn step(&self) -> Step {
        self.step
    }

    #[must_use]
    pub fn discovery(&self) -> Option<&Discovery> {
        self.discovery.as_ref()
    }

    #[must_use]
    pub fn discovery_error(&self) -> Option<&str> {
        self.discovery_error.as_deref()
    }

    #[must_use]
    pub fn inventory(&self) -> &InventoryState {
        &self.inventory
    }

    #[must_use]
    pub fn catalog(&self) -> &CatalogView {
        &self.catalog
    }

    #[must_use]
    pub fn additions(&self) -> &[String] {
        &self.additions
    }

    #[must_use]
    pub fn removals(&self) -> &[String] {
        &self.removals
    }

    /// Conflict notices for the current hits, managed list and explicit
    /// additions. This is a read-only view; it never changes the desired set.
    #[must_use]
    pub fn notices(&self) -> Vec<Notice> {
        let Ok(catalog) = Catalog::builtin() else {
            return self.transient_notice.iter().cloned().collect();
        };
        let mut notices = conflict_notices(
            &catalog,
            self.managed_packages(),
            &self.additions,
            &self.removals,
            &self.catalog.hits,
        );
        if let Some(notice) = &self.transient_notice {
            notices.push(notice.clone());
        }
        notices.sort();
        notices.dedup();
        notices
    }

    #[must_use]
    pub fn settings(&self) -> &[Setting] {
        &self.settings
    }

    #[must_use]
    pub fn is_added(&self, attr: &str) -> bool {
        self.additions.iter().any(|added| added == attr)
    }

    #[must_use]
    pub fn is_removed(&self, attr: &str) -> bool {
        self.removals.iter().any(|removed| removed == attr)
    }

    /// The managed package list, when the current snapshot is `Valid`. `Absent`
    /// and every non-loaded state have no managed packages.
    #[must_use]
    pub fn managed_packages(&self) -> &[String] {
        match &self.inventory {
            InventoryState::Loaded(Inventory::Valid(block)) => &block.packages,
            _ => &[],
        }
    }

    /// The desired set computed from the snapshot, for display and counts only.
    ///
    /// Planning never uses this: the adapter rebuilds it from a fresh read. A
    /// removal that the snapshot no longer lists is ignored here, and the plan
    /// request reports `inventory_changed` instead.
    #[must_use]
    pub fn desired_packages(&self) -> Vec<String> {
        let managed = self.managed_packages();
        let mut desired: Vec<String> = managed
            .iter()
            .filter(|attr| !self.removals.iter().any(|removed| removed == *attr))
            .cloned()
            .collect();
        for addition in &self.additions {
            if !desired.contains(addition) {
                desired.push(addition.clone());
            }
        }
        desired.sort_unstable();
        desired.dedup();
        desired
    }

    /// True when the user made an explicit package change that a plan can show.
    #[must_use]
    pub fn has_explicit_changes(&self) -> bool {
        !self.additions.is_empty() || !self.removals.is_empty()
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    #[must_use]
    pub fn plan_state(&self) -> &PlanState {
        &self.plan_state
    }

    #[must_use]
    pub fn validation(&self) -> Option<&ValidationView> {
        self.validation.as_ref()
    }

    /// The number of the validation run currently in flight (or last requested).
    #[must_use]
    pub fn validation_attempt(&self) -> u64 {
        self.validation_attempt
    }

    #[must_use]
    pub fn review(&self) -> ReviewState {
        self.review
    }

    #[must_use]
    pub fn build_log(&self) -> &BuildLogView {
        &self.log
    }

    #[must_use]
    pub fn apply(&self) -> &ApplyState {
        &self.apply
    }

    #[must_use]
    pub fn history(&self) -> Option<&HistoryView> {
        self.history.as_ref()
    }

    #[must_use]
    pub fn flake(&self) -> Option<&FlakeSnapshot> {
        self.flake.as_ref()
    }

    #[must_use]
    pub fn flake_available(&self) -> bool {
        self.discovery.as_ref().is_some_and(|found| {
            matches!(
                found.layout,
                Layout::FlakeHome { .. } | Layout::FlakeNixos { .. }
            )
        })
    }

    #[must_use]
    pub fn doctor(&self) -> Option<&DoctorReport> {
        self.doctor.as_ref()
    }

    #[must_use]
    pub fn doctor_status(&self) -> DoctorStatus {
        self.doctor_status
    }

    #[must_use]
    pub fn doctor_error(&self) -> Option<&str> {
        self.doctor_error.as_deref()
    }

    #[must_use]
    pub fn doctor_attempt(&self) -> u64 {
        self.doctor_attempt
    }

    /// Doctor is available only for editable user roots, never for a system
    /// (`FlakeNixos`) root.
    #[must_use]
    pub fn doctor_fix(&self) -> &DoctorFix {
        &self.doctor_fix
    }

    #[must_use]
    pub fn migration(&self) -> &MigrationState {
        &self.migration
    }

    #[must_use]
    pub fn doctor_format_available(&self) -> bool {
        self.doctor_available()
            && self.doctor.as_ref().is_some_and(|report| {
                report.tools.iter().any(|tool| {
                    tool.id == nhs_core::doctor::ToolId::Nixfmt
                        && matches!(
                            tool.availability,
                            nhs_core::doctor::ToolAvailability::Found { .. }
                        )
                })
            })
    }

    #[must_use]
    pub fn doctor_available(&self) -> bool {
        self.discovery.as_ref().is_some_and(|found| {
            matches!(
                found.layout,
                Layout::FlakeHome { .. } | Layout::ClassicHome { .. }
            )
        })
    }

    /// Activation is not part of this version. There is no intent for it either.
    #[must_use]
    pub fn switch_available(&self) -> bool {
        false
    }

    /// Why activation is unavailable; the UI must show this where the control is.
    #[must_use]
    pub fn switch_reason(&self) -> &'static str {
        strings::SWITCH_DISABLED
    }

    /// A stable key for [`Self::switch_reason`], so a translated UI does not have
    /// to match on English prose.
    #[must_use]
    pub fn switch_reason_code(&self) -> &'static str {
        "switch_disabled"
    }

    /// True when the detected layout has a configuration this application may edit.
    #[must_use]
    pub fn editable(&self) -> bool {
        self.discovery.as_ref().is_some_and(|discovery| {
            matches!(
                discovery.layout,
                Layout::FlakeHome { .. } | Layout::ClassicHome { .. }
            )
        })
    }

    /// The configuration root, when the layout names one.
    #[must_use]
    pub fn config_root(&self) -> Option<PathBuf> {
        match self.discovery.as_ref().map(|discovery| &discovery.layout) {
            Some(Layout::FlakeHome { root, .. }) => Some(root.clone()),
            Some(Layout::ClassicHome { main_file }) => {
                main_file.parent().map(std::path::Path::to_path_buf)
            }
            _ => None,
        }
    }

    /// True when the user has acknowledged the diff of the *current* plan.
    #[must_use]
    pub fn reviewed_for_current(&self) -> bool {
        matches!(
            self.review,
            ReviewState::Acknowledged { revision } if revision == self.revision
        )
    }

    /// Whether the "review and apply" button may be pressed.
    ///
    /// # Errors
    ///
    /// Returns the reason the button must stay disabled: no editable layout, no
    /// plan, an unfinished plan, no validation, a failed validation, or an
    /// unacknowledged diff.
    pub fn apply_readiness(&self) -> Result<(), RefusalCode> {
        self.ticket().map(|_| ())
    }

    /// The single gate every path to `Apply` goes through.
    ///
    /// Returns a token so the caller cannot "almost" satisfy it: the checks are
    /// performed once, here, and the token is not constructible anywhere else.
    fn ticket(&self) -> Result<ApplyTicket, RefusalCode> {
        if !self.editable() {
            return Err(RefusalCode::LayoutNotEditable);
        }
        // Check this before the plan/validation chain: a successful apply
        // consumes the plan and bumps the revision, so the old "NoPlan" answer
        // would hide that this revision was already written.
        if self.applied_current {
            return Err(RefusalCode::AlreadyApplied);
        }
        if self.plan.is_none() {
            return Err(RefusalCode::NoPlan);
        }
        if self.plan_state != PlanState::Ready {
            return Err(RefusalCode::PlanNotReady);
        }
        let Some(validation) = &self.validation else {
            return Err(RefusalCode::NotValidated);
        };
        if validation.revision != self.revision {
            return Err(RefusalCode::NotValidated);
        }
        if !validation.report.success {
            return Err(RefusalCode::ValidationFailed);
        }
        match self.review {
            ReviewState::Acknowledged { revision } if revision == self.revision => {}
            _ => return Err(RefusalCode::DiffNotReviewed),
        }
        Ok(ApplyTicket(()))
    }

    // -- the state machine -------------------------------------------------

    /// Feed one event in, get the work (or the refusal) out.
    #[allow(clippy::too_many_lines)]
    pub fn handle(&mut self, event: Event) -> Response {
        match event {
            Event::DiscoverRequested => Response::intent(Intent::Discover),
            Event::Discovered(discovery) => {
                let changed = self.discovery.as_ref().is_some_and(|old| {
                    layout_identity(&old.layout) != layout_identity(&discovery.layout)
                });
                self.discovery_error = None;
                self.discovery = Some(discovery);
                self.transient_notice = None;
                // Unconditional on purpose: a plan that is still being built
                // has no `plan` value yet, so "invalidate only if something
                // exists" would let the old layout's result land after the
                // switch.
                if changed {
                    // The explicit sets described another configuration.
                    self.additions.clear();
                    self.removals.clear();
                    self.inventory_class = InventoryClass::Unknown;
                    self.doctor = None;
                    self.doctor_status = DoctorStatus::Idle;
                    self.doctor_error = None;
                    self.doctor_attempt = self.doctor_attempt.saturating_add(1);
                    self.reset_doctor_fix();
                    self.invalidate_selection();
                }
                // The layout is known now, so the next fact is what its sidecar
                // says. `Pending` is replaced only by a read for this discovery.
                self.inventory = InventoryState::Pending;
                Response::intent(Intent::ReadInventory)
            }
            Event::InventoryRead(inventory) => {
                if self.inventory != InventoryState::Pending {
                    // A late read for an older discovery cannot speak for this one.
                    return Response::none();
                }
                self.transient_notice = None;
                let loaded = match inventory {
                    Some(inventory) => InventoryState::Loaded(inventory),
                    None => InventoryState::NotApplicable,
                };
                // A completed re-check is where a removal that no longer names a
                // managed attribute is dropped. The file changed outside NHS, so
                // the removal cannot be planned, and the window would have no row
                // left to restore it from. Additions are not pruned: one that
                // became managed externally is harmless (the union holds one
                // copy), and dropping it would invalidate a still-valid plan.
                let mut pruned = false;
                match &loaded {
                    InventoryState::Loaded(Inventory::Valid(block)) => {
                        let managed = &block.packages;
                        let before = self.removals.len();
                        self.removals.retain(|removed| managed.contains(removed));
                        pruned = self.removals.len() != before;
                    }
                    InventoryState::Loaded(Inventory::Absent) => {
                        pruned = !self.removals.is_empty();
                        self.removals.clear();
                    }
                    InventoryState::Loaded(Inventory::Invalid(_))
                    | InventoryState::NotApplicable
                    | InventoryState::Unknown
                    | InventoryState::Pending => {}
                }
                let next_class = InventoryClass::of(&loaded);
                let structural = self.inventory_class.voids_derived_state(next_class);
                self.inventory_class = next_class;
                self.inventory = loaded;
                if pruned || structural {
                    // The desired set changed, or the plan's file operation no
                    // longer matches the disk (create vs rewrite, or a block that
                    // must not be planned), so the derived state cannot stand.
                    self.invalidate_selection();
                }
                Response::none()
            }
            Event::DiscoveryFailed(message) => {
                self.transient_notice = None;
                self.discovery_error = Some(message);
                // The layout is unknown, so any earlier inventory described a
                // configuration this run can no longer vouch for.
                self.inventory = InventoryState::Unknown;
                self.inventory_class = InventoryClass::Unknown;
                self.doctor = None;
                self.doctor_status = DoctorStatus::Idle;
                self.doctor_error = None;
                self.doctor_attempt = self.doctor_attempt.saturating_add(1);
                self.reset_doctor_fix();
                // The layout is unreadable, so a plan, validation or
                // confirmation built before the failure cannot be trusted.
                // The explicit sets stay: they are the user's edits, not a
                // fact about the disk.
                self.invalidate_selection();
                Response::none()
            }
            Event::SearchSubmitted {
                query,
                filters,
                page,
                per_page,
            } => {
                self.catalog.query.clone_from(&query);
                self.catalog.filters.clone_from(&filters);
                self.catalog.page = page;
                self.catalog.per_page = per_page;
                self.transient_notice = None;
                self.step = Step::Catalog;
                Response::intent(Intent::Search {
                    query,
                    filters,
                    page,
                    per_page,
                })
            }
            Event::SearchResults {
                hits,
                total,
                page,
                pages,
            } => {
                self.catalog.hits = hits;
                self.catalog.total = total;
                self.catalog.page = page;
                self.catalog.pages = pages;
                self.catalog.searched = true;
                self.transient_notice = None;
                self.step = Step::Catalog;
                Response::none()
            }
            Event::PackageAdded(attr) => {
                self.transient_notice = None;
                if let Err(code) = self.inventory_guard() {
                    return Response::refuse(code);
                }
                // Every add is an explicit operation, including the defensive
                // no-ops: one invalidation rule, no branch that quietly keeps a
                // plan alive.
                let notice = if self.additions.contains(&attr) {
                    // Already added: one copy is enough.
                    Some(NoticeCode::AlreadyAdded)
                } else if self.removals.contains(&attr) {
                    // Add on a removed attr cancels the removal; it is not a
                    // second addition.
                    self.removals.retain(|removed| removed != &attr);
                    None
                } else if self.managed_packages().contains(&attr) {
                    // Already managed: the desired set already has it.
                    Some(NoticeCode::AlreadyManaged)
                } else if is_curated(&attr) {
                    self.additions.push(attr.clone());
                    None
                } else {
                    // An attr outside the curated catalogue is not a GUI add
                    // source; it is ignored without changing either set.
                    None
                };
                self.normalize_sets();
                self.invalidate_selection();
                self.transient_notice = notice.and_then(|code| notice_for_attr(code, &attr));
                Response::none()
            }
            Event::PackageRemoved(attr) => {
                self.transient_notice = None;
                if let Err(code) = self.inventory_guard() {
                    return Response::refuse(code);
                }
                let was_added = self.additions.contains(&attr);
                let was_managed = self.managed_packages().contains(&attr);
                if was_added {
                    // Remove on an addition cancels the addition.
                    self.additions.retain(|added| added != &attr);
                }
                if self.removals.contains(&attr) {
                    // Already removed.
                } else if was_managed {
                    // A managed attr records the removal. This also covers the
                    // overlap left by an addition that became managed
                    // externally: one Remove drops the redundant addition and
                    // records the actual removal, so the desired set loses the
                    // attr in one click.
                    self.removals.push(attr.clone());
                }
                // A defensive remove for an attr that is not managed is ignored:
                // nothing outside the inventory may be removed.
                self.normalize_sets();
                self.invalidate_selection();
                self.transient_notice = (!was_added && !was_managed)
                    .then_some(NoticeCode::NotManaged)
                    .and_then(|code| notice_for_attr(code, &attr));
                Response::none()
            }
            Event::SettingAdded(setting) => {
                self.settings
                    .retain(|existing| existing.path != setting.path);
                self.settings.push(setting);
                self.invalidate_selection();
                Response::none()
            }
            Event::SettingRemoved(path) => {
                self.settings.retain(|existing| existing.path != path);
                self.invalidate_selection();
                Response::none()
            }
            Event::PlanRequested => {
                if !self.editable() {
                    return Response::refuse(RefusalCode::LayoutNotEditable);
                }
                if let Err(code) = self.inventory_guard() {
                    return Response::refuse(code);
                }
                // "Never selected anything" is not "explicitly removed
                // everything": the latter has a non-empty removal set and must
                // produce a reviewable plan.
                if !self.has_explicit_changes() && self.settings.is_empty() {
                    return Response::refuse(RefusalCode::EmptySelection);
                }
                // A new request is a new identity even when the selection is
                // unchanged: the previous plan may still be in flight.
                self.revision = self.revision.saturating_add(1);
                self.plan = None;
                self.plan_state = PlanState::Pending;
                self.validation = None;
                self.validation_attempt = 0;
                self.validation_done = None;
                self.review = ReviewState::NotReviewed;
                self.confirmed_for = None;
                self.applied_current = false;
                self.step = Step::Plan;
                Response::intent(Intent::BuildPlan {
                    revision: self.revision,
                    additions: self.additions.clone(),
                    removals: self.removals.clone(),
                })
            }
            Event::PlanBuilt { revision, plan } => {
                // Both conditions matter: the revision rules out a plan for an old
                // selection, and `Pending` rules out a second result for a request
                // that already produced one.
                if revision != self.revision || self.plan_state != PlanState::Pending {
                    return Response::none();
                }
                self.plan = Some(plan);
                self.plan_state = PlanState::Ready;
                self.step = Step::Plan;
                Response::none()
            }
            Event::PlanFailed {
                revision,
                kind,
                message,
                inventory,
            } => {
                if revision != self.revision || self.plan_state != PlanState::Pending {
                    return Response::none();
                }
                if let Some(inventory) = inventory {
                    self.inventory = InventoryState::Loaded(inventory);
                    self.inventory_class = InventoryClass::of(&self.inventory);
                }
                if kind.refreshes_inventory() {
                    // The snapshot was replaced by the fresh read, so the plan,
                    // validation, review and confirmation built on the old one
                    // cannot stand. The explicit sets stay until the user
                    // re-checks, exactly as the lifecycle table says.
                    self.transient_notice = None;
                    self.invalidate_selection();
                } else {
                    self.plan = None;
                }
                self.plan_state = PlanState::Failed {
                    code: kind.code(),
                    message,
                };
                self.step = Step::Plan;
                Response::none()
            }
            Event::ValidationRequested => {
                match self.plan_state {
                    PlanState::Pending => return Response::refuse(RefusalCode::PlanNotReady),
                    PlanState::Ready if self.plan.is_some() => {}
                    _ => return Response::refuse(RefusalCode::NoPlan),
                }
                self.validation_attempt = self.validation_attempt.saturating_add(1);
                // The previous result speaks for the previous run; a late copy of
                // it must not be able to overwrite this one. The *diff* has not
                // changed, though, so the user's acknowledgement of it stands:
                // clearing it here made the natural order (review, then validate)
                // impossible to complete.
                self.validation = None;
                self.validation_done = None;
                self.confirmed_for = None;
                self.step = Step::Validation;
                Response::intent(Intent::Validate {
                    revision: self.revision,
                    attempt: self.validation_attempt,
                })
            }
            Event::ValidationFinished {
                revision,
                attempt,
                report,
            } => {
                // A result is only accepted for the current plan and the current
                // validation run: a newer run, or a newer plan, makes it stale.
                if revision != self.revision
                    || attempt == 0
                    || attempt != self.validation_attempt
                    || self.plan_state != PlanState::Ready
                {
                    return Response::none();
                }
                if self.validation_done == Some(attempt) {
                    // This request already produced its one outcome. A second
                    // result would let a late success overwrite a failure.
                    return Response::none();
                }
                self.validation_done = Some(attempt);
                self.validation = Some(ValidationView { revision, report });
                self.step = Step::Validation;
                Response::none()
            }
            Event::DiffReviewed => {
                if self.plan.is_none() || self.plan_state != PlanState::Ready {
                    return Response::refuse(RefusalCode::NoPlan);
                }
                self.review = ReviewState::Acknowledged {
                    revision: self.revision,
                };
                Response::none()
            }
            Event::ConfirmationRequested => {
                if let Err(code) = self.ticket() {
                    return Response::refuse(code);
                }
                self.step = Step::Confirm;
                Response::none()
            }
            Event::ApplyConfirmed => {
                // Re-checked here, not only on the way in: a validation that
                // finished while the confirmation was open may have failed. The
                // ticket runs first so the message names the real problem rather
                // than "you are on the wrong screen".
                if let Err(code) = self.ticket() {
                    return Response::refuse(code);
                }
                if self.step != Step::Confirm {
                    return Response::refuse(RefusalCode::NotConfirmed);
                }
                self.confirmed_for = Some(self.revision);
                self.apply = ApplyState::Running;
                self.log = BuildLogView::default();
                self.log.status = Some(strings::APPLY_RUNNING.to_string());
                self.step = Step::BuildLog;
                Response::intent(Intent::Apply {
                    revision: self.revision,
                })
            }
            Event::ConfirmationCancelled => {
                self.confirmed_for = None;
                self.step = Step::Validation;
                Response::none()
            }
            Event::ApplyFinished { revision, result } => {
                self.transient_notice = None;
                // Recorded whatever the revision: the write happened, and hiding
                // that would be a lie about the disk.
                match result {
                    ApplyResult::Applied {
                        snapshot_id,
                        written,
                        inventory,
                    } => {
                        let applied_current = revision == self.revision;
                        self.log.status = Some(strings::APPLY_SUCCEEDED.to_string());
                        // What was written is now the managed set. The explicit
                        // operations have been consumed, so the sets are empty
                        // and every fact derived from the old revision is void.
                        self.additions.clear();
                        self.removals.clear();
                        if let Some(inventory) = inventory {
                            self.inventory = InventoryState::Loaded(inventory);
                        } else {
                            // A successful apply on an editable layout should
                            // produce a fresh read. Without one the layout can no
                            // longer be resolved; keeping the pre-apply snapshot
                            // would show ownership the disk does not support.
                            self.inventory = InventoryState::Unknown;
                        }
                        self.inventory_class = InventoryClass::of(&self.inventory);
                        self.invalidate_selection();
                        self.apply = ApplyState::Applied {
                            revision,
                            snapshot_id,
                            written,
                        };
                        self.applied_current = applied_current;
                    }
                    ApplyResult::Failed { message } => {
                        self.log.status = Some(strings::APPLY_FAILED.to_string());
                        self.apply = ApplyState::Failed { revision, message };
                        self.applied_current = false;
                    }
                }
                Response::none()
            }
            Event::LogLine { stream, text } => {
                self.log.lines.push(LogLine { stream, text });
                while self.log.lines.len() > MAX_LOG_LINES {
                    self.log.lines.remove(0);
                    self.log.dropped += 1;
                }
                Response::none()
            }
            Event::Progress(message) => {
                self.log.status = Some(message);
                Response::none()
            }
            Event::HistoryRequested => {
                self.step = Step::History;
                Response::intent(Intent::LoadHistory)
            }
            Event::FlakeRequested => {
                self.flake_attempt = self.flake_attempt.saturating_add(1);
                self.step = Step::Flake;
                Response::intent(Intent::LoadFlake {
                    attempt: self.flake_attempt,
                })
            }
            Event::FlakeLoaded { attempt, snapshot } => {
                if attempt != self.flake_attempt {
                    return Response::none();
                }
                self.flake = snapshot.map(|snapshot| *snapshot);
                self.step = Step::Flake;
                Response::none()
            }
            Event::HistoryLoaded {
                generations,
                snapshots,
                snapshots_error,
                cross_check,
            } => {
                self.history = Some(HistoryView {
                    generations,
                    snapshots,
                    snapshots_error,
                    cross_check,
                });
                self.step = Step::History;
                Response::none()
            }
            Event::DoctorRequested => {
                self.step = Step::Doctor;
                self.reset_doctor_fix();
                self.doctor_attempt = self.doctor_attempt.saturating_add(1);
                let attempt = self.doctor_attempt;
                self.doctor = None;
                self.doctor_error = None;
                match self
                    .discovery
                    .as_ref()
                    .map(|found| doctor::root_for_layout(&found.layout))
                {
                    Some(DoctorRoot::User(root)) => {
                        self.doctor_status = DoctorStatus::Running;
                        Response::intent(Intent::LoadDoctor { attempt, root })
                    }
                    Some(DoctorRoot::SystemRootNotSupported) => {
                        self.doctor_status = DoctorStatus::SystemRootNotSupported;
                        Response::none()
                    }
                    Some(DoctorRoot::NoConfigRoot) | None => {
                        self.doctor_status = DoctorStatus::NoConfigRoot;
                        Response::none()
                    }
                }
            }
            Event::DoctorFinished { attempt, result } => {
                if attempt != self.doctor_attempt {
                    return Response::none();
                }
                self.step = Step::Doctor;
                self.doctor = None;
                self.doctor_error = None;
                self.reset_doctor_fix();
                match result {
                    DoctorResult::Report(report) => {
                        let status = match report.state {
                            DoctorState::Complete if report.all_runnable_absent() => {
                                DoctorStatus::ToolsAbsent
                            }
                            DoctorState::Complete => DoctorStatus::Complete,
                            DoctorState::Partial => doctor_partial_status(&report),
                            DoctorState::Cancelled => DoctorStatus::Cancelled,
                            DoctorState::Failed => DoctorStatus::Failed,
                        };
                        self.doctor_status = status;
                        self.doctor = Some(*report);
                    }
                    DoctorResult::NoConfigRoot => {
                        self.doctor_status = DoctorStatus::NoConfigRoot;
                    }
                    DoctorResult::SystemRootNotSupported => {
                        self.doctor_status = DoctorStatus::SystemRootNotSupported;
                    }
                    DoctorResult::Failed { code, detail } => {
                        self.doctor_status = DoctorStatus::Failed;
                        self.doctor_error = Some(if detail.is_empty() {
                            code
                        } else {
                            format!("{code}: {detail}")
                        });
                    }
                }
                Response::none()
            }
            Event::DoctorFixRequested {
                path,
                expected_sha256,
            } => {
                let Some(report) = self.doctor.as_ref() else {
                    return Response::refuse(RefusalCode::DoctorFixUnavailable);
                };
                let Some(preview) = report.previews.iter().find(|preview| {
                    preview.file == path
                        && preview.expected_sha256 == expected_sha256
                        && preview.changed
                }) else {
                    return Response::refuse(RefusalCode::DoctorFixUnavailable);
                };
                let file = preview.file.clone();
                if !self.doctor_format_available() {
                    return Response::refuse(RefusalCode::DoctorFixUnavailable);
                }
                let Some(layout) = self.discovery.as_ref().map(|found| found.layout.clone()) else {
                    return Response::refuse(RefusalCode::DoctorFixUnavailable);
                };
                self.reset_doctor_fix();
                let attempt = self.doctor_fix.attempt;
                self.doctor_fix = DoctorFix {
                    state: DoctorFixState::Pending,
                    attempt,
                    file: Some(file),
                    ..DoctorFix::default()
                };
                Response::intent(Intent::BuildDoctorFix {
                    attempt,
                    layout,
                    path,
                    expected_sha256,
                })
            }
            Event::DoctorFixBuilt { attempt, plan } => {
                if attempt != self.doctor_fix.attempt
                    || self.doctor_fix.state != DoctorFixState::Pending
                {
                    return Response::none();
                }
                self.doctor_fix.plan = Some(plan);
                self.doctor_fix.state = DoctorFixState::Ready;
                Response::none()
            }
            Event::DoctorFixFailed {
                attempt,
                code,
                detail,
            } => {
                if attempt != self.doctor_fix.attempt {
                    return Response::none();
                }
                self.doctor_fix.plan = None;
                self.doctor_fix.validation = None;
                self.doctor_fix.reviewed = false;
                self.doctor_fix.error = Some(if detail.is_empty() {
                    code.as_str().to_string()
                } else {
                    format!("{}: {detail}", code.as_str())
                });
                self.doctor_fix.state = match code {
                    DoctorFixFailure::StaleCandidate => DoctorFixState::Stale,
                    DoctorFixFailure::ValidationUnavailable => {
                        DoctorFixState::ValidationUnavailable
                    }
                    _ => DoctorFixState::Failed,
                };
                Response::none()
            }
            Event::DoctorFixReviewed => {
                if self.doctor_fix.state == DoctorFixState::Ready {
                    self.doctor_fix.reviewed = true;
                }
                Response::none()
            }
            Event::DoctorFixValidationRequested => {
                if self.doctor_fix.state != DoctorFixState::Ready || !self.doctor_fix.reviewed {
                    return Response::refuse(if self.doctor_fix.reviewed {
                        RefusalCode::DoctorFixNotValidated
                    } else {
                        RefusalCode::DoctorFixNotReviewed
                    });
                }
                self.doctor_fix.state = DoctorFixState::Validating;
                Response::intent(Intent::ValidateDoctorFix {
                    attempt: self.doctor_fix.attempt,
                })
            }
            Event::DoctorFixValidated { attempt, report } => {
                if attempt != self.doctor_fix.attempt
                    || self.doctor_fix.state != DoctorFixState::Validating
                {
                    return Response::none();
                }
                let success = report.success;
                self.doctor_fix.validation = Some(report);
                self.doctor_fix.state = if success {
                    DoctorFixState::Validated
                } else {
                    DoctorFixState::ValidationFailed
                };
                Response::none()
            }
            Event::DoctorFixApplyRequested => {
                if self.doctor_fix.state != DoctorFixState::Validated {
                    return Response::refuse(RefusalCode::DoctorFixNotValidated);
                }
                if !self.doctor_fix.reviewed {
                    return Response::refuse(RefusalCode::DoctorFixNotReviewed);
                }
                self.doctor_fix.state = DoctorFixState::Applying;
                Response::intent(Intent::ApplyDoctorFix {
                    attempt: self.doctor_fix.attempt,
                })
            }
            Event::DoctorFixApplied { attempt, result } => {
                if attempt != self.doctor_fix.attempt
                    || self.doctor_fix.state != DoctorFixState::Applying
                {
                    return Response::none();
                }
                match result {
                    ApplyResult::Applied { .. } => {
                        self.doctor_fix.state = DoctorFixState::Applied;
                        self.doctor_fix.error = None;
                        // The file changed; the preview and its hash are stale.
                        self.doctor = None;
                        self.doctor_status = DoctorStatus::Idle;
                        self.doctor_attempt = self.doctor_attempt.saturating_add(1);
                    }
                    ApplyResult::Failed { message } => {
                        self.doctor_fix.state = DoctorFixState::Failed;
                        self.doctor_fix.error = Some(message);
                    }
                }
                Response::none()
            }
            Event::MigrationTargetRequested => {
                self.step = Step::Migration;
                self.migration = MigrationState {
                    stage: MigrationStage::TargetLoading,
                    ..MigrationState::default()
                };
                Response::intent(Intent::LoadTargetProfile)
            }
            Event::MigrationTargetLoaded { result } => {
                self.step = Step::Migration;
                match result {
                    Ok(profile) => {
                        self.migration.target = Some(profile);
                        self.migration.stage = MigrationStage::TargetLoaded;
                        self.migration.error = None;
                    }
                    Err(error) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(error);
                    }
                }
                self.migration.comparison = None;
                self.migration.plan = None;
                Response::none()
            }
            Event::MigrationSourceRequested { path } => {
                self.step = Step::Migration;
                self.migration.stage = MigrationStage::SourceLoading;
                self.migration.source = None;
                self.migration.comparison = None;
                self.migration.plan = None;
                self.migration.error = None;
                Response::intent(Intent::LoadSourceProfile { path })
            }
            Event::MigrationSourceLoaded { result } => {
                self.step = Step::Migration;
                match result {
                    Ok(profile) => {
                        self.migration.source = Some(profile);
                        self.migration.stage = MigrationStage::SourceLoaded;
                        self.migration.error = None;
                    }
                    Err(error) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(error);
                    }
                }
                self.migration.comparison = None;
                self.migration.plan = None;
                Response::none()
            }
            Event::MigrationCompareRequested => {
                self.step = Step::Migration;
                let (Some(target), Some(source)) = (
                    self.migration.target.as_ref(),
                    self.migration.source.as_ref(),
                ) else {
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("target and source profiles are required".into());
                    return Response::none();
                };
                let target_input = ProfileInput {
                    role: Role::Target,
                    label: "target".to_string(),
                    profile: target,
                };
                let source_input = ProfileInput {
                    role: Role::Source,
                    label: "source".to_string(),
                    profile: source,
                };
                self.migration.comparison = Some(compare(&source_input, &target_input));
                self.migration.plan = None;
                self.migration.stage = MigrationStage::Compared;
                self.migration.error = None;
                Response::none()
            }
            Event::MigrationPlanRequested => {
                self.step = Step::Migration;
                let (Some(target), Some(source)) = (
                    self.migration.target.as_ref(),
                    self.migration.source.as_ref(),
                ) else {
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("target and source profiles are required".into());
                    return Response::none();
                };
                if self.migration.comparison.is_none() {
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("compare the profiles before planning".into());
                    return Response::none();
                }
                let source_input = ProfileInput {
                    role: Role::Source,
                    label: "source".to_string(),
                    profile: source,
                };
                let target_input = ProfileInput {
                    role: Role::Target,
                    label: "target".to_string(),
                    profile: target,
                };
                match plan(&source_input, &target_input) {
                    Ok(plan) if plan.verify_digest() => {
                        self.migration.plan = Some(plan);
                        self.migration.stage = MigrationStage::Planned;
                        self.migration.error = None;
                    }
                    Ok(_) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error =
                            Some("migration plan digest verification failed".into());
                    }
                    Err(error) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(error.to_string());
                    }
                }
                Response::none()
            }
            Event::MigrationStepsDeclineRequested { ids } => {
                self.step = Step::Migration;
                let Some(current) = self.migration.plan.take() else {
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("no migration plan to decline".into());
                    return Response::none();
                };
                if !current.verify_digest() {
                    self.migration.plan = Some(current);
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("migration plan digest verification failed".into());
                    return Response::none();
                }
                let mut unique: Vec<String> = Vec::new();
                for id in ids {
                    if !unique.contains(&id) {
                        unique.push(id);
                    }
                }
                let mut step_ids = Vec::with_capacity(unique.len());
                for id in &unique {
                    let Some(step) = current.steps().iter().find(|step| step.id().as_str() == id)
                    else {
                        self.migration.plan = Some(current);
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(format!("unknown migration step id: {id}"));
                        return Response::none();
                    };
                    step_ids.push(step.id().clone());
                }
                match with_declined(current, &step_ids) {
                    Ok(plan) if plan.verify_digest() => {
                        self.migration.plan = Some(plan);
                        self.migration.stage = MigrationStage::Planned;
                        self.migration.error = None;
                    }
                    Ok(_) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error =
                            Some("migration plan digest verification failed".into());
                    }
                    Err(error) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(error.to_string());
                    }
                }
                Response::none()
            }
            Event::MigrationStepsDeclined { ids } => {
                self.step = Step::Migration;
                let Some(current) = self.migration.plan.take() else {
                    self.migration.stage = MigrationStage::Failed;
                    self.migration.error = Some("no migration plan to decline".into());
                    return Response::none();
                };
                match with_declined(current, &ids) {
                    Ok(plan) if plan.verify_digest() => {
                        self.migration.plan = Some(plan);
                        self.migration.stage = MigrationStage::Planned;
                        self.migration.error = None;
                    }
                    Ok(_) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error =
                            Some("migration plan digest verification failed".into());
                    }
                    Err(error) => {
                        self.migration.stage = MigrationStage::Failed;
                        self.migration.error = Some(error.to_string());
                    }
                }
                Response::none()
            }
            Event::StepRequested(step) => {
                if step == Step::Doctor {
                    return self.handle(Event::DoctorRequested);
                }
                if self.doctor_fix.state != DoctorFixState::None {
                    self.reset_doctor_fix();
                }
                if step == Step::Confirm {
                    // Navigation must not be a way around the review gate.
                    return self.handle(Event::ConfirmationRequested);
                }
                self.step = step;
                Response::none()
            }
        }
    }

    /// Ownership must be known before an explicit operation is accepted.
    ///
    /// `Invalid` is fail-closed: no add, no remove, no plan. `Absent` is a
    /// legitimate editable state with an empty managed set; `NotApplicable` is a
    /// layout this application may not edit, never an absent sidecar.
    fn inventory_guard(&self) -> Result<(), RefusalCode> {
        if !self.editable() {
            return Err(RefusalCode::LayoutNotEditable);
        }
        match &self.inventory {
            InventoryState::Loaded(Inventory::Valid(_) | Inventory::Absent) => Ok(()),
            InventoryState::Loaded(Inventory::Invalid(_)) => Err(RefusalCode::InventoryInvalid),
            InventoryState::NotApplicable => Err(RefusalCode::LayoutNotEditable),
            InventoryState::Unknown | InventoryState::Pending => Err(RefusalCode::InventoryPending),
        }
    }

    /// Keep both explicit sets keyed, sorted and free of duplicates.
    fn normalize_sets(&mut self) {
        self.additions.sort_unstable();
        self.additions.dedup();
        self.removals.sort_unstable();
        self.removals.dedup();
    }

    /// An explicit change makes every derived fact stale.
    fn invalidate_selection(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.plan = None;
        self.plan_state = PlanState::None;
        self.validation = None;
        self.validation_attempt = 0;
        self.validation_done = None;
        self.review = ReviewState::NotReviewed;
        self.confirmed_for = None;
        self.applied_current = false;
    }

    /// True when the user has confirmed this exact revision (used by the adapter
    /// to double-check before writing).
    #[must_use]
    pub fn confirmed_for(&self) -> Option<u64> {
        self.confirmed_for
    }
}

/// Build a notice from the shipped catalogue, when it is available.
fn notice_for_attr(code: NoticeCode, attr: &str) -> Option<Notice> {
    Catalog::builtin()
        .ok()
        .map(|catalog| notice_for(&catalog, code, attr))
}

/// True when `attr` is an entry in the compiled curated catalogue.
///
/// The GUI's Add control only offers curated hits; this is the defensive check
/// for a hand-sent event. The full Nixpkgs tier is CLI-only and never becomes a
/// GUI package source.
fn is_curated(attr: &str) -> bool {
    nhs_core::catalog::Catalog::builtin()
        .is_ok_and(|catalog| catalog.entries().iter().any(|entry| entry.attr == attr))
}

/// What makes two layouts "the same configuration" for plan validity.
///
/// Every field that decides *where* a plan is written or *what* it is validated
/// against belongs here: the kind, the main file, the flake attribute (the target
/// `homeConfigurations.<attr>`), the NixOS host/user pair, and the profile
/// directory. Missing one would let a re-discovery that changes the target keep a
/// plan built for the old one.
#[derive(Debug, PartialEq, Eq)]
struct LayoutIdentity {
    kind: &'static str,
    main_file: Option<PathBuf>,
    attr: Option<String>,
    host: Option<String>,
    user: Option<String>,
    profile_dir: Option<PathBuf>,
}

impl App {
    fn reset_doctor_fix(&mut self) {
        let attempt = self.doctor_fix.attempt.saturating_add(1);
        self.doctor_fix = DoctorFix {
            attempt,
            ..DoctorFix::default()
        };
    }
}

fn doctor_partial_status(report: &DoctorReport) -> DoctorStatus {
    if report
        .files
        .iter()
        .any(|file| matches!(file.state, nhs_core::doctor::FileCheckState::Skipped { ref code, .. } if code == "budget_exhausted"))
    {
        return DoctorStatus::BudgetExhausted;
    }
    if report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "output_truncated")
    {
        return DoctorStatus::OutputTruncated;
    }
    if report.tools.iter().any(|tool| {
        matches!(
            tool.run,
            nhs_core::doctor::ToolRunState::UnsupportedOutput { .. }
        )
    }) {
        return DoctorStatus::UnsupportedOutput;
    }
    for tool in &report.tools {
        if let nhs_core::doctor::ToolRunState::ToolError { code, .. } = &tool.run {
            return match code.as_str() {
                "format_error" => DoctorStatus::FormatError,
                "bad_output" => DoctorStatus::BadOutput,
                _ => DoctorStatus::ToolError,
            };
        }
    }
    DoctorStatus::Partial
}

fn layout_identity(layout: &Layout) -> LayoutIdentity {
    let mut identity = LayoutIdentity {
        kind: layout.kind(),
        main_file: layout.main_file().map(std::path::Path::to_path_buf),
        attr: None,
        host: None,
        user: None,
        profile_dir: None,
    };
    match layout {
        Layout::FlakeHome { attr, .. } => identity.attr = Some(attr.clone()),
        Layout::FlakeNixos { host, user, .. } => {
            identity.host = Some(host.clone());
            identity.user = Some(user.clone());
        }
        Layout::ProfileOnly { profile_dir, .. } => {
            identity.profile_dir = Some(profile_dir.clone());
        }
        Layout::ClassicHome { .. } | Layout::Unknown { .. } => {}
    }
    identity
}

/// Proof that the review gate was satisfied. Not constructible outside this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ApplyTicket(());

/// One thing the user did, or one thing that came back from the world.
#[derive(Debug, Clone)]
pub enum Event {
    /// The user (or the window at start-up) asks for detection to run.
    DiscoverRequested,
    Discovered(Discovery),
    /// `None` means the layout has no NHS sidecar concept; `Some` carries the
    /// three-state read. Only accepted while a read is pending.
    InventoryRead(Option<Inventory>),
    DiscoveryFailed(String),
    SearchSubmitted {
        query: String,
        filters: Filters,
        page: usize,
        per_page: usize,
    },
    SearchResults {
        hits: Vec<PackageHit>,
        total: usize,
        page: usize,
        pages: usize,
    },
    /// Add one curated candidate by exact attribute. Not a toggle: a second add
    /// is a no-op that still invalidates, and removing is its own event.
    PackageAdded(String),
    /// Remove one managed attribute from the NHS-managed block. Never uninstalls
    /// anything and never names an attribute outside the inventory.
    PackageRemoved(String),
    SettingAdded(Setting),
    SettingRemoved(String),
    PlanRequested,
    PlanBuilt {
        revision: u64,
        plan: Plan,
    },
    PlanFailed {
        revision: u64,
        kind: PlanFailureKind,
        message: String,
        /// The fresh inventory, when the adapter could read one. It replaces the
        /// snapshot before the refusal is shown.
        inventory: Option<Inventory>,
    },
    ValidationRequested,
    ValidationFinished {
        revision: u64,
        attempt: u64,
        report: ValidationReport,
    },
    DiffReviewed,
    ConfirmationRequested,
    ApplyConfirmed,
    ConfirmationCancelled,
    ApplyFinished {
        revision: u64,
        result: ApplyResult,
    },
    LogLine {
        stream: LogStream,
        text: String,
    },
    Progress(String),
    HistoryRequested,
    FlakeRequested,
    FlakeLoaded {
        attempt: u64,
        snapshot: Option<Box<FlakeSnapshot>>,
    },
    DoctorRequested,
    DoctorFinished {
        attempt: u64,
        result: DoctorResult,
    },
    DoctorFixRequested {
        path: PathBuf,
        expected_sha256: Sha256,
    },
    DoctorFixBuilt {
        attempt: u64,
        plan: Plan,
    },
    DoctorFixFailed {
        attempt: u64,
        code: DoctorFixFailure,
        detail: String,
    },
    DoctorFixReviewed,
    DoctorFixValidationRequested,
    DoctorFixValidated {
        attempt: u64,
        report: ValidationReport,
    },
    DoctorFixApplyRequested,
    DoctorFixApplied {
        attempt: u64,
        result: ApplyResult,
    },
    HistoryLoaded {
        generations: Vec<GenerationSummary>,
        snapshots: Vec<SnapshotSummary>,
        snapshots_error: Option<String>,
        cross_check: GenerationCrossCheck,
    },
    MigrationTargetRequested,
    MigrationTargetLoaded {
        result: Result<MachineProfileV1, String>,
    },
    MigrationSourceRequested {
        path: PathBuf,
    },
    MigrationSourceLoaded {
        result: Result<MachineProfileV1, String>,
    },
    MigrationCompareRequested,
    MigrationPlanRequested,
    MigrationStepsDeclineRequested {
        ids: Vec<String>,
    },
    MigrationStepsDeclined {
        ids: Vec<StepId>,
    },
    StepRequested(Step),
}
