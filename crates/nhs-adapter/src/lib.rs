//! The adapter: the only place a front end touches the world.
//!
//! `nhs-app` decides *what* should happen; this crate does it by calling
//! `nhs-core`, and hands the result back as an [`Event`]. Both prototype UIs
//! (M6.2) drive exactly this, so the comparison between them measures rendering
//! and interaction, not two different sets of business rules.
//!
//! The steps are synchronous on purpose: a GUI runs them on a worker thread and
//! feeds the returned event into the state machine. Nothing here prints, and
//! nothing here decides policy — every refusal comes from core as an error the
//! app already knows how to display.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use nhs_app::{
    ApplyResult, DoctorFixFailure, DoctorResult, Event, GenerationSummary, PackageHit,
    PlanFailureKind, SnapshotSummary,
};
use nhs_core::catalog::{self, Catalog, Filters, HostPlatform};
use nhs_core::discovery::{
    assess_generations, detect, Discovery, EngineGenerations, GenerationCrossCheck,
    GenerationIndeterminate, GenerationState,
};
use nhs_core::doctor::{self, DoctorLimits, DoctorRoot};
use nhs_core::edit::snapshot::SnapshotStore;
use nhs_core::edit::{EditEngine, Plan, StateLayout};
use nhs_core::flake::{self, FileInput, FileState, FlakeSnapshot};
use nhs_core::flow::{self, Prepared, Selection};
use nhs_core::proc::{CancelToken, CommandSpec, Program, RealRunner, Runner, Stream};
use nhs_core::profile::{
    config_layout, parse_kernel_release, parse_nix_profile_json, parse_os_release, ConfigProfile,
    DistributionInfo, Fact, HostExtras, HostProfile, MachineProfileError, MachineProfileV1,
    PackageInventory, PackageProfile, Presence, ProfileUnknown, ProfileUnknownCode, ProfileV1,
    RelativePath, Sanitizer, ToolInvocation, ToolProfile, ToolchainProfile,
};
use nhs_core::validation;
use nhs_core::Sha256;
use nhs_core::{EnvView, FsView, HmInvocation, Inventory, RealFs};

/// Maximum accepted source-profile JSON size.
pub const MAX_PROFILE_BYTES: u64 = 4 * 1024 * 1024;

/// Stable reason a user-selected profile file was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileLoadError {
    TooLarge { limit: u64 },
    Unreadable(String),
    InvalidUtf8,
    Decode(String),
}

impl std::fmt::Display for ProfileLoadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { limit } => write!(formatter, "profile exceeds {limit} bytes"),
            Self::Unreadable(detail) => write!(formatter, "profile cannot be read: {detail}"),
            Self::InvalidUtf8 => formatter.write_str("profile is not UTF-8"),
            Self::Decode(detail) => write!(formatter, "profile decode failed: {detail}"),
        }
    }
}

impl std::error::Error for ProfileLoadError {}

