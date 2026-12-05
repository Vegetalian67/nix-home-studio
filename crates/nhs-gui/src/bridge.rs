//! The JSON contract between the Rust state machine and the web UI.
//!
//! Everything the front end may know about comes through [`UiState`]; everything
//! it may ask for comes through [`event_from_json`] → `nhs_app::Event`. The front
//! end never sends an intent, a revision or a safety decision — those stay in
//! `nhs-app`, which is why the UI cannot bypass the review/validation gate.

use nhs_app::{
    App, ApplyState, DoctorFixState, Event, GenerationCrossCheck, InventoryState, LogStream,
    MigrationStage, Notice, PlanState, ReviewState, Step,
};
use nhs_core::doctor::DoctorReport;
use nhs_core::edit::Plan;
use nhs_core::flake::FlakeSnapshot;
use nhs_core::machine_profile::MachineProfileV1;
use nhs_core::migration::{profile_digest_available, ComparisonV1, MigrationPlanV1};
use nhs_core::module::Inventory;
use nhs_core::profile::{Fact, PackageInventory};
use nhs_core::validation::ValidationReport;
use nhs_core::Sha256;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

/// Bumped whenever the shape below changes incompatibly. The front end refuses to
/// render a version it does not know instead of showing half a state.
pub const STATE_VERSION: u32 = 9;

pub const APP_NAME: &str = "Nix Home Studio";
pub const APP_IDENTIFIER: &str = "dev.local.nhs.studio";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Serialize)]
pub struct UiState {
    pub version: u32,
    pub app: AppInfo,
    pub step: &'static str,
    pub switch: SwitchInfo,
    pub discovery: Option<DiscoveryInfo>,
    pub discovery_error: Option<Failure>,
    /// NHS-managed packages, read-only. `None` when the layout has no sidecar
    /// concept or the first read has not finished; never an empty stand-in for
    /// `Absent`.
    pub inventory: Option<InventoryView>,
    /// What this build can actually do. `false` here is the honest answer for
    /// M6.3: the screens exist in the navigation but are disabled.
    pub capabilities: Capabilities,
    /// Explicit curated additions, sorted by exact attribute.
    pub additions: Vec<String>,
    /// Explicit removals from the managed block, sorted by exact attribute.
    pub removals: Vec<String>,
    /// The desired set from the current snapshot, for display only. The plan is
    /// rebuilt from a fresh read and never from this list.
    pub desired: Vec<String>,
    /// Conflict explanations for the current package screen. Read-only.
    pub notices: Vec<NoticeView>,
    /// Why the apply button is not ready, as a code plus the engine's wording.
    pub readiness: Option<Readiness>,
    /// The background job, while one runs. `None` means the window may dispatch.
    pub busy: Option<BusyInfo>,
    pub catalog: CatalogView,
    pub plan: Option<PlanView>,
    pub validation: Option<ValidationView>,
    pub reviewed: bool,
    pub apply: ApplyView,
    pub log: LogView,
    pub history: Option<HistoryView>,
    /// Static M8 flake facts; `None` when this layout has no flake root.
    pub flake: Option<FlakeSnapshot>,
    /// Read-only M9 Doctor state and report.
    pub doctor: Option<DoctorView>,
    pub doctor_fix: Option<DoctorFixView>,
    /// Read-only M11 migration state. Raw profiles stay in the app; this view
    /// carries summaries and plan decision data only.
    pub migration: Option<MigrationView>,
}

#[derive(Debug, Serialize)]
pub struct DoctorView {
    /// Stable GUI state code from the design.
    pub state: &'static str,
    pub attempt: u64,
    pub has_root: bool,
    pub format_available: bool,
    pub error: Option<String>,
    pub report: Option<DoctorReport>,
}

#[derive(Debug, Serialize)]
pub struct DoctorFixView {
    pub state: &'static str,
    pub attempt: u64,
    pub file: Option<String>,
    pub reviewed: bool,
    pub error: Option<String>,
    pub plan: Option<PlanView>,
    pub validation: Option<ValidationView>,
}

#[derive(Debug, Serialize)]
pub struct MigrationView {
    pub stage: &'static str,
    pub target: Option<ProfileSummary>,
    pub source: Option<ProfileSummary>,
    pub comparison: Option<ComparisonV1>,
    pub plan: Option<MigrationPlanView>,
    pub error: Option<String>,
}

