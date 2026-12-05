//! M6.2: the adapter the two prototype UIs share.
//!
//! These tests use a real temporary tree (the adapter is deliberately bound to
//! `RealFs` — a front end talks to the machine), but never a real process: the
//! `validate` step is the only one that spawns, and it is exercised by the core's
//! own tests. What is proved here is that the adapter wires the flows to core
//! correctly and reports results as the events the app expects.

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nhs_adapter::Session;
use nhs_app::{
    App, ApplyResult, ApplyState, DoctorFixFailure, DoctorResult, Event, GenerationCrossCheck,
    Intent, PlanFailureKind, RefusalCode, Step,
};
use nhs_core::catalog::Filters;
use nhs_core::discovery::GenerationIndeterminate;
use nhs_core::proc::{CancelToken, CommandSpec, Outcome, Program, RunError, Runner, Stream};
use nhs_core::Sha256;

struct FakeRunner {
    stdout: String,
    success: bool,
}

impl Runner for FakeRunner {
    fn run(
        &self,
        spec: &CommandSpec,
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(Stream, &str),
    ) -> Result<Outcome, RunError> {
        assert_eq!(spec.program, Program::HomeManager);
        assert_eq!(
            spec.argv(),
            &[std::ffi::OsString::from("generations")],
            "the approved call is exactly `home-manager generations`"
        );
        assert!(spec.timeout <= Duration::from_secs(10));
        Ok(Outcome {
            status: std::process::ExitStatus::from_raw(if self.success { 0 } else { 1 }),
            cancelled: false,
            timed_out: false,
            stdout: self.stdout.clone(),
            stderr: String::new(),
            truncated: false,
        })
    }
}

fn history_event(session: &Session, stdout: &str) -> Event {
    session.history_with_runner(&FakeRunner {
        stdout: stdout.to_string(),
        success: true,
    })
}

struct Fixture {
    home: PathBuf,
    state: PathBuf,
    #[allow(dead_code)]
    dir: tempfile::TempDir,
}

impl Fixture {
    fn classic() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path().join("home");
        let config = home.join(".config").join("home-manager");
        fs::create_dir_all(&config).expect("config dir");
        fs::write(
            config.join("home.nix"),
            "{ pkgs, ... }:\n{\n  imports = [ ];\n}\n",
        )
        .expect("home.nix");
        let state = dir.path().join("state");
        fs::create_dir_all(&state).expect("state");
        Self { home, state, dir }
    }

    fn profile_only() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path().join("home");
        let profiles = home.join(".local/state/nix/profiles");
        fs::create_dir_all(&profiles).expect("profiles");
        // A generation link is what makes the layout `ProfileOnly` rather than
        // `Unknown`.
        let generation = dir.path().join("store/hm-gen3-home-manager-generation");
        fs::create_dir_all(&generation).expect("generation");
        fs::write(generation.join("activate"), "#!/bin/sh\n").expect("activate");
        std::os::unix::fs::symlink(&generation, profiles.join("home-manager"))
            .expect("profile link");
        std::os::unix::fs::symlink(&generation, profiles.join("home-manager-3-link"))
            .expect("numbered link");
        let state = dir.path().join("state");
        fs::create_dir_all(&state).expect("state");
        Self { home, state, dir }
    }

    fn session(&self) -> Session {
        // Build the environment explicitly. `Session::new` reads the process
        // environment, and a runner (or a developer) with `XDG_CONFIG_HOME` set
        // would make discovery look outside the fixture — the failure CI hit.
        let mut env = nhs_core::EnvView::from_process();
        env.home = self.home.clone();
        env.xdg_config_home = None;
        env.xdg_state_home = None;
        env.store_root = self.dir.path().join("store");
        Session::with_env(env, self.state.clone())
    }

    fn config(&self) -> PathBuf {
        self.home.join(".config").join("home-manager")
    }
}

/// A fake `home-manager` that succeeds, on a private `PATH`.
fn fake_toolchain(directory: &Path) -> PathBuf {
    let bin = directory.join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let path = bin.join("home-manager");
    fs::write(&path, "#!/bin/sh\nprintf 'build ok\\n'\nexit 0\n").expect("fake");
    let mut permissions = fs::metadata(&path).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&path, permissions).expect("chmod");
    bin
}

/// A session whose `PATH` holds only the fake toolchain.
fn session_with_fake(fixture: &Fixture) -> Session {
    let bin = fake_toolchain(fixture.dir.path());
    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: vec![bin],
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    Session::with_env(env, fixture.state.clone())
}

fn fake_format_toolchain(directory: &Path, sentinel: &Path) -> PathBuf {
    let bin = directory.join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let nixfmt = bin.join("nixfmt");
    fs::write(
        &nixfmt,
        format!(
            "#!/bin/sh\nset -u\nif [ \"$#\" -ne 0 ]; then touch '{}'; exit 99; fi\nsed 's/24.05/24.11/'\n",
            sentinel.display()
        ),
    )
    .expect("nixfmt");
    let mut permissions = fs::metadata(&nixfmt).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&nixfmt, permissions).expect("chmod");
    let home_manager = bin.join("home-manager");
    fs::write(&home_manager, "#!/bin/sh\nexit 0\n").expect("home-manager");
    let mut permissions = fs::metadata(&home_manager).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&home_manager, permissions).expect("chmod");
    bin
}

fn format_session(fixture: &Fixture, sentinel: &Path) -> Session {
    let bin = fake_format_toolchain(fixture.dir.path(), sentinel);
    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: vec![bin],
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    Session::with_env(env, fixture.state.clone())
}

/// Run the validate step the way a front end would: intent → adapter → event.
fn validate(app: &mut App, session: &Session) -> nhs_app::ApplyState {
    let response = app.handle(Event::ValidationRequested);
    let (revision, attempt) = match response.intents.first() {
        Some(Intent::Validate { revision, attempt }) => (*revision, *attempt),
        other => panic!("expected Validate, got {other:?}"),
    };
    let mut sink = |_: nhs_core::proc::Stream, _: &str| {};
    app.handle(session.validate(revision, attempt, &mut sink));
    app.apply().clone()
}