/// Read one user-selected profile file. Read-only: no writes or processes.
///
/// # Errors
/// Returns a stable [`ProfileLoadError`] for size, I/O, UTF-8 or M10 decode
/// failures.
pub fn load_profile(path: &Path) -> Result<MachineProfileV1, ProfileLoadError> {
    let meta =
        std::fs::metadata(path).map_err(|error| ProfileLoadError::Unreadable(error.to_string()))?;
    if !meta.is_file() {
        return Err(ProfileLoadError::Unreadable(
            "not a regular file".to_string(),
        ));
    }
    if meta.len() > MAX_PROFILE_BYTES {
        return Err(ProfileLoadError::TooLarge {
            limit: MAX_PROFILE_BYTES,
        });
    }
    let bytes =
        std::fs::read(path).map_err(|error| ProfileLoadError::Unreadable(error.to_string()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_PROFILE_BYTES {
        return Err(ProfileLoadError::TooLarge {
            limit: MAX_PROFILE_BYTES,
        });
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| ProfileLoadError::InvalidUtf8)?;
    MachineProfileV1::decode(text).map_err(|error| ProfileLoadError::Decode(error.to_string()))
}

/// What the five flows need from the machine.
pub struct Session {
    env: EnvView,
    state_dir: PathBuf,
    /// One built payload and its identity. The slot is consumed only after the
    /// caller's revision/attempt matches; mismatch has zero side effects.
    prepared: Mutex<Option<StoredPlan>>,
    /// The dedicated format plan. Never shared with `prepared`.
    doctor_fix: Mutex<Option<PreparedDoctorFix>>,
    cancel: CancelToken,
}

struct StoredPlan {
    revision: u64,
    prepared: Prepared,
}

struct PreparedDoctorFix {
    attempt: u64,
    layout: nhs_core::discovery::Layout,
    root: PathBuf,
    path: PathBuf,
    expected_sha256: Sha256,
    plan: Plan,
}

impl Session {
    /// `home` overrides `$HOME`; `state_dir` is the final state directory.
    ///
    /// Everything else still comes from the process environment, including
    /// `XDG_CONFIG_HOME` and `XDG_STATE_HOME`. A caller that needs isolation
    /// (tests, the headless flow check) should build an [`EnvView`] and use
    /// [`Self::with_env`] instead of overriding only the home here.
    #[must_use]
    pub fn new(home: Option<&Path>, state_dir: Option<&Path>) -> Self {
        let mut env = EnvView::from_process();
        if let Some(home) = home {
            env.home = home.to_path_buf();
        }
        let state_dir = state_dir.map_or_else(
            || env.state_home().join("nix-home-studio"),
            Path::to_path_buf,
        );
        Self {
            env,
            state_dir,
            prepared: Mutex::new(None),
            doctor_fix: Mutex::new(None),
            cancel: CancelToken::new(),
        }
    }

    /// Build a session from an explicit environment.
    ///
    /// A test uses this to point `PATH` at a fake `home-manager` without touching
    /// the process environment (the rule from audit R13).
    #[must_use]
    pub fn with_env(env: EnvView, state_dir: PathBuf) -> Self {
        Self {
            env,
            state_dir,
            prepared: Mutex::new(None),
            doctor_fix: Mutex::new(None),
            cancel: CancelToken::new(),
        }
    }

    /// The state directory in use, for the window title or a diagnostics line.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Stop a build that is in flight.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Clear the cancellation flag before a new job starts.
    ///
    /// Without this a cancelled run would make every later run abort instantly,
    /// because the flag lives as long as the session does.
    pub fn reset_cancel(&self) {
        self.cancel.reset();
    }

    /// Read the layout, the toolchain is not needed here.
    #[must_use]
    pub fn discover(&self) -> Event {
        Event::Discovered(detect(&RealFs, &self.env))
    }

    /// Run one bounded, read-only Doctor pass.
    ///
    /// Root eligibility is decided here from the same discovery the rest of the
    /// adapter uses: `FlakeNixos`/profile/unknown layouts return an explicit
    /// unavailable result without reading a Doctor file or starting a process.
    #[must_use]
    pub fn doctor(&self, attempt: u64, root: &Path) -> Event {
        // The app has already applied the root boundary and passes only a user
        // root. Do not re-detect here: that could read a system root.
        self.reset_cancel();
        let runner = RealRunner::new(&self.env);
        let report = doctor::run(
            &RealFs,
            &self.env,
            &runner,
            root,
            &DoctorLimits::default(),
            &self.cancel,
        );
        Event::DoctorFinished {
            attempt,
            result: DoctorResult::Report(Box::new(report)),
        }
    }

    /// Build one reviewed nixfmt candidate. This is the only format entry point
    /// and it never writes; it returns a plan for the app to review.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn build_doctor_fix(
        &self,
        attempt: u64,
        layout: &nhs_core::discovery::Layout,
        path: &Path,
        expected_sha256: Sha256,
    ) -> Event {
        let root = match doctor::root_for_layout(layout) {
            DoctorRoot::User(root) => RealFs.canonicalize(&root).unwrap_or(root),
            DoctorRoot::SystemRootNotSupported => {
                return Event::DoctorFixFailed {
                    attempt,
                    code: DoctorFixFailure::SystemRootNotSupported,
                    detail: "system roots are not formatted".to_string(),
                }
            }
            DoctorRoot::NoConfigRoot => {
                return Event::DoctorFixFailed {
                    attempt,
                    code: DoctorFixFailure::NoConfigRoot,
                    detail: "no user configuration root".to_string(),
                }
            }
        };
        let bytes =
            match bounded_format_read(&root, path, expected_sha256, &DoctorLimits::default()) {
                Ok(bytes) => bytes,
                Err((code, detail)) => {
                    return Event::DoctorFixFailed {
                        attempt,
                        code,
                        detail,
                    }
                }
            };
        let spec = CommandSpec::new(Program::Nixfmt, &root)
            .with_stdin(bytes)
            .with_timeout(Duration::from_millis(
                DoctorLimits::default().per_tool_timeout_ms,
            ))
            .with_max_capture(DoctorLimits::default().max_capture_bytes);
        let runner = RealRunner::new(&self.env);
        let mut sink = |_stream: Stream, _line: &str| {};
        let outcome = match runner.run(&spec, &self.cancel, &mut sink) {
            Ok(outcome) => outcome,
            Err(error) => {
                return Event::DoctorFixFailed {
                    attempt,
                    code: DoctorFixFailure::FormatError,
                    detail: error.to_string(),
                }
            }
        };
        if outcome.cancelled || outcome.timed_out {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::FormatError,
                detail: "nixfmt was cancelled or timed out".to_string(),
            };
        }
        if outcome.truncated || !outcome.status.success() {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::FormatError,
                detail: if outcome.truncated {
                    "nixfmt output exceeded the capture limit".to_string()
                } else {
                    outcome
                        .stderr
                        .lines()
                        .map(str::trim)
                        .find(|line| !line.is_empty())
                        .unwrap_or("nixfmt failed")
                        .to_string()
                },
            };
        }
        let engine = EditEngine::on_system(StateLayout {
            state_dir: self.state_dir.clone(),
            config_root: root.clone(),
        });
        let change = match engine.stage(path, &outcome.stdout) {
            Ok(change) => change,
            Err(error) => {
                return Event::DoctorFixFailed {
                    attempt,
                    code: DoctorFixFailure::FormatError,
                    detail: error.to_string(),
                }
            }
        };
        if change.expected_sha256 != Some(expected_sha256) {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::StaleCandidate,
                detail: "the file changed after the Doctor report".to_string(),
            };
        }
        let plan = engine.plan(vec![change]);
        match self.doctor_fix.lock() {
            Ok(mut slot) => {
                *slot = Some(PreparedDoctorFix {
                    attempt,
                    layout: layout.clone(),
                    root,
                    path: path.to_path_buf(),
                    expected_sha256,
                    plan: plan.clone(),
                });
                Event::DoctorFixBuilt { attempt, plan }
            }
            Err(_) => Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::FormatError,
                detail: "the adapter's format slot is poisoned".to_string(),
            },
        }
    }

    /// Validate the dedicated format plan in a scratch copy. This follows the
    /// same identity rule as package plans: the slot is consumed only when its
    /// attempt matches.
    #[must_use]
    pub fn validate_doctor_fix(&self, attempt: u64, sink: &mut dyn FnMut(Stream, &str)) -> Event {
        let Ok(guard) = self.doctor_fix.lock() else {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::FormatError,
                detail: "the adapter's format slot is poisoned".to_string(),
            };
        };
        let Some(prepared) = guard
            .as_ref()
            .filter(|prepared| prepared.attempt == attempt)
        else {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::StaleCandidate,
                detail: "there is no matching format plan".to_string(),
            };
        };
        let env = self.env_with_toolchain();
        let runner = RealRunner::new(&env);
        match validation::validate_on_system(
            &prepared.layout,
            &prepared.plan,
            &self.state_dir,
            &runner,
            &self.cancel,
            sink,
        ) {
            Ok(report) => Event::DoctorFixValidated { attempt, report },
            Err(error) => Event::DoctorFixFailed {
                attempt,
                code: if matches!(error, validation::ValidationError::UnsupportedLayout { .. }) {
                    DoctorFixFailure::ValidationUnavailable
                } else {
                    DoctorFixFailure::ValidationError
                },
                detail: error.to_string(),
            },
        }
    }

    /// Commit the dedicated format plan after the app's gate has passed.
    #[must_use]
    pub fn apply_doctor_fix(&self, attempt: u64) -> Event {
        let Ok(guard) = self.doctor_fix.lock() else {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::FormatError,
                detail: "the adapter's format slot is poisoned".to_string(),
            };
        };
        let Some(prepared) = guard
            .as_ref()
            .filter(|prepared| prepared.attempt == attempt)
        else {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::StaleCandidate,
                detail: "there is no matching format plan".to_string(),
            };
        };
        if bounded_format_read(
            &prepared.root,
            &prepared.path,
            prepared.expected_sha256,
            &DoctorLimits::default(),
        )
        .is_err()
        {
            return Event::DoctorFixFailed {
                attempt,
                code: DoctorFixFailure::StaleCandidate,
                detail: "the file changed after the format plan".to_string(),
            };
        }
        let engine = EditEngine::on_system(StateLayout {
            state_dir: self.state_dir.clone(),
            config_root: prepared.root.clone(),
        });
        let result = match engine.commit(&prepared.plan) {
            Ok(applied) => ApplyResult::Applied {
                snapshot_id: applied.snapshot_id,
                written: applied.written,
                inventory: self.read_inventory(),
            },
            Err(error) => ApplyResult::Failed {
                message: error.to_string(),
            },
        };
        drop(guard);
        if matches!(result, ApplyResult::Applied { .. }) {
            if let Ok(mut slot) = self.doctor_fix.lock() {
                *slot = None;
            }
        }
        Event::DoctorFixApplied { attempt, result }
    }

    /// Read the sidecar's managed block, read-only.
    ///
    /// `None` means this layout has no NHS sidecar concept at all (a NixOS flake,
    /// a profile-only host, an unknown layout): it is not the same fact as an
    /// absent file, and the window must not offer an inventory for it. Nothing
    /// here creates, repairs, renames or backs up the file; a broken sidecar is
    /// reported as `Invalid`.
    #[must_use]
    pub fn inventory(&self) -> Event {
        Event::InventoryRead(self.read_inventory())
    }

    /// Read the sidecar and the main file's import, or `None` when the layout has
    /// no editable sidecar. One function so discovery, plan and apply cannot
    /// disagree about which file ownership is read from.
    fn read_inventory(&self) -> Option<Inventory> {
        let discovery = detect(&RealFs, &self.env);
        // The default path is inside the layout root by construction; a resolver
        // error can only mean "not editable", which has no inventory.
        let target = flow::sidecar(&discovery.layout, None).ok()?;
        Some(flow::inventory(&RealFs, &target))
    }

    /// Search the curated catalogue. Offline, so it never fails on the network.
    #[must_use]
    pub fn search(&self, query: &str, filters: &Filters, page: usize, per_page: usize) -> Event {
        let Ok(catalog) = Catalog::builtin() else {
            // The catalogue is compiled in; a failure here is a build bug.
            return Event::Progress("the built-in catalogue is broken".to_string());
        };
        let host = HostPlatform::from_os_arch(std::env::consts::OS, std::env::consts::ARCH);
        let page = catalog::search(&catalog, query, filters, &host, page, per_page);
        Event::SearchResults {
            hits: page.hits.iter().map(hit).collect(),
            total: page.total,
            page: page.page,
            pages: page.pages,
        }
    }

    /// Build the plan from a fresh inventory and the two explicit sets.
    ///
    /// The inventory is re-read in this same operation, not taken from the GUI's
    /// snapshot: a removal target that vanished (`inventory_changed`) or a
    /// sidecar that became unreadable (`inventory_invalid`) is caught before
    /// anything is staged. The package plan preserves the settings block; only
    /// the packages are explicit here.
    #[must_use]
    pub fn plan(&self, revision: u64, additions: &[String], removals: &[String]) -> Event {
        let discovery = detect(&RealFs, &self.env);
        let target = match flow::sidecar(&discovery.layout, None) {
            Ok(target) => target,
            Err(error) => {
                return Event::PlanFailed {
                    revision,
                    kind: PlanFailureKind::Other,
                    message: error.to_string(),
                    inventory: None,
                }
            }
        };
        let inventory = flow::inventory(&RealFs, &target);
        let managed = match &inventory {
            Inventory::Valid(block) => block.packages.clone(),
            Inventory::Absent => Vec::new(),
            Inventory::Invalid(problem) => {
                return Event::PlanFailed {
                    revision,
                    kind: PlanFailureKind::InventoryInvalid,
                    message: problem.to_string(),
                    inventory: Some(inventory),
                }
            }
        };
        let packages = match flow::desired_packages(&managed, additions, removals) {
            Ok(packages) => packages,
            Err(error) => {
                return Event::PlanFailed {
                    revision,
                    kind: PlanFailureKind::InventoryChanged,
                    message: error.to_string(),
                    inventory: Some(inventory),
                }
            }
        };
        let selection = Selection {
            packages,
            settings: Vec::new(),
            settings_mode: nhs_core::module::SettingsMode::KeepExisting,
        };
        match flow::prepare_on_system(&discovery.layout, &self.state_dir, None, &selection) {
            Ok(prepared) => {
                let plan = prepared.plan.clone();
                match self.prepared.lock() {
                    Ok(mut slot) => *slot = Some(StoredPlan { revision, prepared }),
                    Err(_) => {
                        return Event::PlanFailed {
                            revision,
                            kind: PlanFailureKind::Other,
                            message: "the adapter's plan slot is poisoned".to_string(),
                            inventory: None,
                        }
                    }
                }
                Event::PlanBuilt { revision, plan }
            }
            Err(error) => Event::PlanFailed {
                revision,
                kind: PlanFailureKind::Other,
                message: error.to_string(),
                inventory: None,
            },
        }
    }

    /// A copy of the environment whose `PATH` starts with the resolved
    /// `home-manager` directory.
    ///
    /// Discovery resolves `home-manager` from the store on a host that has none
    /// on `PATH` (the audit host does exactly this). Every process call that is
    /// meant to use the same toolchain has to see that directory too, otherwise a
    /// store-only installation can be discovered but never run.
    fn env_with_toolchain(&self) -> EnvView {
        let mut env = self.env.clone();
        if let Some(binary) = nhs_core::toolchain::resolve_toolchain(&RealFs, &self.env)
            .home_manager
            .binary()
        {
            if let Some(dir) = binary.parent() {
                env.path_entries.insert(0, dir.to_path_buf());
            }
        }
        env
    }

    /// Validate the remembered plan in a scratch copy. `attempt` comes from the
    /// `Intent::Validate` the app produced.
    pub fn validate(
        &self,
        revision: u64,
        attempt: u64,
        sink: &mut dyn FnMut(Stream, &str),
    ) -> Event {
        let Ok(guard) = self.prepared.lock() else {
            return Event::Progress("the adapter's plan slot is poisoned".to_string());
        };
        let Some(stored) = guard.as_ref() else {
            return Event::Progress("there is no plan to validate".to_string());
        };
        if stored.revision != revision {
            return Event::Progress(
                "the plan changed before validation; nothing was validated".to_string(),
            );
        }
        let prepared = &stored.prepared;
        let env = self.env_with_toolchain();
        let runner = RealRunner::new(&env);
        match validation::validate_on_system(
            &prepared.layout,
            &prepared.plan,
            &self.state_dir,
            &runner,
            &self.cancel,
            sink,
        ) {
            Ok(report) => Event::ValidationFinished {
                revision,
                attempt,
                report,
            },
            Err(error) => Event::Progress(format!("validation could not run: {error}")),
        }
    }

    /// Write the remembered plan. The app has already checked the gate; this only
    /// performs it.
    #[must_use]
    pub fn apply(&self, revision: u64) -> Event {
        let Ok(guard) = self.prepared.lock() else {
            return Event::ApplyFinished {
                revision,
                result: ApplyResult::Failed {
                    message: "the adapter's plan slot is poisoned".to_string(),
                },
            };
        };
        let Some(stored) = guard.as_ref() else {
            return Event::ApplyFinished {
                revision,
                result: ApplyResult::Failed {
                    message: "there is no plan to apply".to_string(),
                },
            };
        };
        if stored.revision != revision {
            return Event::ApplyFinished {
                revision,
                result: ApplyResult::Failed {
                    message: "this plan is no longer current; nothing was written".to_string(),
                },
            };
        }
        let prepared = &stored.prepared;
        let engine = EditEngine::on_system(StateLayout {
            state_dir: self.state_dir.clone(),
            config_root: prepared.config_root.clone(),
        });
        let result = match engine.commit(&prepared.plan) {
            Ok(applied) => ApplyResult::Applied {
                snapshot_id: applied.snapshot_id,
                written: applied.written,
                // What was written is now what ownership is read from. A
                // failure returns before this point and leaves the sets and the
                // previous snapshot alone.
                inventory: self.read_inventory(),
            },
            Err(error) => ApplyResult::Failed {
                message: error.to_string(),
            },
        };
        Event::ApplyFinished { revision, result }
    }

    /// Build one headless M10 machine profile. Read-only: no event, no write.
    ///
    /// # Errors
    /// Returns [`MachineProfileError`] if the base profile or extension facts
    /// fail strict validation.
    pub fn profile(&self) -> Result<MachineProfileV1, MachineProfileError> {
        let runner = RealRunner::new(&self.env);
        self.profile_with(&RealFs, &runner)
    }

    /// Testable profile entry: inject both the filesystem and the runner.
    ///
    /// # Errors
    /// Returns [`MachineProfileError`] if the base profile or extension facts
    /// fail strict validation.
    pub fn profile_with(
        &self,
        fs: &dyn FsView,
        runner: &dyn Runner,
    ) -> Result<MachineProfileV1, MachineProfileError> {
        self.reset_cancel();
        let discovery = detect(fs, &self.env);
        let toolchain = nhs_core::resolve_toolchain(fs, &self.env);
        let (layout, mut unknowns) = config_layout(&discovery.layout);
        let config = ConfigProfile {
            layout,
            main_file: profile_main_file(&discovery.layout),
            flake_references_home_nix: profile_flake_reference(&discovery),
        };
        let (flake, flake_unknowns) = self.profile_flake(fs, &discovery.layout);
        unknowns.extend(flake_unknowns);
        let packages = profile_packages(fs, &discovery.layout);
        let cwd = profile_cwd(&self.env);
        let nix_on_path = self
            .env
            .path_entries
            .iter()
            .any(|entry| entry.join("nix") == toolchain.nix);
        let toolchain_profile =
            profile_toolchain(&toolchain, runner, &cwd, &self.cancel, nix_on_path);
        let host = HostProfile {
            os: Fact::Known(std::env::consts::OS.to_string()),
            arch: Fact::Known(std::env::consts::ARCH.to_string()),
            user: self.env.user.clone().map_or(
                Fact::Unknown {
                    code: ProfileUnknownCode::HostFactUnavailable,
                },
                Fact::Known,
            ),
        };
        let base = ProfileV1::new(host, config, toolchain_profile, flake, packages, unknowns)
            .map_err(MachineProfileError::Base)?;
        let host_extras = HostExtras {
            distribution: profile_distribution(fs),
            kernel: profile_kernel(),
        };
        let (nix_profile, nix_unknowns) = profile_nix_packages(
            runner,
            &cwd,
            &self.cancel,
            toolchain.nix_present,
            nix_on_path,
        );
        MachineProfileV1::new(base, host_extras, nix_profile, nix_unknowns)
    }

    fn profile_flake(
        &self,
        fs: &dyn FsView,
        layout: &nhs_core::Layout,
    ) -> (Fact<Box<FlakeSnapshot>>, Vec<ProfileUnknown>) {
        let (nhs_core::Layout::FlakeHome { root, .. } | nhs_core::Layout::FlakeNixos { root, .. }) =
            layout
        else {
            return (Fact::Absent, Vec::new());
        };
        let flake = Self::read_flake_file(fs, root, "flake.nix");
        let lock = Self::read_flake_file(fs, root, "flake.lock");
        let snapshot = flake::parse_snapshot(
            root,
            flake,
            &lock,
            std::env::consts::ARCH,
            std::env::consts::OS,
        );
        let sanitizer = if self.env.home.as_os_str().is_empty() {
            Sanitizer::new(root)
        } else {
            Sanitizer::new(root).with_scrub_text(self.env.home.to_string_lossy())
        };
        sanitizer.flake(snapshot)
    }

    /// Read the two root flake files and return a static snapshot. No process,
    /// network, store evaluation or user-file write.
    #[must_use]
    pub fn flake(&self, attempt: u64) -> Event {
        let discovery = detect(&RealFs, &self.env);
        let root = match &discovery.layout {
            nhs_core::Layout::FlakeHome { root, .. }
            | nhs_core::Layout::FlakeNixos { root, .. } => root.clone(),
            _ => {
                return Event::FlakeLoaded {
                    attempt,
                    snapshot: None,
                }
            }
        };
        let flake = Self::read_flake_file(&RealFs, &root, "flake.nix");
        let lock = Self::read_flake_file(&RealFs, &root, "flake.lock");
        let snapshot = flake::parse_snapshot(
            &root,
            flake,
            &lock,
            std::env::consts::ARCH,
            std::env::consts::OS,
        );
        Event::FlakeLoaded {
            attempt,
            snapshot: Some(Box::new(snapshot)),
        }
    }

    fn read_flake_file(fs: &dyn FsView, root: &Path, name: &str) -> FileInput {
        let path = root.join(name);
        if !fs.exists(&path) && !fs.is_symlink(&path) {
            return FileInput::state(path, FileState::Missing);
        }
        if fs.is_symlink(&path) {
            let target = match fs.canonicalize(&path) {
                Ok(target) => target,
                Err(error) => {
                    return FileInput::state(
                        path,
                        FileState::Unreadable {
                            code: "symlink".to_string(),
                            detail: error.to_string(),
                        },
                    )
                }
            };
            let root_canonical = fs.canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            if !target.starts_with(&root_canonical) {
                return FileInput::state(
                    path,
                    FileState::Unsupported {
                        code: "outside_root".to_string(),
                        detail: "symlink target is outside the flake root".to_string(),
                    },
                );
            }
        }
        match fs.metadata(&path) {
            Ok(meta) if meta.len > flake::MAX_FLAKE_FILE_BYTES => FileInput::state(
                path,
                FileState::TooLarge {
                    limit: flake::MAX_FLAKE_FILE_BYTES,
                },
            ),
            Ok(_) => match fs.read_to_string(&path) {
                Ok(text)
                    if u64::try_from(text.len()).unwrap_or(u64::MAX)
                        > flake::MAX_FLAKE_FILE_BYTES =>
                {
                    FileInput::state(
                        path,
                        FileState::TooLarge {
                            limit: flake::MAX_FLAKE_FILE_BYTES,
                        },
                    )
                }
                Ok(text) => FileInput::found(path, text),
                Err(error) => FileInput::state(
                    path,
                    FileState::Unreadable {
                        code: "read".to_string(),
                        detail: error.to_string(),
                    },
                ),
            },
            Err(error) => FileInput::state(
                path,
                FileState::Unreadable {
                    code: "metadata".to_string(),
                    detail: error.to_string(),
                },
            ),
        }
    }

    /// Generations and past snapshots, read-only.
    ///
    /// The cross-check is the one approved process call: a single
    /// `home-manager generations` with no additional arguments and a ten-second cap,
    /// through the allowlisted [`Program::HomeManager`] path. The runner uses the
    /// resolved toolchain, so a store-only installation is queried too. Tests
    /// inject a fake [`Runner`] through [`Self::history_with_runner`].
    #[must_use]
    pub fn history(&self) -> Event {
        let env = self.env_with_toolchain();
        let runner = RealRunner::new(&env);
        self.history_with_runner(&runner)
    }

    /// History with an injectable runner, used by the fake-runner tests.
    #[must_use]
    pub fn history_with_runner(&self, runner: &dyn Runner) -> Event {
        // Generations belong to the user's profile, not to a particular layout:
        // a classic or flake configuration still has them. Listing them here
        // keeps the history screen truthful for every layout.
        let profiles = self.env.state_home().join("nix").join("profiles");
        let state = nhs_core::discovery::generation_state(&RealFs, &profiles);
        let cross_check = self.cross_check(runner, &state);
        let generations = state
            .generations
            .iter()
            .map(|generation| GenerationSummary {
                id: generation.id,
                link: generation.link.clone(),
                target: generation.target.clone(),
                current: generation.id == state.current,
                current_source: state.current_source,
            })
            .collect();
        let (snapshots, snapshots_error) = match self.snapshots() {
            Ok(snapshots) => (snapshots, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        Event::HistoryLoaded {
            generations,
            snapshots,
            snapshots_error,
            cross_check,
        }
    }

    fn cross_check(&self, runner: &dyn Runner, state: &GenerationState) -> GenerationCrossCheck {
        let spec = CommandSpec::new(Program::HomeManager, self.env.home.clone())
            .arg("generations")
            .with_timeout(Duration::from_secs(10));
        let mut sink = |_: Stream, _: &str| {};
        let outcome = match runner.run(&spec, &self.cancel, &mut sink) {
            Ok(outcome) => outcome,
            Err(error) => {
                return GenerationCrossCheck::Indeterminate {
                    reason: GenerationIndeterminate::EngineUnavailable {
                        reason: error.to_string(),
                    },
                }
            }
        };
        if outcome.cancelled || outcome.timed_out {
            return GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineUnavailable {
                    reason: if outcome.timed_out {
                        "home-manager generations timed out".to_string()
                    } else {
                        "home-manager generations was cancelled".to_string()
                    },
                },
            };
        }
        if !outcome.status.success() {
            return GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineUnavailable {
                    reason: "home-manager generations failed".to_string(),
                },
            };
        }
        match parse_engine_generations(&outcome.stdout) {
            ParsedEngine::Complete(engine) => assess_generations(state, engine),
            ParsedEngine::Partial {
                ignored_lines,
                reason,
            }
            | ParsedEngine::Unparseable {
                ignored_lines,
                reason,
            } => GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineOutputIncomplete {
                    ignored_lines,
                    reason,
                },
            },
        }
    }

    /// List past edit snapshots through the core-owned completeness gate.
    ///
    /// A missing snapshot directory is an empty history; any read/parse failure
    /// is returned so the caller cannot display an incomplete list as zero.
    fn snapshots(&self) -> Result<Vec<SnapshotSummary>, String> {
        let store = SnapshotStore::on_system(&self.state_dir);
        let stored = store.list_all().map_err(|error| error.to_string())?;
        let mut snapshots: Vec<SnapshotSummary> = stored
            .into_iter()
            .map(|snapshot| SnapshotSummary {
                id: snapshot.id,
                created_unix_secs: snapshot.created_unix_secs,
                outcome: match snapshot.outcome {
                    nhs_core::edit::snapshot::Outcome::Pending => "pending".to_string(),
                    nhs_core::edit::snapshot::Outcome::Applied => "applied".to_string(),
                    nhs_core::edit::snapshot::Outcome::Failed => "failed".to_string(),
                },
                files: snapshot.changes.len(),
            })
            .collect();
        snapshots.sort_by_key(|snapshot| std::cmp::Reverse(snapshot.created_unix_secs));
        Ok(snapshots)
    }
}