/// Deliberately a summary: no raw profile, absolute path, user, or backup data.
#[derive(Debug, Serialize)]
pub struct ProfileSummary {
    pub format: &'static str,
    pub version: u32,
    pub arch: Option<String>,
    pub distribution: Option<String>,
    pub nix_version: Option<String>,
    pub home_manager_version: Option<String>,
    pub packages: usize,
    pub nix_profile_packages: usize,
    pub unknowns: usize,
    pub digest_available: bool,
}

/// The plan itself is the decision data; `digest_valid` is computed in Rust so
/// the front end never has to trust its own digest implementation.
#[derive(Debug, Serialize)]
pub struct MigrationPlanView {
    #[serde(flatten)]
    pub plan: MigrationPlanV1,
    pub digest_valid: bool,
}

#[derive(Debug, Serialize)]
pub struct CatalogView {
    pub query: String,
    pub total: usize,
    pub page: usize,
    pub pages: usize,
    pub per_page: usize,
    pub searched: bool,
    pub hits: Vec<HitView>,
}

/// The read-only managed inventory. `state` is `valid`, `absent` or `invalid`;
/// `detail` is the engine's wording for `invalid`, shown verbatim.
#[derive(Debug, Serialize)]
pub struct InventoryView {
    pub state: &'static str,
    pub packages: Vec<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HitView {
    pub attr: String,
    pub name: String,
    pub description: String,
    pub category: Option<String>,
    pub license: Option<String>,
    /// True when this attr is in the explicit addition set. The UI offers Add
    /// and, when already added, Undo add; it never sends a toggle.
    pub added: bool,
    /// True when the snapshot lists this attr as managed. The UI shows the
    /// state instead of an Add control, so a click cannot dispatch a no-op
    /// that invalidates the current plan.
    pub managed: bool,
    /// True when this attr is in the explicit removal set. The UI offers
    /// Restore, which cancels the removal.
    pub removed: bool,
}

#[derive(Debug, Serialize)]
pub struct NoticeView {
    pub code: &'static str,
    pub attr: String,
    pub name: Option<String>,
    pub related_attrs: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct PlanView {
    /// `none`, `pending`, `ready` or `failed`.
    pub state: &'static str,
    /// Present when `state` is `failed`: a stable code for translation plus the
    /// engine's own wording.
    pub error: Option<Failure>,
    pub notes: Vec<String>,
    pub files: Vec<FileView>,
}

#[derive(Debug, Serialize)]
pub struct FileView {
    pub path: String,
    /// `create` or `replace`.
    pub kind: &'static str,
    pub added: usize,
    pub removed: usize,
    pub diff: String,
    pub noop: bool,
}

#[derive(Debug, Serialize)]
pub struct ValidationView {
    pub success: bool,
    pub command: String,
    pub millis: u128,
    /// Stable code from `ErrorKind::label()`, plus its English label.
    pub kind: Option<DiagnosisView>,
    pub summary: Option<String>,
    pub hint: Option<&'static str>,
    pub location: Option<String>,
    pub scratch: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DiagnosisView {
    pub code: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ApplyView {
    /// `idle`, `running`, `applied` or `failed`.
    pub state: &'static str,
    pub snapshot: Option<String>,
    pub written: Vec<String>,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LogView {
    pub status: Option<String>,
    pub lines: Vec<LogLineView>,
}

#[derive(Debug, Serialize)]
pub struct LogLineView {
    /// `stdout`, `stderr` or `status`.
    pub stream: &'static str,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub reason_code: &'static str,
    pub reason: &'static str,
    pub generations: Vec<GenerationView>,
    pub snapshots: Vec<SnapshotView>,
    pub snapshots_error: Option<String>,
    pub cross_check: CrossCheckView,
}

#[derive(Debug, Serialize)]
pub struct CrossCheckView {
    pub state: &'static str,
    pub ids: Vec<u32>,
    pub current: Option<u32>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GenerationView {
    pub id: Option<u32>,
    pub link: String,
    pub target: Option<String>,
    /// True for the candidate/current generation; see `current_source`.
    pub current: bool,
    /// `symlink`, `fallback-highest`, or `absent`.
    pub current_source: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SnapshotView {
    pub id: String,
    pub created: u64,
    pub outcome: String,
    pub files: usize,
}

/// The job the worker is running. `attempt` is 0 for apply, which has no retry
/// counter of its own.
#[derive(Debug, Serialize)]
pub struct BusyInfo {
    pub kind: &'static str,
    pub revision: u64,
    pub attempt: u64,
}

/// Which job the cancelled request was bound to, so the UI can tell a stale
/// acknowledgement from a current one.
#[derive(Debug, Serialize)]
pub struct CancelAck {
    pub job: u64,
}

/// The kinds of background job. Kept as a list so the i18n check can derive the
/// `action_*` keys the UI needs for `busy` errors.
pub const JOB_KINDS: [&str; 7] = [
    "validation",
    "apply",
    "profile",
    "doctor",
    "doctor_fix_build",
    "doctor_fix_validate",
    "doctor_fix_apply",
];

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub identifier: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SwitchInfo {
    pub available: bool,
    /// Stable key (`switch_disabled`); the UI translates it.
    pub reason_code: &'static str,
    /// The engine's English sentence, kept as a fallback for logs and new codes.
    pub reason: &'static str,
}

/// A failure with a stable code and a raw detail. The code is translated by the
/// UI; the detail (an OS message, a step name, an offending token) is shown
/// verbatim and never needs translating.
#[derive(Debug, Serialize)]
pub struct Failure {
    pub code: &'static str,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct Readiness {
    pub code: &'static str,
    pub message: &'static str,
}

#[derive(Debug, Serialize)]
pub struct DiscoveryInfo {
    /// `classic-home`, `flake-home`, `flake-nixos`, `profile-only` or `unknown`.
    pub kind: &'static str,
    pub editable: bool,
    pub root: Option<String>,
    pub main_file: Option<String>,
    /// `homeConfigurations.<user>` attribute for a flake-home layout.
    pub flake_attr: Option<String>,
    /// Whether the flake text references `home.nix`; `None` when no flake was read.
    pub flake_references_home_nix: Option<bool>,
    pub generations: usize,
    /// Why the layout is `unknown`, or `None` for a recognised layout. This is
    /// the engine's own wording and is shown verbatim; the UI does not invent a
    /// second diagnosis.
    pub reason: Option<String>,
    /// Id of the generation resolved from the `home-manager` profile link. When
    /// that link is missing or cannot be matched, the core falls back to the
    /// highest generation id; the UI must label that value as inferred rather
    /// than confirmed, because the highest id is not proof of the active
    /// generation.
    pub current_generation: Option<u32>,
    /// Link path for `current_generation`, for display. It is the per-generation
    /// link, not the `home-manager` profile symlink.
    pub current_generation_link: Option<String>,
}

/// A capability set is naturally several booleans; splitting it would make the
/// JSON harder to read for no gain.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Serialize)]
pub struct Capabilities {
    pub catalog: bool,
    pub plan: bool,
    pub validate: bool,
    pub apply: bool,
    pub flake: bool,
    pub doctor: bool,
    pub migration: bool,
}

/// A failure the UI can show as-is. Never a bare string: the code is stable, the
/// message is for the person, the hint says what to do about it.
#[derive(Debug, Serialize)]
pub struct BridgeError {
    pub code: &'static str,
    /// Stable detail key or raw text (the action's name, an unknown token, an OS
    /// message). The UI translates what it knows and shows the rest verbatim.
    pub detail: Option<String>,
    pub message: String,
    pub hint: &'static str,
}

impl BridgeError {
    #[must_use]
    pub fn bad_event(message: impl Into<String>) -> Self {
        Self {
            code: "bad_event",
            detail: Some(message.into()),
            message: "The interface sent an event the application does not understand.".to_string(),
            hint: "This is a bug in the interface, not something you did.",
        }
    }

    /// The state machine refused the request; the stable refusal code travels as
    /// the detail so the UI can explain it.
    #[must_use]
    pub fn refused(code: &str) -> Self {
        Self {
            code: "refused",
            detail: Some(code.to_string()),
            message: format!("The application refused this action ({code})."),
            hint: "The reason is shown with the action it belongs to.",
        }
    }

    #[must_use]
    pub fn busy(kind: &str) -> Self {
        Self {
            code: "busy",
            detail: Some(kind.to_string()),
            message: format!("A background job ({kind}) is still running."),
            hint: "Wait for it to finish, or cancel it first.",
        }
    }

    /// The job exists but cannot be interrupted (applies write without reading the
    /// cancellation token).
    #[must_use]
    pub fn cancel_unsupported(kind: &str) -> Self {
        Self {
            code: "cancel_unavailable",
            detail: Some(kind.to_string()),
            message: format!("A running {kind} cannot be cancelled."),
            hint: "This step is short and finishes on its own; nothing is left half-written.",
        }
    }

    #[must_use]
    pub fn cancel_unavailable() -> Self {
        Self {
            code: "cancel_unavailable",
            detail: None,
            message: "Cancel is not implemented in this build.".to_string(),
            hint: "No long-running operation exists yet, so nothing was cancelled.",
        }
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "internal",
            detail: Some(message.into()),
            message: "The application hit an internal error.".to_string(),
            hint: "Restart the application. If it happens again, report it with this message.",
        }
    }
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {} — {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for BridgeError {}

/// Parse one event from the web layer.
///
/// The whole event set is accepted here so that the contract is stable for M6.4;
/// what this *build* refuses is decided in `Service::dispatch`, where the refusal
/// can also promise that nothing was executed.
///
/// # Errors
/// Returns [`BridgeError`] with code `bad_event` when the payload is not an object,
/// has no `kind`, or names something unknown.
#[allow(clippy::too_many_lines)]
pub fn event_from_json(value: &Value) -> Result<Event, BridgeError> {
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| BridgeError::bad_event("Event without a `kind`."))?;
    match kind {
        "discover" => Ok(Event::DiscoverRequested),
        "search" => Ok(Event::SearchSubmitted {
            query: value
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            filters: nhs_core::catalog::Filters::default(),
            page: value
                .get("page")
                .and_then(Value::as_u64)
                .and_then(|page| usize::try_from(page).ok())
                .unwrap_or(1),
            per_page: 20,
        }),
        "add" => value
            .get("attr")
            .and_then(Value::as_str)
            .map(|attr| Event::PackageAdded(attr.to_string()))
            .ok_or_else(|| BridgeError::bad_event("`add` without `attr`.")),
        "remove" => value
            .get("attr")
            .and_then(Value::as_str)
            .map(|attr| Event::PackageRemoved(attr.to_string()))
            .ok_or_else(|| BridgeError::bad_event("`remove` without `attr`.")),
        "plan" => Ok(Event::PlanRequested),
        "validate" => Ok(Event::ValidationRequested),
        "reviewed" => Ok(Event::DiffReviewed),
        "confirm" => Ok(Event::ConfirmationRequested),
        "apply" => Ok(Event::ApplyConfirmed),
        "cancel" => Ok(Event::ConfirmationCancelled),
        "history" => Ok(Event::HistoryRequested),
        "flake" => Ok(Event::FlakeRequested),
        "doctor" => Ok(Event::DoctorRequested),
        "migration_target" => Ok(Event::MigrationTargetRequested),
        "migration_source" => {
            let path = value
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .ok_or_else(|| BridgeError::bad_event("`migration_source` without `path`."))?;
            Ok(Event::MigrationSourceRequested {
                path: PathBuf::from(path),
            })
        }
        "migration_compare" => Ok(Event::MigrationCompareRequested),
        "migration_plan" => Ok(Event::MigrationPlanRequested),
        "migration_decline" => {
            let raw = value
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(|| BridgeError::bad_event("`migration_decline` without `ids`."))?;
            let ids = raw
                .iter()
                .map(|id| {
                    id.as_str().map(str::to_string).ok_or_else(|| {
                        BridgeError::bad_event("`migration_decline` ids must be strings.")
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Event::MigrationStepsDeclineRequested { ids })
        }
        "doctor_format" => {
            let path = value
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| BridgeError::bad_event("`doctor_format` without `path`."))?;
            let hash = value
                .get("hash")
                .and_then(Value::as_str)
                .and_then(Sha256::parse_hex)
                .ok_or_else(|| BridgeError::bad_event("`doctor_format` without a valid hash."))?;
            Ok(Event::DoctorFixRequested {
                path: PathBuf::from(path),
                expected_sha256: hash,
            })
        }
        "doctor_fix_reviewed" => Ok(Event::DoctorFixReviewed),
        "doctor_fix_validate" => Ok(Event::DoctorFixValidationRequested),
        "doctor_fix_apply" => Ok(Event::DoctorFixApplyRequested),
        "step" => {
            let step = match value.get("step").and_then(Value::as_str) {
                Some("discover") => Step::Discover,
                Some("catalog") => Step::Catalog,
                Some("plan") => Step::Plan,
                Some("validation") => Step::Validation,
                Some("confirm") => Step::Confirm,
                Some("log") => Step::BuildLog,
                Some("history") => Step::History,
                Some("flake") => Step::Flake,
                Some("doctor") => Step::Doctor,
                Some("migration") => Step::Migration,
                other => {
                    return Err(BridgeError::bad_event(format!("Unknown step {other:?}.")));
                }
            };
            Ok(Event::StepRequested(step))
        }
        other => Err(BridgeError::bad_event(format!(
            "Unknown event kind {other:?}."
        ))),
    }
}

/// A snapshot of everything the UI renders. Read-only by construction: it only
/// borrows from the state machine.
#[must_use]
pub fn state_of(app: &App) -> UiState {
    UiState {
        version: STATE_VERSION,
        app: AppInfo {
            name: APP_NAME,
            version: APP_VERSION,
            identifier: APP_IDENTIFIER,
        },
        step: step_name(app.step()),
        switch: SwitchInfo {
            available: app.switch_available(),
            reason_code: app.switch_reason_code(),
            reason: app.switch_reason(),
        },
        discovery: discovery_view(app),
        discovery_error: app.discovery_error().map(|detail| Failure {
            code: "discovery_failed",
            detail: detail.to_string(),
        }),
        inventory: inventory_view(app),
        capabilities: Capabilities {
            // The backend implements all four; whether the window renders them is
            // a front-end concern, kept out of this contract on purpose.
            catalog: true,
            plan: true,
            validate: true,
            apply: true,
            flake: app.flake_available(),
            doctor: app.doctor_available(),
            migration: true,
        },
        additions: app.additions().to_vec(),
        removals: app.removals().to_vec(),
        desired: app.desired_packages(),
        notices: app.notices().into_iter().map(notice_view).collect(),
        readiness: app.apply_readiness().err().map(|refusal| Readiness {
            code: refusal.code(),
            message: refusal.message(),
        }),
        busy: None,
        catalog: catalog_view(app),
        plan: plan_view(app),
        validation: validation_view(app),
        reviewed: matches!(app.review(), ReviewState::Acknowledged { .. }),
        apply: apply_view(app),
        log: log_view(app),
        history: history_view(app),
        flake: app.flake().cloned(),
        doctor: Some(DoctorView {
            state: app.doctor_status().state_code(),
            attempt: app.doctor_attempt(),
            has_root: app.doctor_available(),
            format_available: app.doctor_format_available(),
            error: app.doctor_error().map(str::to_string),
            report: app.doctor().cloned(),
        }),
        doctor_fix: if app.doctor_fix().state == DoctorFixState::None {
            None
        } else {
            Some(DoctorFixView {
                state: app.doctor_fix().state.state_code(),
                attempt: app.doctor_fix().attempt,
                file: app
                    .doctor_fix()
                    .file
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                reviewed: app.doctor_fix().reviewed,
                error: app.doctor_fix().error.clone(),
                plan: app.doctor_fix().plan.as_ref().map(plan_view_for),
                validation: app
                    .doctor_fix()
                    .validation
                    .as_ref()
                    .map(validation_view_for),
            })
        },
        migration: migration_view(app),
    }
}

fn migration_view(app: &App) -> Option<MigrationView> {
    let migration = app.migration();
    if migration.stage == MigrationStage::Idle
        && migration.target.is_none()
        && migration.source.is_none()
        && migration.comparison.is_none()
        && migration.plan.is_none()
    {
        return None;
    }
    Some(MigrationView {
        stage: migration.stage.state_code(),
        target: migration.target.as_ref().map(profile_summary),
        source: migration.source.as_ref().map(profile_summary),
        comparison: migration.comparison.clone(),
        plan: migration
            .plan
            .as_ref()
            .map(|plan| migration_plan_view(plan.clone())),
        error: migration.error.clone(),
    })
}

fn migration_plan_view(plan: MigrationPlanV1) -> MigrationPlanView {
    let digest_valid = plan.verify_digest();
    MigrationPlanView { plan, digest_valid }
}

fn profile_summary(profile: &MachineProfileV1) -> ProfileSummary {
    let base = profile.base();
    let packages = match base.packages() {
        PackageInventory::Known { packages } => packages.len(),
        PackageInventory::Absent
        | PackageInventory::NotApplicable
        | PackageInventory::Invalid { .. }
        | PackageInventory::Unknown { .. } => 0,
    };
    let nix_profile_packages = match profile.nix_profile() {
        Fact::Known(packages) => packages.len(),
        Fact::Absent | Fact::Unknown { .. } => 0,
    };
    ProfileSummary {
        format: "nhs-machine-profile",
        version: profile.version(),
        arch: fact_string(&base.host().arch),
        distribution: distribution_text(profile),
        nix_version: fact_string(&base.toolchain().nix.version),
        home_manager_version: fact_string(&base.toolchain().home_manager.version),
        packages,
        nix_profile_packages,
        unknowns: base
            .unknowns()
            .len()
            .saturating_add(profile.unknowns().len()),
        digest_available: profile_digest_available(profile),
    }
}

fn fact_string(fact: &Fact<String>) -> Option<String> {
    match fact {
        Fact::Known(value) => Some(value.clone()),
        Fact::Absent | Fact::Unknown { .. } => None,
    }
}

fn distribution_text(profile: &MachineProfileV1) -> Option<String> {
    let Fact::Known(info) = &profile.host_extras().distribution else {
        return None;
    };
    let mut parts = Vec::new();
    if let Fact::Known(id) = &info.id {
        parts.push(id.clone());
    }
    if let Fact::Known(version) = &info.version_id {
        parts.push(version.clone());
    }
    if !parts.is_empty() {
        return Some(parts.join(" "));
    }
    match &info.pretty_name {
        Fact::Known(name) => Some(name.clone()),
        Fact::Absent | Fact::Unknown { .. } => None,
    }
}

fn discovery_view(app: &App) -> Option<DiscoveryInfo> {
    app.discovery().map(|found| DiscoveryInfo {
        kind: found.layout.kind(),
        editable: app.editable(),
        root: app
            .config_root()
            .map(|path| path.to_string_lossy().into_owned()),
        main_file: found
            .layout
            .main_file()
            .map(|path| path.to_string_lossy().into_owned()),
        flake_attr: match &found.layout {
            nhs_core::discovery::Layout::FlakeHome { attr, .. } => Some(attr.clone()),
            _ => None,
        },
        flake_references_home_nix: found.flake_references_home_nix,
        generations: found.generations.generations.len(),
        reason: found.layout.reason().map(str::to_string),
        current_generation: found.generations.current,
        current_generation_link: found
            .generations
            .current
            .and_then(|current| {
                found
                    .generations
                    .generations
                    .iter()
                    .find(|generation| generation.id == Some(current))
            })
            .map(|generation| generation.link.to_string_lossy().into_owned()),
    })
}

fn inventory_view(app: &App) -> Option<InventoryView> {
    match app.inventory() {
        InventoryState::Loaded(Inventory::Valid(block)) => Some(InventoryView {
            state: "valid",
            packages: block.packages.clone(),
            detail: None,
        }),
        InventoryState::Loaded(Inventory::Absent) => Some(InventoryView {
            state: "absent",
            packages: Vec::new(),
            detail: None,
        }),
        InventoryState::Loaded(Inventory::Invalid(problem)) => Some(InventoryView {
            state: "invalid",
            packages: Vec::new(),
            detail: Some(problem.to_string()),
        }),
        InventoryState::Unknown | InventoryState::Pending | InventoryState::NotApplicable => None,
    }
}

fn catalog_view(app: &App) -> CatalogView {
    CatalogView {
        query: app.catalog().query.clone(),
        total: app.catalog().total,
        page: app.catalog().page,
        pages: app.catalog().pages,
        per_page: app.catalog().per_page,
        searched: app.catalog().searched,
        hits: app
            .catalog()
            .hits
            .iter()
            .map(|hit| HitView {
                attr: hit.attr.clone(),
                name: hit.name.clone(),
                description: hit.description.clone(),
                category: hit.category.clone(),
                license: hit.license.clone(),
                added: app.is_added(&hit.attr),
                managed: app.managed_packages().iter().any(|attr| attr == &hit.attr),
                removed: app.is_removed(&hit.attr),
            })
            .collect(),
    }
}

fn notice_view(notice: Notice) -> NoticeView {
    NoticeView {
        code: notice.code.code(),
        attr: notice.attr,
        name: notice.name,
        related_attrs: notice.related_attrs,
    }
}

fn plan_view(app: &App) -> Option<PlanView> {
    // A failed request has no plan value but still needs its reason on screen;
    // a request that was never made has nothing to show.
    if app.plan().is_none() && *app.plan_state() == PlanState::None {
        return None;
    }
    let error = match app.plan_state() {
        PlanState::Failed { code, message } => Some(Failure {
            code,
            detail: message.clone(),
        }),
        PlanState::None | PlanState::Pending | PlanState::Ready => None,
    };
    Some(PlanView {
        state: plan_state_name(app.plan_state()),
        error,
        notes: app.plan().map_or_else(Vec::new, |plan| plan.notes.clone()),
        files: app.plan().map_or_else(Vec::new, |plan| {
            plan.changes
                .iter()
                .map(|change| FileView {
                    path: change.path.to_string_lossy().into_owned(),
                    kind: match change.kind {
                        nhs_core::ChangeKind::Create => "create",
                        nhs_core::ChangeKind::Replace => "replace",
                    },
                    added: change.added_lines,
                    removed: change.removed_lines,
                    diff: change.unified_diff.clone(),
                    noop: change.is_noop(),
                })
                .collect()
        }),
    })
}

fn validation_view(app: &App) -> Option<ValidationView> {
    app.validation()
        .map(|validation| validation_view_for(&validation.report))
}

fn validation_view_for(report: &ValidationReport) -> ValidationView {
    ValidationView {
        success: report.success,
        command: report.command.clone(),
        millis: report.elapsed.as_millis(),
        kind: report.diagnosis.as_ref().map(|diagnosis| DiagnosisView {
            code: diagnosis.kind.label(),
            label: diagnosis.kind.label(),
        }),
        summary: report
            .diagnosis
            .as_ref()
            .map(|diagnosis| diagnosis.summary.clone()),
        hint: report.diagnosis.as_ref().map(|diagnosis| diagnosis.hint),
        location: report
            .diagnosis
            .as_ref()
            .and_then(|diagnosis| diagnosis.location.clone()),
        scratch: report
            .kept_scratch
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
    }
}

fn plan_view_for(plan: &Plan) -> PlanView {
    PlanView {
        state: "ready",
        error: None,
        notes: plan.notes.clone(),
        files: plan
            .changes
            .iter()
            .map(|change| FileView {
                path: change.path.to_string_lossy().into_owned(),
                kind: match change.kind {
                    nhs_core::ChangeKind::Create => "create",
                    nhs_core::ChangeKind::Replace => "replace",
                },
                added: change.added_lines,
                removed: change.removed_lines,
                diff: change.unified_diff.clone(),
                noop: change.is_noop(),
            })
            .collect(),
    }
}

fn apply_view(app: &App) -> ApplyView {
    match app.apply() {
        ApplyState::Idle => ApplyView {
            state: "idle",
            snapshot: None,
            written: Vec::new(),
            message: None,
        },
        ApplyState::Running => ApplyView {
            state: "running",
            snapshot: None,
            written: Vec::new(),
            message: None,
        },
        ApplyState::Applied {
            snapshot_id,
            written,
            ..
        } => ApplyView {
            state: "applied",
            snapshot: Some(snapshot_id.clone()),
            written: written
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            message: None,
        },
        ApplyState::Failed { message, .. } => ApplyView {
            state: "failed",
            snapshot: None,
            written: Vec::new(),
            message: Some(message.clone()),
        },
    }
}

fn log_view(app: &App) -> LogView {
    LogView {
        status: app.build_log().status.clone(),
        lines: app
            .build_log()
            .lines
            .iter()
            .map(|line| LogLineView {
                stream: log_stream_name(line.stream),
                text: line.text.clone(),
            })
            .collect(),
    }
}

fn history_view(app: &App) -> Option<HistoryView> {
    app.history().map(|history| HistoryView {
        reason_code: history.read_only_code(),
        reason: history.read_only_reason(),
        generations: history
            .generations
            .iter()
            .map(|generation| GenerationView {
                id: generation.id,
                link: generation.link.to_string_lossy().into_owned(),
                target: generation
                    .target
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                current: generation.current,
                current_source: match generation.current_source {
                    nhs_core::discovery::CurrentSource::Symlink => "symlink",
                    nhs_core::discovery::CurrentSource::FallbackHighest => "fallback-highest",
                    nhs_core::discovery::CurrentSource::Absent => "absent",
                },
            })
            .collect(),
        snapshots_error: history.snapshots_error.clone(),
        cross_check: match &history.cross_check {
            GenerationCrossCheck::Agree { ids, current } => CrossCheckView {
                state: "agree",
                ids: ids.clone(),
                current: *current,
                reason: None,
            },
            GenerationCrossCheck::Disagree { mismatch } => CrossCheckView {
                state: "disagree",
                ids: Vec::new(),
                current: None,
                reason: Some(mismatch.to_string()),
            },
            GenerationCrossCheck::Indeterminate {
                reason: nhs_core::discovery::GenerationIndeterminate::EngineUnavailable { reason },
            } => CrossCheckView {
                // Preserve the historical wire state for engine transport
                // failures; semantic unknowns use `indeterminate`.
                state: "unavailable",
                ids: Vec::new(),
                current: None,
                reason: Some(reason.clone()),
            },
            GenerationCrossCheck::Indeterminate { reason } => CrossCheckView {
                state: "indeterminate",
                ids: Vec::new(),
                current: None,
                reason: Some(reason.to_string()),
            },
        },
        snapshots: history
            .snapshots
            .iter()
            .map(|snapshot| SnapshotView {
                id: snapshot.id.clone(),
                created: snapshot.created_unix_secs,
                outcome: snapshot.outcome.clone(),
                files: snapshot.files,
            })
            .collect(),
    })
}

fn plan_state_name(state: &PlanState) -> &'static str {
    match state {
        PlanState::None => "none",
        PlanState::Pending => "pending",
        PlanState::Ready => "ready",
        PlanState::Failed { .. } => "failed",
    }
}

fn log_stream_name(stream: LogStream) -> &'static str {
    match stream {
        LogStream::Stdout => "stdout",
        LogStream::Stderr => "stderr",
        LogStream::Status => "status",
    }
}

#[must_use]
pub fn step_name(step: Step) -> &'static str {
    match step {
        Step::Discover => "discover",
        Step::Catalog => "catalog",
        Step::Plan => "plan",
        Step::Validation => "validation",
        Step::Confirm => "confirm",
        Step::BuildLog => "log",
        Step::History => "history",
        Step::Flake => "flake",
        Step::Doctor => "doctor",
        Step::Migration => "migration",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic)]

    use super::*;
    use nhs_core::machine_profile::{DistributionInfo, HostExtras};
    use nhs_core::migration::{plan, ProfileInput, Role};
    use nhs_core::profile::{
        ConfigProfile, HostProfile, PackageInventory, Presence, ProfileUnknownCode, ProfileV1,
        ToolInvocation, ToolProfile, ToolchainProfile,
    };

    fn migration_profile(
        arch: &str,
        nix_presence: Presence,
        nix_version: Fact<String>,
    ) -> MachineProfileV1 {
        let base = ProfileV1::new(
            HostProfile {
                os: Fact::Known("linux".to_string()),
                arch: Fact::Known(arch.to_string()),
                user: Fact::Known("tester".to_string()),
            },
            ConfigProfile {
                layout: nhs_core::profile::ConfigLayout::ClassicHome,
                main_file: Fact::Absent,
                flake_references_home_nix: Fact::Absent,
            },
            ToolchainProfile {
                nix: ToolProfile {
                    presence: nix_presence,
                    version: nix_version,
                    invocation: Fact::Known(ToolInvocation::OnPath),
                },
                home_manager: ToolProfile {
                    presence: Presence::Present,
                    version: Fact::Known("26.11".to_string()),
                    invocation: Fact::Known(ToolInvocation::OnPath),
                },
            },
            Fact::Absent,
            PackageInventory::Absent,
            Vec::new(),
        )
        .expect("base profile");
        MachineProfileV1::new(
            base,
            HostExtras {
                distribution: Fact::Known(DistributionInfo {
                    id: Fact::Known("cachyos".to_string()),
                    version_id: Fact::Known("1".to_string()),
                    pretty_name: Fact::Known("CachyOS".to_string()),
                }),
                kernel: Fact::Known("6.1.0".to_string()),
            },
            Fact::Absent,
            Vec::new(),
        )
        .expect("machine profile")
    }

    #[test]
    fn migration_plan_view_rejects_a_tampered_digest() {
        let target = migration_profile(
            "x86_64",
            Presence::Absent,
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
        );
        let source = migration_profile(
            "x86_64",
            Presence::Present,
            Fact::Known("2.35.4".to_string()),
        );
        let source_input = ProfileInput {
            role: Role::Source,
            label: "source".to_string(),
            profile: &source,
        };
        let target_input = ProfileInput {
            role: Role::Target,
            label: "target".to_string(),
            profile: &target,
        };
        let valid = plan(&source_input, &target_input).expect("valid plan");
        let view = migration_plan_view(valid.clone());
        assert!(view.digest_valid);

        let mut tampered = valid;
        tampered.tamper_digest_for_test();
        let view = migration_plan_view(tampered);
        assert!(!view.digest_valid);
        let value = serde_json::to_value(&view).expect("view json");
        assert_eq!(value.get("digest_valid"), Some(&serde_json::json!(false)));
    }
}