/// Load the inventory the way the service does after discovery.
fn load_inventory(app: &mut App, session: &Session) {
    let response = app.handle(session.inventory());
    assert!(
        response.refusal.is_none(),
        "the inventory read must be accepted"
    );
}

/// Request a plan and perform the adapter's half, exactly as `Service` does.
fn plan_event(app: &mut App, session: &Session) -> Event {
    match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan {
            revision,
            additions,
            removals,
        }) => session.plan(*revision, additions, removals),
        other => panic!("expected BuildPlan, got {other:?}"),
    }
}

#[test]
fn discover_reports_the_layout_and_the_state_directory() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    assert_eq!(session.state_dir(), fixture.state);

    match session.discover() {
        Event::Discovered(discovery) => {
            assert_eq!(discovery.layout.kind(), "classic-home");
            assert_eq!(
                discovery.layout.main_file(),
                Some(fixture.config().join("home.nix").as_path())
            );
        }
        other => panic!("expected Discovered, got {other:?}"),
    }

    // History is empty on a fresh state directory, and says so rather than failing.
    match history_event(&session, "") {
        Event::HistoryLoaded {
            generations,
            snapshots,
            snapshots_error,
            ..
        } => {
            assert!(
                generations.is_empty(),
                "this fixture has no profile, so there is no generation to list"
            );
            assert!(snapshots.is_empty(), "nothing was applied yet");
            assert!(
                snapshots_error.is_none(),
                "a missing snapshots directory is an empty history, not an error"
            );
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

#[test]
fn history_reports_a_corrupt_snapshot_instead_of_zero_snapshots() {
    let fixture = Fixture::classic();
    let snapshots = fixture.state.join("snapshots");
    fs::create_dir_all(&snapshots).expect("snapshots dir");
    fs::write(snapshots.join("broken.json"), "not valid json").expect("broken snapshot");
    let session = fixture.session();
    match history_event(&session, "") {
        Event::HistoryLoaded {
            snapshots,
            snapshots_error,
            ..
        } => {
            assert!(snapshots.is_empty());
            let error = snapshots_error.expect("a corrupt record must be an error");
            assert!(
                error.contains("broken"),
                "error must name the record: {error}"
            );
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

#[test]
fn search_returns_curated_hits_without_touching_the_disk() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    match session.search("firefox", &Filters::default(), 1, 10) {
        Event::SearchResults { hits, total, .. } => {
            assert!(total >= 1);
            assert_eq!(hits[0].attr, "firefox");
            assert!(hits[0].license.is_some(), "curated entries carry metadata");
        }
        other => panic!("expected SearchResults, got {other:?}"),
    }
}

/// plan → apply, with the events flowing through `nhs-app` exactly as a UI would.
#[test]
fn plan_then_apply_writes_the_two_files_and_records_a_snapshot() {
    let fixture = Fixture::classic();
    let session = session_with_fake(&fixture);
    let mut app = App::new();

    app.handle(session.discover());
    load_inventory(&mut app, &session);
    app.handle(Event::PackageAdded("firefox".to_string()));

    // The app decides to plan and hands back an intent carrying only the
    // explicit sets; the adapter re-reads the sidecar itself.
    let event = plan_event(&mut app, &session);
    match &event {
        Event::PlanBuilt { plan, .. } => assert_eq!(plan.changes.len(), 2),
        other => panic!("expected PlanBuilt, got {other:?}"),
    }
    app.handle(event);
    validate(&mut app, &session);
    assert!(
        app.validation().expect("validation").report.success,
        "the fake build succeeds"
    );

    // Review, confirm, apply.
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    assert_eq!(app.step(), Step::Confirm);
    let response = app.handle(Event::ApplyConfirmed);
    let revision = match response.intents.first() {
        Some(Intent::Apply { revision }) => *revision,
        other => panic!("expected Apply, got {other:?}"),
    };
    let event = session.apply(revision);
    match &event {
        Event::ApplyFinished {
            result: ApplyResult::Applied { written, .. },
            ..
        } => assert_eq!(written.len(), 2),
        other => panic!("expected Applied, got {other:?}"),
    }
    app.handle(event);
    assert!(matches!(app.apply(), ApplyState::Applied { .. }));

    // The files really are on disk, in the temporary tree.
    let config = fixture.config();
    let module = fs::read_to_string(config.join("modules/nhs-packages.nix")).expect("module");
    assert!(module.contains("pkgs.firefox"), "{module}");
    let main = fs::read_to_string(config.join("home.nix")).expect("home.nix");
    assert!(
        main.contains("imports = [ ./modules/nhs-packages.nix ]"),
        "{main}"
    );

    // And the snapshot shows up in history, applied.
    match history_event(&session, "") {
        Event::HistoryLoaded { snapshots, .. } => {
            assert_eq!(snapshots.len(), 1);
            assert_eq!(snapshots[0].outcome, "applied");
            assert_eq!(snapshots[0].files, 2);
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

/// A successful apply re-reads the inventory, clears both explicit sets and
/// makes a second plan without a new explicit operation impossible.
#[test]
fn apply_is_consumed_and_a_changed_selection_can_be_applied_again() {
    let fixture = Fixture::classic();
    let session = session_with_fake(&fixture);
    let mut app = App::new();
    app.handle(session.discover());
    load_inventory(&mut app, &session);
    app.handle(Event::PackageAdded("firefox".to_string()));

    let event = plan_event(&mut app, &session);
    app.handle(event);
    validate(&mut app, &session);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = match app.handle(Event::ApplyConfirmed).intents.first() {
        Some(Intent::Apply { revision }) => *revision,
        other => panic!("expected Apply, got {other:?}"),
    };
    app.handle(session.apply(revision));
    assert!(matches!(app.apply(), ApplyState::Applied { .. }));

    // The same revision is already written: the gate names that, not NoPlan.
    assert_eq!(
        app.apply_readiness(),
        Err(RefusalCode::AlreadyApplied),
        "a second apply of the same revision must be refused"
    );
    let refused = app.handle(Event::ConfirmationRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::AlreadyApplied)
    );
    assert!(refused.intents.is_empty());

    // A changed selection is a new revision and can be applied again.
    app.handle(Event::PackageAdded("zoxide".to_string()));
    let event = plan_event(&mut app, &session);
    app.handle(event);
    validate(&mut app, &session);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = match app.handle(Event::ApplyConfirmed).intents.first() {
        Some(Intent::Apply { revision }) => *revision,
        other => panic!("expected a second Apply, got {other:?}"),
    };
    app.handle(session.apply(revision));
    assert!(matches!(app.apply(), ApplyState::Applied { .. }));

    match history_event(&session, "") {
        Event::HistoryLoaded { snapshots, .. } => {
            assert_eq!(
                snapshots.len(),
                2,
                "both applies are recorded: {snapshots:?}"
            );
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

#[test]
fn after_apply_the_sets_are_cleared_and_a_plan_needs_a_new_change() {
    let fixture = Fixture::classic();
    let session = session_with_fake(&fixture);
    let mut app = App::new();
    app.handle(session.discover());
    load_inventory(&mut app, &session);
    app.handle(Event::PackageAdded("firefox".to_string()));

    let planned = plan_event(&mut app, &session);
    app.handle(planned);
    validate(&mut app, &session);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = match app.handle(Event::ApplyConfirmed).intents.first() {
        Some(Intent::Apply { revision }) => *revision,
        other => panic!("expected Apply, got {other:?}"),
    };
    app.handle(session.apply(revision));

    assert!(
        app.additions().is_empty() && app.removals().is_empty(),
        "a successful apply consumes the explicit sets"
    );
    assert_eq!(
        app.managed_packages(),
        ["firefox".to_string()],
        "the applied file was re-read"
    );
    assert_eq!(
        app.handle(Event::PlanRequested)
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::EmptySelection),
        "nothing explicit is left to plan"
    );
}

#[test]
fn a_layout_with_nothing_to_edit_fails_with_a_reason() {
    let fixture = Fixture::profile_only();
    let session = fixture.session();
    match session.plan(1, &["firefox".to_string()], &[]) {
        Event::PlanFailed {
            revision, message, ..
        } => {
            assert_eq!(revision, 1);
            assert!(message.contains("profile-only"), "{message}");
        }
        other => panic!("expected PlanFailed, got {other:?}"),
    }

    // The app therefore never reaches a state where apply is possible.
    let mut app = App::new();
    app.handle(session.discover());
    app.handle(Event::PackageAdded("firefox".to_string()));
    assert_eq!(app.apply_readiness(), Err(RefusalCode::LayoutNotEditable));
}

/// A package-only plan preserves the settings block and can remove the last
/// managed package without deleting the sidecar file or the import line.
#[test]
fn a_package_plan_preserves_settings_and_removes_the_last_package() {
    let fixture = Fixture::classic();
    let config = fixture.config();
    fs::create_dir_all(config.join("modules")).expect("modules");
    let sidecar = concat!(
        "# Managed by nix-home-studio. Edits inside the markers are overwritten.\n",
        "{ pkgs, ... }:\n{\n",
        "  # nhs:managed:start\n",
        "  home.packages = [\n    pkgs.firefox\n  ];\n",
        "  # nhs:managed:end\n\n",
        "  # nhs:settings:start\n",
        "  programs.git.enable = true;\n",
        "  # nhs:settings:end\n}\n",
    );
    fs::write(config.join("modules/nhs-packages.nix"), sidecar).expect("sidecar");
    fs::write(
        config.join("home.nix"),
        "{ pkgs, ... }:\n{\n  imports = [ ./modules/nhs-packages.nix ];\n  home.stateVersion = \"24.05\";\n}\n",
    )
    .expect("home.nix");

    let session = fixture.session();
    let mut app = App::new();
    app.handle(session.discover());
    load_inventory(&mut app, &session);
    app.handle(Event::PackageRemoved("firefox".to_string()));

    match plan_event(&mut app, &session) {
        Event::PlanBuilt { plan, .. } => {
            let module = plan
                .changes
                .iter()
                .find(|change| change.path.ends_with("nhs-packages.nix"))
                .expect("module change");
            assert!(
                module.new_text.contains("home.packages = [ ];"),
                "the last package leaves an explicit empty list: {}",
                module.new_text
            );
            assert!(
                module.new_text.contains("  programs.git.enable = true;\n"),
                "the settings block is preserved: {}",
                module.new_text
            );
        }
        other => panic!("expected PlanBuilt, got {other:?}"),
    }

    // The plan edits the existing sidecar; it never deletes it or the import.
    assert!(
        config.join("modules/nhs-packages.nix").exists(),
        "planning writes nothing and the file stays"
    );
}

/// The audit host resolves `home-manager` from the store and has none on PATH.
/// Validation must use the resolved binary, not re-resolve it through PATH.
#[test]
fn validation_uses_the_store_toolchain_when_path_is_empty() {
    let fixture = Fixture::classic();
    let bin = fixture.dir.path().join("store/abc-home-manager-1.0/bin");
    fs::create_dir_all(&bin).expect("store bin");
    let tool = bin.join("home-manager");
    fs::write(&tool, "#!/bin/sh\nexit 0\n").expect("fake store tool");
    let mut permissions = fs::metadata(&tool).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&tool, permissions).expect("chmod");

    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: Vec::new(),
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    let session = Session::with_env(env, fixture.state.clone());

    let mut app = App::new();
    app.handle(session.discover());
    load_inventory(&mut app, &session);
    app.handle(Event::PackageAdded("firefox".to_string()));
    let planned = plan_event(&mut app, &session);
    app.handle(planned);
    app.handle(Event::DiffReviewed);
    let validate_request = app.handle(Event::ValidationRequested);
    let (revision, attempt) = match validate_request.intents.first() {
        Some(Intent::Validate { revision, attempt }) => (*revision, *attempt),
        other => panic!("expected Validate, got {other:?}"),
    };

    let mut sink = |_: nhs_core::proc::Stream, _: &str| {};
    match session.validate(revision, attempt, &mut sink) {
        Event::ValidationFinished { report, .. } => {
            assert!(report.success, "the store toolchain must be used");
        }
        other => panic!("validation did not run: {other:?}"),
    }
}

/// Generations belong to the user's profile, not to the layout: a classic
/// configuration still lists them, with the profile target marked current.
#[test]
fn history_lists_generations_for_a_classic_layout() {
    let fixture = Fixture::profile_only();
    let mut home = fixture.home.clone();
    // Give the same fixture a classic configuration next to the profile.
    let config = home.join(".config/home-manager");
    fs::create_dir_all(&config).expect("config");
    fs::write(config.join("home.nix"), "{ pkgs, ... }:\n{ }\n").expect("home.nix");
    home = fixture.home.clone();
    let _ = home;

    let session = fixture.session();
    match history_event(&session, "* 3 /nix/store/abc-home-manager-generation\n") {
        Event::HistoryLoaded {
            generations,
            cross_check,
            ..
        } => {
            assert_eq!(
                cross_check,
                GenerationCrossCheck::Agree {
                    ids: vec![3],
                    current: Some(3)
                }
            );
            assert_eq!(generations.len(), 1, "the generation is listed");
            assert_eq!(generations.first().and_then(|g| g.id), Some(3));
            assert!(
                generations.first().is_some_and(|g| g.current),
                "the profile target is marked current"
            );
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

/// A store-only `home-manager` must be used by the history cross-check, and the
/// real output shape (which starts with a date) must not be mistaken for ids.
#[test]
fn history_uses_the_store_toolchain_and_parses_the_real_generation_shape() {
    let fixture = Fixture::profile_only();
    let bin = fixture
        .dir
        .path()
        .join("store/abc-home-manager-0-unstable-2026-08-06/bin");
    fs::create_dir_all(&bin).expect("store bin");
    let tool = bin.join("home-manager");
    fs::write(
        &tool,
        "#!/bin/sh\nprintf '%s\\n' '2026-11-10 00:14 : id 3 -> /nix/store/hm-gen3-home-manager-generation (current)'\n",
    )
    .expect("fake store tool");
    let mut permissions = fs::metadata(&tool).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&tool, permissions).expect("chmod");

    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: Vec::new(),
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    let session = Session::with_env(env, fixture.state.clone());

    match session.history() {
        Event::HistoryLoaded {
            generations,
            cross_check,
            ..
        } => {
            assert_eq!(
                cross_check,
                GenerationCrossCheck::Agree {
                    ids: vec![3],
                    current: Some(3)
                },
                "the date at the start of the line must not become an id"
            );
            assert_eq!(generations.len(), 1);
            assert!(generations.first().is_some_and(|g| g.current));
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

/// A flake layout still shares the user's profile, so its generations are listed
/// the same way a classic layout's are.
#[test]
fn history_lists_generations_for_a_flake_layout() {
    let fixture = Fixture::profile_only();
    let config = fixture.home.join(".config/home-manager");
    fs::create_dir_all(&config).expect("config");
    fs::write(
        config.join("flake.nix"),
        "{\n  outputs = { self, nixpkgs, home-manager }: {\n    homeConfigurations.tester = home-manager.lib.homeManagerConfiguration { };\n  };\n}\n",
    )
    .expect("flake");
    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: Vec::new(),
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    let session = Session::with_env(env, fixture.state.clone());

    match session.discover() {
        Event::Discovered(discovery) => {
            assert_eq!(discovery.layout.kind(), "flake-home");
        }
        other => panic!("expected Discovered, got {other:?}"),
    }

    match history_event(&session, "* 3 /nix/store/abc-home-manager-generation\n") {
        Event::HistoryLoaded {
            generations,
            cross_check,
            ..
        } => {
            assert_eq!(
                cross_check,
                GenerationCrossCheck::Agree {
                    ids: vec![3],
                    current: Some(3)
                }
            );
            assert_eq!(generations.len(), 1);
            assert!(generations.first().is_some_and(|g| g.current));
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// M7 (hm) WP3.2: the plan is built from a fresh inventory
// ---------------------------------------------------------------------------

/// Write a supported sidecar and a main file that imports it.
fn write_managed_sidecar(fixture: &Fixture, packages: &[&str], imported: bool) {
    let config = fixture.config();
    fs::create_dir_all(config.join("modules")).expect("modules");
    let mut sidecar = String::from(
        "# Managed by nix-home-studio. Edits inside the markers are overwritten.\n\
         { pkgs, ... }:\n{\n\
         \x20 # nhs:managed:start\n",
    );
    if packages.is_empty() {
        sidecar.push_str("  home.packages = [ ];\n");
    } else {
        sidecar.push_str("  home.packages = [\n");
        for package in packages {
            sidecar.push_str(&format!("    pkgs.{package}\n"));
        }
        sidecar.push_str("  ];\n");
    }
    sidecar.push_str(
        "  # nhs:managed:end\n\n\
         \x20 # nhs:settings:start\n\
         \x20 # nhs:settings:end\n}\n",
    );
    fs::write(config.join("modules/nhs-packages.nix"), sidecar).expect("sidecar");
    let imports = if imported {
        "[ ./modules/nhs-packages.nix ]"
    } else {
        "[ ]"
    };
    fs::write(
        config.join("home.nix"),
        format!("{{ pkgs, ... }}:\n{{\n  imports = {imports};\n}}\n"),
    )
    .expect("home.nix");
}

#[test]
fn history_marks_the_engine_unavailable_when_the_cross_check_fails() {
    let fixture = Fixture::profile_only();
    let session = fixture.session();
    let event = session.history_with_runner(&FakeRunner {
        stdout: String::new(),
        success: false,
    });
    match event {
        Event::HistoryLoaded { cross_check, .. } => match cross_check {
            GenerationCrossCheck::Indeterminate { .. } => {}
            other => panic!("expected unavailable, got {other:?}"),
        },
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

#[test]
fn a_plan_refuses_a_removal_the_fresh_inventory_no_longer_lists() {
    let fixture = Fixture::classic();
    write_managed_sidecar(&fixture, &["ripgrep"], true);
    let session = fixture.session();

    match session.plan(3, &[], &["firefox".to_string()]) {
        Event::PlanFailed {
            revision,
            kind,
            inventory: Some(nhs_core::Inventory::Valid(block)),
            ..
        } => {
            assert_eq!(revision, 3);
            assert_eq!(kind, PlanFailureKind::InventoryChanged);
            assert_eq!(
                block.packages,
                vec!["ripgrep"],
                "the fresh read is reported"
            );
        }
        other => panic!("expected InventoryChanged with the fresh block, got {other:?}"),
    }
}

#[test]
fn a_plan_refuses_when_the_fresh_inventory_is_invalid() {
    let fixture = Fixture::classic();
    write_managed_sidecar(&fixture, &["firefox"], false);
    let session = fixture.session();

    match session.plan(4, &["ripgrep".to_string()], &[]) {
        Event::PlanFailed {
            revision,
            kind,
            inventory: Some(nhs_core::Inventory::Invalid(problem)),
            ..
        } => {
            assert_eq!(revision, 4);
            assert_eq!(kind, PlanFailureKind::InventoryInvalid);
            assert!(problem.to_string().contains("does not import"), "{problem}");
        }
        other => panic!("expected InventoryInvalid, got {other:?}"),
    }
}

#[test]
fn a_plan_uses_the_fresh_inventory_not_a_stale_snapshot() {
    let fixture = Fixture::classic();
    write_managed_sidecar(&fixture, &["ripgrep", "firefox"], true);
    let session = fixture.session();

    // The caller only names the explicit sets; the managed list comes from the
    // file read inside this operation.
    match session.plan(1, &["zoxide".to_string()], &["ripgrep".to_string()]) {
        Event::PlanBuilt { plan, .. } => {
            let module = plan
                .changes
                .iter()
                .find(|change| change.path.ends_with("nhs-packages.nix"))
                .expect("module change");
            assert!(
                module.new_text.contains("pkgs.firefox"),
                "{}",
                module.new_text
            );
            assert!(
                module.new_text.contains("pkgs.zoxide"),
                "{}",
                module.new_text
            );
            assert!(
                !module.new_text.contains("pkgs.ripgrep"),
                "the fresh removal applies:\n{}",
                module.new_text
            );
        }
        other => panic!("expected PlanBuilt, got {other:?}"),
    }
}

#[test]
fn flake_reads_only_the_two_root_files_and_keeps_static_facts() {
    let fixture = Fixture::classic();
    let config = fixture.config();
    fs::remove_file(config.join("home.nix")).expect("remove classic home");
    fs::write(
        config.join("flake.nix"),
        r#"{ inputs = { nixpkgs.url = "github:NixOS/nixpkgs"; home-manager.url = "github:nix-community/home-manager"; }; outputs = { self, nixpkgs, home-manager, ... }: { homeConfigurations.tester = home-manager.lib.homeManagerConfiguration { modules = [ ./home.nix ]; }; }; }"#,
    )
    .expect("flake");
    fs::write(
        config.join("flake.lock"),
        r#"{"version":7,"root":"root","nodes":{"root":{"inputs":{"nixpkgs":"nixpkgs"}},"nixpkgs":{"locked":{"type":"github","rev":"abc"}}}}"#,
    )
    .expect("lock");
    let mut env = nhs_core::EnvView::from_process();
    env.home = fixture.home.clone();
    env.user = Some("tester".to_string());
    env.xdg_config_home = None;
    env.xdg_state_home = None;
    env.store_root = fixture.dir.path().join("store");
    let session = Session::with_env(env, fixture.state.clone());
    match session.flake(7) {
        Event::FlakeLoaded {
            attempt,
            snapshot: Some(snapshot),
        } => {
            assert_eq!(attempt, 7);
            assert!(matches!(
                snapshot.flake_nix.state,
                nhs_core::flake::FileState::Found
            ));
            assert!(matches!(
                snapshot.flake_lock.state,
                nhs_core::flake::FileState::Found
            ));
            assert_eq!(
                snapshot
                    .home_manager
                    .as_ref()
                    .and_then(|hm| hm.attr.as_deref()),
                Some("tester")
            );
            assert_eq!(snapshot.inputs.len(), 2);
        }
        other => panic!("expected a static FlakeLoaded, got {other:?}"),
    }
}

#[test]
fn flake_reads_are_bounded() {
    let fixture = Fixture::classic();
    let config = fixture.config();
    fs::remove_file(config.join("home.nix")).expect("remove classic home");
    let mut large = String::from(
        r#"{ inputs = { home-manager.url = "github:nix-community/home-manager"; }; outputs = { self, home-manager, ... }: { homeConfigurations.tester = home-manager.lib.homeManagerConfiguration { }; }; }"#,
    );
    large.push_str(&"#".repeat(2 * 1024 * 1024));
    fs::write(config.join("flake.nix"), large).expect("large flake");
    let mut env = nhs_core::EnvView::from_process();
    env.home = fixture.home.clone();
    env.user = Some("tester".to_string());
    env.xdg_config_home = None;
    env.xdg_state_home = None;
    env.store_root = fixture.dir.path().join("store");
    let session = Session::with_env(env, fixture.state.clone());
    match session.flake(1) {
        Event::FlakeLoaded {
            snapshot: Some(snapshot),
            ..
        } => {
            assert!(matches!(
                snapshot.flake_nix.state,
                nhs_core::flake::FileState::TooLarge { .. }
            ));
        }
        other => panic!("expected a bounded FlakeLoaded, got {other:?}"),
    }
}

#[test]
fn flake_symlink_outside_the_root_is_refused() {
    let fixture = Fixture::classic();
    let config = fixture.config();
    fs::remove_file(config.join("home.nix")).expect("remove classic home");
    let outside = fixture.dir.path().join("outside-flake.nix");
    fs::write(
        &outside,
        r#"{ inputs = { home-manager.url = "github:nix-community/home-manager"; }; outputs = { self, home-manager, ... }: { homeConfigurations.tester = home-manager.lib.homeManagerConfiguration { }; }; }"#,
    )
    .expect("outside flake");
    std::os::unix::fs::symlink(&outside, config.join("flake.nix")).expect("symlink");
    let mut env = nhs_core::EnvView::from_process();
    env.home = fixture.home.clone();
    env.user = Some("tester".to_string());
    env.xdg_config_home = None;
    env.xdg_state_home = None;
    env.store_root = fixture.dir.path().join("store");
    let session = Session::with_env(env, fixture.state.clone());
    match session.flake(1) {
        Event::FlakeLoaded {
            snapshot: Some(snapshot),
            ..
        } => {
            assert!(
                matches!(
                    snapshot.flake_nix.state,
                    nhs_core::flake::FileState::Unsupported { .. }
                ),
                "a symlink outside the root must be refused: {:?}",
                snapshot.flake_nix.state
            );
        }
        other => panic!("expected a refused FlakeLoaded, got {other:?}"),
    }
}

#[test]
fn doctor_runs_read_only_for_a_user_root_and_does_not_need_tools() {
    let fixture = Fixture::classic();
    let session = session_with_fake(&fixture);
    match session.doctor(4, &fixture.config()) {
        Event::DoctorFinished {
            attempt: 4,
            result: DoctorResult::Report(report),
        } => {
            assert_eq!(
                report.root,
                fixture.config(),
                "Doctor must use the detected user root"
            );
            assert!(
                report.all_runnable_absent(),
                "the fake PATH has no diagnostic tools"
            );
            assert!(report.diagnostics.is_empty());
            assert!(!report.files.is_empty(), "home.nix must be inventoried");
        }
        other => panic!("expected a Doctor report, got {other:?}"),
    }
}

#[test]
fn format_fix_builds_validates_and_applies_through_the_edit_engine() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    fs::write(
        &home,
        "{ pkgs, ... }:\n{\n  imports = [ ];\n  home.stateVersion = \"24.05\";\n}\n",
    )
    .expect("home with version");
    let original = fs::read_to_string(&home).expect("original");
    let sentinel = fixture.dir.path().join("FORMAT_WROTE");
    let session = format_session(&fixture, &sentinel);
    let layout = nhs_core::discovery::Layout::ClassicHome {
        main_file: home.clone(),
    };
    let expected = Sha256::of_bytes(original.as_bytes());

    let built = match session.build_doctor_fix(1, &layout, &home, expected) {
        Event::DoctorFixBuilt { attempt: 1, plan } => plan,
        other => panic!("expected DoctorFixBuilt, got {other:?}"),
    };
    assert_eq!(built.changes.len(), 1);
    assert_eq!(built.changes[0].expected_sha256, Some(expected));
    assert_eq!(
        fs::read_to_string(&home).expect("disk unchanged"),
        original,
        "staging must not write the file"
    );
    assert!(
        !sentinel.exists(),
        "nixfmt must not receive a path argument"
    );

    let mut sink = |_: nhs_core::proc::Stream, _: &str| {};
    match session.validate_doctor_fix(1, &mut sink) {
        Event::DoctorFixValidated { report, .. } => assert!(report.success, "{report:?}"),
        other => panic!("expected DoctorFixValidated, got {other:?}"),
    }
    match session.apply_doctor_fix(1) {
        Event::DoctorFixApplied {
            result: ApplyResult::Applied { written, .. },
            ..
        } => assert_eq!(written, vec![home.clone()]),
        other => panic!("expected DoctorFixApplied, got {other:?}"),
    }
    assert!(fs::read_to_string(&home)
        .expect("formatted")
        .contains("24.11"));
}

#[test]
fn format_fix_stale_hash_runs_no_tool_and_keeps_the_file() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    let original = fs::read_to_string(&home).expect("original");
    let sentinel = fixture.dir.path().join("FORMAT_WROTE");
    let session = format_session(&fixture, &sentinel);
    let layout = nhs_core::discovery::Layout::ClassicHome {
        main_file: home.clone(),
    };
    let wrong = Sha256::of_bytes(b"not these bytes");
    match session.build_doctor_fix(1, &layout, &home, wrong) {
        Event::DoctorFixFailed {
            attempt: 1, code, ..
        } => assert_eq!(code, DoctorFixFailure::StaleCandidate),
        other => panic!("expected stale DoctorFixFailed, got {other:?}"),
    }
    assert!(!sentinel.exists(), "no tool may run for a stale candidate");
    assert_eq!(fs::read_to_string(&home).expect("unchanged"), original);
    match session.apply_doctor_fix(1) {
        Event::DoctorFixFailed { code, .. } => assert_eq!(code, DoctorFixFailure::StaleCandidate),
        other => panic!("a stale candidate must not leave a format plan: {other:?}"),
    }
    match session.apply(1) {
        Event::ApplyFinished {
            result: ApplyResult::Failed { .. },
            ..
        } => {}
        other => panic!("a stale candidate must not leave a package plan: {other:?}"),
    }
}

#[test]
fn package_and_format_plans_do_not_cross_apply() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    let original = fs::read_to_string(&home).expect("original");
    let sentinel = fixture.dir.path().join("FORMAT_WROTE");
    let session = format_session(&fixture, &sentinel);
    let layout = nhs_core::discovery::Layout::ClassicHome {
        main_file: home.clone(),
    };

    match session.apply(1) {
        Event::ApplyFinished {
            result: ApplyResult::Failed { .. },
            ..
        } => {}
        other => panic!("a format-only tree must not have a package plan: {other:?}"),
    }
    match session.apply_doctor_fix(1) {
        Event::DoctorFixFailed { code, .. } => assert_eq!(code, DoctorFixFailure::StaleCandidate),
        other => panic!("no format plan exists yet: {other:?}"),
    }

    let built =
        match session.build_doctor_fix(1, &layout, &home, Sha256::of_bytes(original.as_bytes())) {
            Event::DoctorFixBuilt { plan, .. } => plan,
            other => panic!("expected DoctorFixBuilt, got {other:?}"),
        };
    assert_eq!(built.changes.len(), 1);
    match session.apply(1) {
        Event::ApplyFinished {
            result: ApplyResult::Failed { .. },
            ..
        } => {}
        other => panic!("the package path must not see the format plan: {other:?}"),
    }
}

#[test]
fn format_fix_never_reaches_a_system_root() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    let sentinel = fixture.dir.path().join("FORMAT_WROTE");
    let session = format_session(&fixture, &sentinel);
    let layout = nhs_core::discovery::Layout::FlakeNixos {
        root: PathBuf::from("/etc/nixos"),
        main_file: PathBuf::from("/etc/nixos/flake.nix"),
        host: "box".to_string(),
        user: "tester".to_string(),
    };
    match session.build_doctor_fix(1, &layout, &home, Sha256::of_bytes(b"bytes")) {
        Event::DoctorFixFailed { code, .. } => {
            assert_eq!(code, DoctorFixFailure::SystemRootNotSupported)
        }
        other => panic!("system root must not format: {other:?}"),
    }
    assert!(!sentinel.exists());
}

#[test]
fn format_fix_apply_refuses_if_the_file_changed_after_the_plan() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    fs::write(
        &home,
        "{ pkgs, ... }:\n{\n  imports = [ ];\n  home.stateVersion = \"24.05\";\n}\n",
    )
    .expect("home");
    let original = fs::read_to_string(&home).expect("original");
    let sentinel = fixture.dir.path().join("FORMAT_WROTE");
    let session = format_session(&fixture, &sentinel);
    let layout = nhs_core::discovery::Layout::ClassicHome {
        main_file: home.clone(),
    };
    match session.build_doctor_fix(1, &layout, &home, Sha256::of_bytes(original.as_bytes())) {
        Event::DoctorFixBuilt { .. } => {}
        other => panic!("expected DoctorFixBuilt, got {other:?}"),
    }
    fs::write(&home, "changed outside\n").expect("external change");
    match session.apply_doctor_fix(1) {
        Event::DoctorFixFailed { code, .. } => assert_eq!(code, DoctorFixFailure::StaleCandidate),
        other => panic!("expected stale apply refusal, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(&home).expect("external change kept"),
        "changed outside\n"
    );
}

#[test]
fn format_validation_uses_the_store_toolchain_when_path_is_empty() {
    let fixture = Fixture::classic();
    let home = fixture.config().join("home.nix");
    fs::write(
        &home,
        "{ pkgs, ... }:\n{\n  imports = [ ];\n  home.stateVersion = \"24.05\";\n}\n",
    )
    .expect("home");
    let original = fs::read_to_string(&home).expect("original");

    let store_bin = fixture.dir.path().join("store/abc-home-manager-1.0/bin");
    fs::create_dir_all(&store_bin).expect("store bin");
    let store_tool = store_bin.join("home-manager");
    fs::write(&store_tool, "#!/bin/sh\nexit 0\n").expect("store home-manager");
    let mut permissions = fs::metadata(&store_tool).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&store_tool, permissions).expect("chmod");

    let path_bin = fixture.dir.path().join("path-bin");
    fs::create_dir_all(&path_bin).expect("path bin");
    let nixfmt = path_bin.join("nixfmt");
    fs::write(&nixfmt, "#!/bin/sh\nsed 's/24.05/24.11/'\n").expect("nixfmt");
    let mut permissions = fs::metadata(&nixfmt).expect("stat").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&nixfmt, permissions).expect("chmod");

    let env = nhs_core::EnvView {
        home: fixture.home.clone(),
        user: Some("tester".to_string()),
        path_entries: vec![path_bin],
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: fixture.dir.path().join("store"),
    };
    let session = Session::with_env(env, fixture.state.clone());
    let layout = nhs_core::discovery::Layout::ClassicHome {
        main_file: home.clone(),
    };
    assert!(matches!(
        session.build_doctor_fix(1, &layout, &home, Sha256::of_bytes(original.as_bytes())),
        Event::DoctorFixBuilt { .. }
    ));
    let mut sink = |_: nhs_core::proc::Stream, _: &str| {};
    match session.validate_doctor_fix(1, &mut sink) {
        Event::DoctorFixValidated { report, .. } => assert!(
            report.success,
            "the store-resolved home-manager must validate the format plan"
        ),
        other => panic!("expected format validation, got {other:?}"),
    }
}

#[test]
fn apply_refuses_a_plan_from_another_revision() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    let home = fixture.config().join("home.nix");
    let before = fs::read_to_string(&home).expect("home before");
    assert!(matches!(
        session.plan(1, &["firefox".to_string()], &[]),
        Event::PlanBuilt { revision: 1, .. }
    ));
    match session.apply(2) {
        Event::ApplyFinished {
            revision: 2,
            result: ApplyResult::Failed { message },
        } => assert!(message.contains("no longer current")),
        other => panic!("expected revision refusal, got {other:?}"),
    }
    assert_eq!(fs::read_to_string(&home).expect("home after"), before);
}

#[test]
fn apply_uses_the_second_plan_after_replanning() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    assert!(matches!(
        session.plan(1, &["firefox".to_string()], &[]),
        Event::PlanBuilt { revision: 1, .. }
    ));
    assert!(matches!(
        session.plan(2, &["neovim".to_string()], &[]),
        Event::PlanBuilt { revision: 2, .. }
    ));
    match session.apply(1) {
        Event::ApplyFinished {
            result: ApplyResult::Failed { .. },
            ..
        } => {}
        other => panic!("revision 1 must be refused after replanning: {other:?}"),
    }
    match session.apply(2) {
        Event::ApplyFinished {
            result: ApplyResult::Applied { .. },
            ..
        } => {}
        other => panic!("revision 2 must apply: {other:?}"),
    }
    let module = fs::read_to_string(fixture.config().join("modules/nhs-packages.nix"))
        .expect("module written");
    assert!(module.contains("neovim"), "{module}");
    assert!(!module.contains("firefox"), "{module}");
}

#[test]
fn validate_refuses_a_plan_from_another_revision_without_scratch_or_write() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    let home = fixture.config().join("home.nix");
    let before = fs::read_to_string(&home).expect("home before");
    assert!(matches!(
        session.plan(1, &["firefox".to_string()], &[]),
        Event::PlanBuilt { revision: 1, .. }
    ));
    let mut sink = |_: nhs_core::proc::Stream, _: &str| {};
    match session.validate(2, 7, &mut sink) {
        Event::Progress(message) => {
            assert!(
                message.contains("plan changed before validation"),
                "{message}"
            );
        }
        Event::ValidationFinished { .. } => panic!("wrong revision must not validate"),
        other => panic!("expected Progress, got {other:?}"),
    }
    assert_eq!(fs::read_to_string(&home).expect("home after"), before);
    assert!(
        !fixture.state.join("scratch").exists(),
        "a refused validation must not create a scratch copy"
    );
}

#[test]
fn history_empty_output_is_a_complete_empty_observation() {
    let fixture = Fixture::classic();
    let session = fixture.session();
    match history_event(&session, "   \n\n") {
        Event::HistoryLoaded { cross_check, .. } => {
            assert!(matches!(
                cross_check,
                GenerationCrossCheck::Agree { ref ids, current: None } if ids.is_empty()
            ));
        }
        other => panic!("expected HistoryLoaded, got {other:?}"),
    }
}

#[test]
fn history_partial_or_unparseable_output_is_indeterminate() {
    let fixture = Fixture::profile_only();
    let session = fixture.session();
    for stdout in ["not an id\n", "id 1\nnot an id\n"] {
        match history_event(&session, stdout) {
            Event::HistoryLoaded { cross_check, .. } => {
                assert!(matches!(
                    cross_check,
                    GenerationCrossCheck::Indeterminate {
                        reason: GenerationIndeterminate::EngineOutputIncomplete { .. }
                    }
                ));
            }
            other => panic!("expected indeterminate HistoryLoaded, got {other:?}"),
        }
    }
}

#[test]
fn history_requires_an_explicit_current_marker_and_rejects_conflicts() {
    let fixture = Fixture::profile_only();
    let session = fixture.session();
    let path_current = "id 3 -> /nix/store/current-generation\n";
    match history_event(&session, path_current) {
        Event::HistoryLoaded { cross_check, .. } => assert!(matches!(
            cross_check,
            GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineCurrentMissing
            }
        )),
        other => panic!("expected missing current, got {other:?}"),
    }
    let conflict = "id 3 -> /nix/store/gen3 (current)\nid 3 -> /nix/store/gen3 (current)\n";
    match history_event(&session, conflict) {
        Event::HistoryLoaded { cross_check, .. } => assert!(matches!(
            cross_check,
            GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineOutputIncomplete { .. }
            }
        )),
        other => panic!("expected incomplete current, got {other:?}"),
    }
    let duplicate = "id 3 -> /nix/store/gen3 (current)\nid 3 -> /nix/store/gen3\n";
    match history_event(&session, duplicate) {
        Event::HistoryLoaded { cross_check, .. } => assert!(matches!(
            cross_check,
            GenerationCrossCheck::Indeterminate {
                reason: GenerationIndeterminate::EngineOutputIncomplete { .. }
            }
        )),
        other => panic!("expected duplicate rejection, got {other:?}"),
    }
}

#[test]
fn history_passes_the_session_cancel_token_to_the_engine() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    struct CancelProbe(Arc<AtomicBool>);
    impl Runner for CancelProbe {
        fn run(
            &self,
            spec: &CommandSpec,
            cancel: &CancelToken,
            _sink: &mut dyn FnMut(Stream, &str),
        ) -> Result<Outcome, RunError> {
            assert_eq!(spec.program, Program::HomeManager);
            assert_eq!(spec.argv(), &[std::ffi::OsString::from("generations")]);
            self.0.store(cancel.is_cancelled(), Ordering::SeqCst);
            Ok(Outcome {
                status: std::process::ExitStatus::from_raw(0),
                cancelled: false,
                timed_out: false,
                stdout: String::new(),
                stderr: String::new(),
                truncated: false,
            })
        }
    }

    let fixture = Fixture::classic();
    let session = fixture.session();
    session.cancel();
    let saw = Arc::new(AtomicBool::new(false));
    let event = session.history_with_runner(&CancelProbe(Arc::clone(&saw)));
    assert!(matches!(event, Event::HistoryLoaded { .. }));
    assert!(
        saw.load(Ordering::SeqCst),
        "the session cancellation token must reach the engine call"
    );
}

#[test]
fn history_maps_cancelled_or_timed_out_engine_to_indeterminate() {
    struct StoppedRunner {
        timed_out: bool,
    }
    impl Runner for StoppedRunner {
        fn run(
            &self,
            _spec: &CommandSpec,
            _cancel: &CancelToken,
            _sink: &mut dyn FnMut(Stream, &str),
        ) -> Result<Outcome, RunError> {
            Ok(Outcome {
                status: std::process::ExitStatus::from_raw(0),
                cancelled: !self.timed_out,
                timed_out: self.timed_out,
                stdout: String::new(),
                stderr: String::new(),
                truncated: false,
            })
        }
    }
    let fixture = Fixture::profile_only();
    let session = fixture.session();
    for timed_out in [false, true] {
        match session.history_with_runner(&StoppedRunner { timed_out }) {
            Event::HistoryLoaded { cross_check, .. } => assert!(matches!(
                cross_check,
                GenerationCrossCheck::Indeterminate {
                    reason: GenerationIndeterminate::EngineUnavailable { .. }
                }
            )),
            other => panic!("expected indeterminate stopped engine, got {other:?}"),
        }
    }
}