/// Parsed engine output. Partial output is never admitted to the core comparison.
enum ParsedEngine {
    Complete(EngineGenerations),
    Partial {
        ignored_lines: usize,
        reason: String,
    },
    Unparseable {
        ignored_lines: usize,
        reason: String,
    },
}

/// Parse the ids and current marker from `home-manager generations` output.
///
/// A successful empty output is a complete empty observation. Every non-empty
/// line must be recognised; otherwise the result is partial/unparseable and its
/// ids are not used for comparison. The current marker must be an explicit
/// trailing `(current)`, with the legacy `* <id>` form also accepted.
fn parse_engine_generations(stdout: &str) -> ParsedEngine {
    let mut ids = Vec::new();
    let mut current = None;
    let mut ignored_lines = 0_usize;
    let mut current_markers = 0_usize;
    let mut duplicate = false;
    let mut nonempty_lines = 0_usize;

    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        nonempty_lines = nonempty_lines.saturating_add(1);
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let id = tokens
            .iter()
            .position(|token| *token == "id")
            .and_then(|index| tokens.get(index + 1).copied())
            .or_else(|| {
                line.strip_prefix('*')
                    .and_then(|rest| rest.split_whitespace().next())
            })
            .and_then(|token| {
                token
                    .trim_matches(|character: char| !character.is_ascii_digit())
                    .parse::<u32>()
                    .ok()
            });
        let Some(value) = id else {
            ignored_lines = ignored_lines.saturating_add(1);
            continue;
        };
        if ids.contains(&value) {
            duplicate = true;
        } else {
            ids.push(value);
        }
        if line.ends_with("(current)") || line.starts_with('*') {
            current_markers = current_markers.saturating_add(1);
            current = Some(value);
        }
    }

    if nonempty_lines == 0 {
        return ParsedEngine::Complete(EngineGenerations {
            ids: Vec::new(),
            current: None,
        });
    }
    if ids.is_empty() {
        return ParsedEngine::Unparseable {
            ignored_lines: nonempty_lines,
            reason: "home-manager generations output could not be parsed".to_string(),
        };
    }
    if ignored_lines > 0 {
        return ParsedEngine::Partial {
            ignored_lines,
            reason: "home-manager generations output contains unrecognised lines".to_string(),
        };
    }
    if duplicate {
        return ParsedEngine::Partial {
            ignored_lines: 0,
            reason: "home-manager generations output contains duplicate ids".to_string(),
        };
    }
    if current_markers > 1 {
        return ParsedEngine::Partial {
            ignored_lines: 0,
            reason: "home-manager generations output contains conflicting current markers"
                .to_string(),
        };
    }
    ids.sort_unstable();
    ParsedEngine::Complete(EngineGenerations { ids, current })
}

