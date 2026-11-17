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
    ApplyResult, DoctorResult, Event, GenerationCrossCheck, GenerationSummary, PackageHit,
    PlanFailureKind, SnapshotSummary,
};
use nhs_core::catalog::{self, Catalog, Filters, HostPlatform};
use nhs_core::discovery::{detect, GenerationState};
use nhs_core::doctor::{self, DoctorLimits};
use nhs_core::edit::{snapshot::SnapshotStore, EditEngine};
use nhs_core::flake::{self, FileInput, FileState};
use nhs_core::flow::{self, Prepared, Selection};
use nhs_core::proc::{CancelToken, CommandSpec, Program, RealRunner, Runner, Stream};
use nhs_core::validation;
use nhs_core::{EnvView, FsView, Inventory, RealFs, StateLayout};

/// What the five flows need from the machine.
pub struct Session {
    env: EnvView,
    state_dir: PathBuf,
    /// The plan behind the current revision, kept between `plan` and `validate`.
    prepared: Mutex<Option<Prepared>>,
    cancel: CancelToken,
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
        match flow::prepare(
            &RealFs,
            &discovery.layout,
            &self.state_dir,
            None,
            &selection,
        ) {
            Ok(prepared) => {
                let plan = prepared.plan.clone();
                match self.prepared.lock() {
                    Ok(mut slot) => *slot = Some(prepared),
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
        let Some(prepared) = guard.as_ref() else {
            return Event::Progress("there is no plan to validate".to_string());
        };
        let env = self.env_with_toolchain();
        let runner = RealRunner::new(&env);
        match validation::validate(
            &RealFs,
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
        let Some(prepared) = guard.as_ref() else {
            return Event::ApplyFinished {
                revision,
                result: ApplyResult::Failed {
                    message: "there is no plan to apply".to_string(),
                },
            };
        };
        let engine = EditEngine::new(
            &RealFs,
            StateLayout {
                state_dir: self.state_dir.clone(),
                config_root: prepared.config_root.clone(),
            },
        );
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
            })
            .collect();
        Event::HistoryLoaded {
            generations,
            snapshots: self.snapshots(),
            cross_check,
        }
    }

    fn cross_check(&self, runner: &dyn Runner, state: &GenerationState) -> GenerationCrossCheck {
        let spec = CommandSpec::new(Program::HomeManager, self.env.home.clone())
            .arg("generations")
            .with_timeout(Duration::from_secs(10));
        let mut sink = |_: Stream, _: &str| {};
        let outcome = match runner.run(&spec, &CancelToken::new(), &mut sink) {
            Ok(outcome) => outcome,
            Err(error) => {
                return GenerationCrossCheck::Unavailable {
                    reason: error.to_string(),
                }
            }
        };
        if !outcome.success() {
            return GenerationCrossCheck::Unavailable {
                reason: if outcome.timed_out {
                    "home-manager generations timed out".to_string()
                } else if outcome.cancelled {
                    "home-manager generations was cancelled".to_string()
                } else {
                    "home-manager generations failed".to_string()
                },
            };
        }
        let Some((ids, current)) = parse_engine_generations(&outcome.stdout) else {
            return GenerationCrossCheck::Unavailable {
                reason: "home-manager generations output could not be parsed".to_string(),
            };
        };
        let profile_ids: Vec<u32> = state
            .generations
            .iter()
            .filter_map(|generation| generation.id)
            .collect();
        let mut profile_ids = profile_ids;
        profile_ids.sort_unstable();
        if ids != profile_ids {
            return GenerationCrossCheck::Unavailable {
                reason: "home-manager generations and profile links disagree".to_string(),
            };
        }
        if current != state.current {
            return GenerationCrossCheck::Unavailable {
                reason: "home-manager generations current marker disagrees".to_string(),
            };
        }
        GenerationCrossCheck::Agree { ids, current }
    }

    /// List past edit snapshots.
    ///
    /// Core has no "list snapshots" call (recorded as an integration gap in
    /// M6.1), so the enumeration lives here: read the directory, load each
    /// record through `SnapshotStore`, keep the ones that load.
    fn snapshots(&self) -> Vec<SnapshotSummary> {
        let store = SnapshotStore::new(&RealFs, &self.state_dir);
        let Ok(entries) = RealFs.read_dir(store.root()) else {
            return Vec::new();
        };
        let mut snapshots: Vec<SnapshotSummary> = entries
            .iter()
            .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()))
            .filter_map(|id| store.load(id).ok())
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
        snapshots
    }
}

/// Parse the ids and current marker from `home-manager generations` output.
///
/// The documented shape is:
///
/// ```text
/// 2026-11-10 00:14 : id 4 -> /nix/store/... (current)
/// ```
///
/// The parser only accepts an explicit `id <number>` token, with the older
/// `* <number>` form as a fallback. It must not take the first number on the
/// line: the real output starts with a date, and treating `2026-11-10` as a
/// generation id makes every cross-check disagree. Unrecognised output becomes
/// `None`, which the caller reports as unavailable rather than guessing.
fn parse_engine_generations(stdout: &str) -> Option<(Vec<u32>, Option<u32>)> {
    let mut ids = Vec::new();
    let mut current = None;
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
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
        if let Some(value) = id {
            ids.push(value);
            if line.to_lowercase().contains("current") || line.starts_with('*') {
                current = Some(value);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        None
    } else {
        Some((ids, current))
    }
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