fn hit(hit: &catalog::Hit<'_>) -> PackageHit {
    PackageHit {
        attr: hit.entry.attr.clone(),
        name: hit.entry.name.clone(),
        version: None,
        description: hit.entry.description.clone(),
        category: Some(hit.entry.category.clone()),
        license: hit.entry.license.clone(),
        platforms: hit.entry.platforms.clone(),
    }
}

fn bounded_format_read(
    root: &Path,
    path: &Path,
    expected: Sha256,
    limits: &DoctorLimits,
) -> Result<Vec<u8>, (DoctorFixFailure, String)> {
    let canonical = RealFs
        .canonicalize(path)
        .map_err(|error| (DoctorFixFailure::StaleCandidate, error.to_string()))?;
    if !canonical.starts_with(root) {
        return Err((
            DoctorFixFailure::StaleCandidate,
            "the file resolves outside the configuration root".to_string(),
        ));
    }
    let metadata = RealFs
        .metadata(&canonical)
        .map_err(|error| (DoctorFixFailure::StaleCandidate, error.to_string()))?;
    if !metadata.is_file || metadata.len > limits.max_file_bytes {
        return Err((
            DoctorFixFailure::StaleCandidate,
            "the file is not a bounded regular file".to_string(),
        ));
    }
    let bytes = RealFs
        .read_bytes(&canonical)
        .map_err(|error| (DoctorFixFailure::StaleCandidate, error.to_string()))?;
    if Sha256::of_bytes(&bytes) != expected {
        return Err((
            DoctorFixFailure::StaleCandidate,
            "the file changed after the Doctor report".to_string(),
        ));
    }
    Ok(bytes)
}

fn profile_cwd(env: &EnvView) -> PathBuf {
    if env.home.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        env.home.clone()
    }
}

fn profile_main_file(layout: &nhs_core::Layout) -> Fact<RelativePath> {
    let Some(main) = layout.main_file() else {
        return Fact::Absent;
    };
    let Some(root) = layout.root() else {
        return Fact::Unknown {
            code: ProfileUnknownCode::PathOutsideRoot,
        };
    };
    let Some(relative) = main
        .strip_prefix(root)
        .ok()
        .filter(|path| !path.as_os_str().is_empty())
    else {
        return Fact::Unknown {
            code: ProfileUnknownCode::PathOutsideRoot,
        };
    };
    RelativePath::new(&relative.to_string_lossy()).map_or(
        Fact::Unknown {
            code: ProfileUnknownCode::PathOutsideRoot,
        },
        Fact::Known,
    )
}

fn profile_flake_reference(discovery: &Discovery) -> Fact<bool> {
    if let Some(value) = discovery.flake_references_home_nix {
        return Fact::Known(value);
    }
    match discovery.layout {
        nhs_core::Layout::FlakeHome { .. } | nhs_core::Layout::FlakeNixos { .. } => Fact::Unknown {
            code: ProfileUnknownCode::FlakeUnreadable,
        },
        _ => Fact::Absent,
    }
}

fn profile_packages(fs: &dyn FsView, layout: &nhs_core::Layout) -> PackageInventory {
    if matches!(layout, nhs_core::Layout::Unknown { .. }) {
        return PackageInventory::Unknown {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        };
    }
    let target = match flow::sidecar(layout, None) {
        Ok(target) => target,
        Err(flow::PrepareError::UnsupportedLayout { .. }) => {
            return PackageInventory::NotApplicable
        }
        Err(_) => {
            return PackageInventory::Unknown {
                code: ProfileUnknownCode::PackageInventoryUnavailable,
            }
        }
    };
    match flow::inventory(fs, &target) {
        Inventory::Valid(block) => PackageInventory::Known {
            packages: block
                .packages
                .into_iter()
                .map(|name| PackageProfile {
                    name,
                    version: Fact::Unknown {
                        code: ProfileUnknownCode::NotProbed,
                    },
                })
                .collect(),
        },
        Inventory::Absent => PackageInventory::Absent,
        Inventory::Invalid(_) => PackageInventory::Invalid {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        },
    }
}

fn profile_toolchain(
    toolchain: &nhs_core::Toolchain,
    runner: &dyn Runner,
    cwd: &Path,
    cancel: &CancelToken,
    nix_on_path: bool,
) -> ToolchainProfile {
    let nix = ToolProfile {
        presence: if toolchain.nix_present {
            Presence::Present
        } else {
            Presence::Absent
        },
        version: if toolchain.nix_present && nix_on_path {
            probe_version(runner, Program::Nix, cwd, cancel)
        } else {
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            }
        },
        invocation: if toolchain.nix_present && nix_on_path {
            Fact::Known(ToolInvocation::OnPath)
        } else if toolchain.nix_present {
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            }
        } else {
            Fact::Absent
        },
    };
    let (presence, version, invocation) = match &toolchain.home_manager {
        HmInvocation::Absent => (
            Presence::Absent,
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
            Fact::Absent,
        ),
        HmInvocation::NixRun { .. } => (
            Presence::Present,
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
            Fact::Known(ToolInvocation::ViaNixRun),
        ),
        HmInvocation::FromStore { version, .. } => (
            Presence::Present,
            if version.is_empty() {
                Fact::Unknown {
                    code: ProfileUnknownCode::NotProbed,
                }
            } else {
                Fact::Known(version.clone())
            },
            Fact::Known(ToolInvocation::FromStore),
        ),
        HmInvocation::Binary(_) => (
            Presence::Present,
            probe_version(runner, Program::HomeManager, cwd, cancel),
            Fact::Known(ToolInvocation::OnPath),
        ),
        HmInvocation::FromGeneration { .. } | HmInvocation::ProfileElement { .. } => (
            Presence::Present,
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
        ),
    };
    ToolchainProfile {
        nix,
        home_manager: ToolProfile {
            presence,
            version,
            invocation,
        },
    }
}

fn probe_version(
    runner: &dyn Runner,
    program: Program,
    cwd: &Path,
    cancel: &CancelToken,
) -> Fact<String> {
    let spec = CommandSpec::new(program, cwd)
        .arg("--version")
        .with_timeout(Duration::from_secs(2))
        .with_max_capture(64 * 1024);
    let mut sink = |_stream: Stream, _line: &str| {};
    match runner.run(&spec, cancel, &mut sink) {
        Err(_) => Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        },
        Ok(outcome) if outcome.cancelled => Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        },
        Ok(outcome) if outcome.timed_out => Fact::Unknown {
            code: ProfileUnknownCode::ProbeTimeout,
        },
        Ok(outcome) if outcome.truncated => Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable,
        },
        Ok(outcome) if !outcome.status.success() => Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        },
        Ok(outcome) => outcome
            .stdout
            .lines()
            .find_map(nhs_core::profile::parse_version_line)
            .map_or(
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeOutputUnparsable,
                },
                Fact::Known,
            ),
    }
}

fn profile_nix_packages(
    runner: &dyn Runner,
    cwd: &Path,
    cancel: &CancelToken,
    nix_present: bool,
    nix_on_path: bool,
) -> (Fact<Vec<PackageProfile>>, Vec<ProfileUnknown>) {
    if !nix_present {
        return (Fact::Absent, Vec::new());
    }
    if !nix_on_path {
        return (
            Fact::Unknown {
                code: ProfileUnknownCode::NotProbed,
            },
            Vec::new(),
        );
    }
    let spec = CommandSpec::new(Program::Nix, cwd)
        .args(["profile", "list", "--json"])
        .with_timeout(Duration::from_secs(2))
        .with_max_capture(64 * 1024);
    let mut sink = |_stream: Stream, _line: &str| {};
    let parsed = match runner.run(&spec, cancel, &mut sink) {
        Err(_) => {
            return (
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeFailed,
                },
                Vec::new(),
            )
        }
        Ok(outcome) if outcome.cancelled => {
            return (
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeFailed,
                },
                Vec::new(),
            )
        }
        Ok(outcome) if outcome.timed_out => {
            return (
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeTimeout,
                },
                Vec::new(),
            )
        }
        Ok(outcome) if outcome.truncated => {
            return (
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeOutputUnparsable,
                },
                Vec::new(),
            )
        }
        Ok(outcome) if !outcome.status.success() => {
            return (
                Fact::Unknown {
                    code: ProfileUnknownCode::ProbeFailed,
                },
                Vec::new(),
            )
        }
        Ok(outcome) => outcome.stdout,
    };
    match parse_nix_profile_json(&parsed) {
        Err(code) => (Fact::Unknown { code }, Vec::new()),
        Ok(parsed) if parsed.names.is_empty() && parsed.filtered.is_empty() => {
            (Fact::Absent, Vec::new())
        }
        Ok(parsed) => (
            Fact::Known(
                parsed
                    .names
                    .into_iter()
                    .map(|name| PackageProfile {
                        name,
                        version: Fact::Unknown {
                            code: ProfileUnknownCode::NotProbed,
                        },
                    })
                    .collect(),
            ),
            parsed.filtered,
        ),
    }
}

fn profile_distribution(fs: &dyn FsView) -> Fact<DistributionInfo> {
    let path = Path::new("/etc/os-release");
    if fs.is_symlink(path) {
        let Some(target) = fs.canonicalize(path).ok() else {
            return Fact::Unknown {
                code: ProfileUnknownCode::ProbeFailed,
            };
        };
        if target != Path::new("/usr/lib/os-release") {
            return Fact::Unknown {
                code: ProfileUnknownCode::ProbeFailed,
            };
        }
    } else {
        let Some(meta) = fs.metadata(path).ok() else {
            return Fact::Unknown {
                code: ProfileUnknownCode::ProbeFailed,
            };
        };
        if !meta.is_file || meta.len > 64 * 1024 {
            return Fact::Unknown {
                code: ProfileUnknownCode::ProbeFailed,
            };
        }
    }
    let Some(bytes) = fs.read_bytes(path).ok() else {
        return Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        };
    };
    if bytes.len() > 64 * 1024 {
        return Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        };
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable,
        };
    };
    parse_os_release(text).map_or(
        Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable,
        },
        Fact::Known,
    )
}

fn kernel_release() -> std::io::Result<String> {
    let mut uts = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    // SAFETY: `uname` writes into the provided `utsname`; the pointer is valid
    // for the duration of the call and no other thread accesses `uts`.
    let status = unsafe { libc::uname(uts.as_mut_ptr()) };
    if status != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `uname` returned success and initialized `uts`.
    let uts = unsafe { uts.assume_init() };
    let bytes = uts
        .release
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| {
            let [value] = byte.to_ne_bytes();
            value
        })
        .collect::<Vec<u8>>();
    std::str::from_utf8(&bytes)
        .map(str::to_string)
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "kernel release is not UTF-8",
            )
        })
}

fn profile_kernel() -> Fact<String> {
    match kernel_release() {
        Err(_) => Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed,
        },
        Ok(release) => parse_kernel_release(release.as_bytes()).map_or(
            Fact::Unknown {
                code: ProfileUnknownCode::ProbeOutputUnparsable,
            },
            Fact::Known,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nhs_core::fs::FileMeta;
    use std::io;

    struct UnderreportingFs {
        bytes: Vec<u8>,
    }
    impl FsView for UnderreportingFs {
        fn exists(&self, _p: &Path) -> bool {
            true
        }
        fn is_dir(&self, _p: &Path) -> bool {
            false
        }
        fn is_symlink(&self, _p: &Path) -> bool {
            false
        }
        fn read_to_string(&self, _p: &Path) -> io::Result<String> {
            Ok(String::from_utf8_lossy(&self.bytes).into_owned())
        }
        fn read_bytes(&self, _p: &Path) -> io::Result<Vec<u8>> {
            Ok(self.bytes.clone())
        }
        fn read_link(&self, _p: &Path) -> io::Result<PathBuf> {
            Err(io::Error::new(io::ErrorKind::NotFound, "no link"))
        }
        fn read_dir(&self, _p: &Path) -> io::Result<Vec<PathBuf>> {
            Ok(Vec::new())
        }
        fn canonicalize(&self, p: &Path) -> io::Result<PathBuf> {
            Ok(p.to_path_buf())
        }
        fn metadata(&self, _p: &Path) -> io::Result<FileMeta> {
            Ok(FileMeta {
                len: 1,
                mode: 0o644,
                is_file: true,
                is_dir: false,
            })
        }
    }

    #[test]
    fn post_read_size_check_catches_metadata_underreporting() {
        let size = usize::try_from(flake::MAX_FLAKE_FILE_BYTES).unwrap_or(2 * 1024 * 1024);
        let fs = UnderreportingFs {
            bytes: vec![b'a'; size + 1],
        };
        let input = Session::read_flake_file(&fs, Path::new("/root"), "flake.nix");
        assert!(matches!(input.state, FileState::TooLarge { .. }));
        assert!(input.text.is_none(), "the body must not reach core");
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod parse_tests {
    use super::{parse_engine_generations, ParsedEngine};

    fn complete(ids: &[u32], current: Option<u32>) -> bool {
        matches!(
            parse_engine_generations(""),
            ParsedEngine::Complete(ref engine) if engine.ids == ids && engine.current == current
        )
    }

    #[test]
    fn parser_distinguishes_complete_empty_from_unparseable() {
        let ParsedEngine::Complete(empty) = parse_engine_generations("  \n\n") else {
            panic!("whitespace must be complete empty");
        };
        assert!(empty.ids.is_empty() && empty.current.is_none());
        assert!(matches!(
            parse_engine_generations("not an id\n"),
            ParsedEngine::Unparseable { .. }
        ));
        assert!(matches!(
            parse_engine_generations("id 1\nnot an id\n"),
            ParsedEngine::Partial { .. }
        ));
    }

    #[test]
    fn parser_reads_trailing_current_marker() {
        let ParsedEngine::Complete(engine) =
            parse_engine_generations("id 1 -> /nix/store/x (current)\n")
        else {
            panic!("complete current line must parse");
        };
        assert_eq!(engine.ids, vec![1]);
        assert_eq!(engine.current, Some(1));
    }

    #[test]
    fn parser_keeps_empty_complete_observation() {
        assert!(complete(&[], None));
    }
}
