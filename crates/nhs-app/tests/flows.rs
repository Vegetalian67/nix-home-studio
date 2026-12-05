//! M6.1 acceptance tests: the seven flows, as state transitions.
//!
//! Every test drives the real state machine and asserts two things: the state it
//! ended in, and the work it did (or refused to) hand to the adapter. Nothing
//! here builds a plan, runs a build or writes a file — that is the adapter's job,
//! and the last test proves this crate cannot do it even by accident.

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::path::PathBuf;
use std::time::Duration;

use nhs_app::{
    conflict_notices, strings, App, ApplyResult, ApplyState, DoctorFixFailure, DoctorFixState,
    DoctorResult, DoctorStatus, Event, Intent, InventoryState, LogStream, NoticeCode, PackageHit,
    PlanState, RefusalCode, ReviewState, SnapshotSummary, Step, MAX_LOG_LINES,
};
use nhs_core::catalog::{Catalog, Filters, FORMAT_VERSION};
use nhs_core::classify::{Diagnosis, ErrorKind};
use nhs_core::discovery::{CurrentSource, Discovery, GenerationLink, GenerationState, Layout};
use nhs_core::doctor::{
    DoctorLimits, DoctorReport, DoctorState, FormatPreview, ToolAvailability, ToolId, ToolReport,
    ToolRunState,
};
use nhs_core::edit::{ChangeKind, FileChange, Plan};
use nhs_core::validation::ValidationReport;
use nhs_core::Sha256;
use nhs_core::{Inventory, InventoryProblem, ManagedBlock, SettingValue};

// -- fixtures ---------------------------------------------------------------

fn discovery(layout: Layout) -> Discovery {
    Discovery {
        layout,
        attempts: Vec::new(),
        flake_references_home_nix: None,
        generations: GenerationState {
            generations: Vec::new(),
            current: None,
            current_source: CurrentSource::Absent,
        },
    }
}

fn flake_home() -> Discovery {
    let mut found = discovery(Layout::FlakeHome {
        root: PathBuf::from("/home/tester/dotfiles"),
        main_file: PathBuf::from("/home/tester/dotfiles/home.nix"),
        attr: "tester".to_string(),
    });
    found.flake_references_home_nix = Some(true);
    found
}

fn classic_home() -> Discovery {
    discovery(Layout::ClassicHome {
        main_file: PathBuf::from("/home/tester/.config/home-manager/home.nix"),
    })
}

fn profile_only() -> Discovery {
    discovery(Layout::ProfileOnly {
        profile_dir: PathBuf::from("/home/tester/.local/state/nix/profiles"),
        generations: vec![GenerationLink {
            id: Some(3),
            link: PathBuf::from("/home/tester/.local/state/nix/profiles/home-manager-3-link"),
            target: Some(PathBuf::from("/nix/store/abc-home-manager-generation")),
        }],
    })
}

fn nixos() -> Discovery {
    discovery(Layout::FlakeNixos {
        root: PathBuf::from("/etc/nixos"),
        main_file: PathBuf::from("/etc/nixos/flake.nix"),
        host: "box".to_string(),
        user: "tester".to_string(),
    })
}

fn change(path: &str) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        kind: ChangeKind::Replace,
        expected_sha256: Some(Sha256::of_bytes(b"old")),
        old_text: "old".to_string(),
        new_text: "new".to_string(),
        unified_diff: "--- a\n+++ b\n-old\n+new\n".to_string(),
        added_lines: 1,
        removed_lines: 1,
        resolved_from: None,
    }
}

fn plan() -> Plan {
    Plan {
        changes: vec![
            change("/home/tester/.config/home-manager/home.nix"),
            change("/home/tester/.config/home-manager/modules/nhs-packages.nix"),
        ],
        notes: vec!["`boot.kernelPackages` is a NixOS-only option".to_string()],
    }
}

/// A plan whose only change creates the sidecar from nothing.
fn create_plan() -> Plan {
    let mut file = change("/home/tester/.config/home-manager/modules/nhs-packages.nix");
    file.kind = ChangeKind::Create;
    file.expected_sha256 = None;
    file.old_text = String::new();
    file.unified_diff = "--- /dev/null\n+++ b\n+new\n".to_string();
    file.removed_lines = 0;
    Plan {
        changes: vec![file],
        notes: Vec::new(),
    }
}

fn validation(success: bool) -> ValidationReport {
    ValidationReport {
        success,
        command: "home-manager build -f home.nix".to_string(),
        diagnosis: (!success).then(|| Diagnosis {
            kind: ErrorKind::MissingAttribute,
            summary: "attribute 'nope' missing".to_string(),
            hint: "check the name",
            location: Some("/home/tester/home.nix:3:1".to_string()),
        }),
        kept_scratch: (!success).then(|| PathBuf::from("/state/scratch/v1/root")),
        record: None,
        elapsed: Duration::from_millis(42),
    }
}

fn hit(attr: &str) -> PackageHit {
    PackageHit {
        attr: attr.to_string(),
        name: attr.to_string(),
        version: None,
        description: "a package".to_string(),
        category: Some("development".to_string()),
        license: Some("MIT".to_string()),
        platforms: vec!["linux".to_string()],
    }
}

fn hit_named(attr: &str, name: &str) -> PackageHit {
    let mut hit = hit(attr);
    hit.name = name.to_string();
    hit
}

fn search_hits(app: &mut App, hits: Vec<PackageHit>) {
    app.handle(Event::SearchSubmitted {
        query: String::new(),
        filters: Filters::default(),
        page: 1,
        per_page: 20,
    });
    app.handle(Event::SearchResults {
        total: hits.len(),
        hits,
        page: 1,
        pages: 1,
    });
}

fn notice_catalog(entries: &str) -> Catalog {
    Catalog::from_toml(&format!("format_version = {FORMAT_VERSION}\n{entries}"))
        .expect("synthetic notice catalogue")
}

/// Ask for a validation and return the attempt number the app assigned.
fn request_validation(app: &mut App) -> u64 {
    let response = app.handle(Event::ValidationRequested);
    match response.intents.first() {
        Some(Intent::Validate { attempt, .. }) => *attempt,
        other => panic!("expected a Validate intent, got {other:?}"),
    }
}

/// Report a validation result for the attempt the app asked for.
fn finish_validation(app: &mut App, attempt: u64, success: bool) {
    app.handle(Event::ValidationFinished {
        revision: app.revision(),
        attempt,
        report: validation(success),
    });
}

/// Load an `Absent` inventory when the test has not supplied one. These flows
/// use an editable layout with no sidecar, so there is nothing managed yet.
fn ensure_inventory(app: &mut App) {
    if matches!(
        app.inventory(),
        InventoryState::Pending | InventoryState::Unknown
    ) {
        app.handle(Event::InventoryRead(Some(Inventory::Absent)));
    }
}

/// Add one curated attribute, failing loudly if the state machine refused.
fn add(app: &mut App, attr: &str) {
    ensure_inventory(app);
    let response = app.handle(Event::PackageAdded(attr.to_string()));
    assert!(
        response.refusal.is_none(),
        "add {attr}: {:?}",
        response.refusal
    );
}

/// Remove one managed attribute, failing loudly if the state machine refused.
fn remove(app: &mut App, attr: &str) {
    ensure_inventory(app);
    let response = app.handle(Event::PackageRemoved(attr.to_string()));
    assert!(
        response.refusal.is_none(),
        "remove {attr}: {:?}",
        response.refusal
    );
}

/// Drive the app to a plan that is built and validated successfully.
fn app_with_plan(success: bool) -> App {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, success);
    app
}

// -- 1. discover ------------------------------------------------------------

#[test]
fn the_initial_state_is_discover_and_nothing_is_editable_yet() {
    let mut app = App::new();
    assert_eq!(app.step(), Step::Discover);
    assert!(app.discovery().is_none());
    assert!(!app.editable(), "no discovery, so no editable layout");
    assert_eq!(app.apply_readiness(), Err(RefusalCode::LayoutNotEditable));

    let response = app.handle(Event::Discovered(classic_home()));
    assert_eq!(
        response.intents,
        vec![Intent::ReadInventory],
        "discovery is followed by a read-only inventory of the sidecar"
    );
    assert!(response.refusal.is_none());
    assert_eq!(app.inventory(), &InventoryState::Pending);
    assert_eq!(app.step(), Step::Discover);
    assert!(app.editable());
    assert_eq!(
        app.config_root(),
        Some(PathBuf::from("/home/tester/.config/home-manager"))
    );

    // A flake layout is editable, and its root is the flake root.
    let mut app = App::new();
    app.handle(Event::Discovered(flake_home()));
    assert!(app.editable());
    assert_eq!(
        app.config_root(),
        Some(PathBuf::from("/home/tester/dotfiles"))
    );

    // A layout this application must not write is not editable.
    let mut app = App::new();
    app.handle(Event::Discovered(nixos()));
    assert!(!app.editable());
    assert_eq!(app.apply_readiness(), Err(RefusalCode::LayoutNotEditable));

    let mut app = App::new();
    app.handle(Event::Discovered(profile_only()));
    assert!(!app.editable());
    assert_eq!(
        app.discovery()
            .expect("discovery")
            .layout
            .generations()
            .len(),
        1,
        "generations are available even when nothing is editable"
    );
}

// -- 2. catalog -------------------------------------------------------------

#[test]
fn searching_only_produces_an_intent() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    let response = app.handle(Event::SearchSubmitted {
        query: "fire".to_string(),
        filters: Filters::default(),
        page: 1,
        per_page: 20,
    });

    assert_eq!(response.intents.len(), 1);
    match &response.intents[0] {
        Intent::Search {
            query,
            page,
            per_page,
            ..
        } => {
            assert_eq!(query, "fire");
            assert_eq!((*page, *per_page), (1, 20));
        }
        other => panic!("expected Search, got {other:?}"),
    }
    assert!(response.refusal.is_none());
    assert_eq!(app.step(), Step::Catalog);
    assert!(!app.catalog().searched, "no results yet");

    app.handle(Event::SearchResults {
        hits: vec![hit("firefox")],
        total: 1,
        page: 1,
        pages: 1,
    });
    assert!(app.catalog().searched);
    assert_eq!(app.catalog().hits[0].attr, "firefox");
    assert_eq!(app.catalog().total, 1);
}

// -- 3. empty selection -----------------------------------------------------

#[test]
fn an_empty_selection_cannot_build_a_plan() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    ensure_inventory(&mut app);

    let response = app.handle(Event::PlanRequested);
    assert!(response.intents.is_empty());
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::EmptySelection)
    );
    assert_eq!(app.plan_state(), &PlanState::None);
}

// -- 4. selection changes invalidate ---------------------------------------

#[test]
fn changing_the_selection_invalidates_the_plan_and_the_validation() {
    let mut app = app_with_plan(true);
    assert_eq!(app.plan_state(), &PlanState::Ready);
    assert!(app.validation().is_some());
    let before = app.revision();

    add(&mut app, "ripgrep");

    assert!(app.revision() > before, "the revision must move");
    assert!(app.plan().is_none(), "the old plan is gone");
    assert_eq!(app.plan_state(), &PlanState::None);
    assert!(app.validation().is_none(), "the old result is gone");
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NoPlan));

    // A result for the old revision that arrives late is ignored.
    let response = app.handle(Event::PlanBuilt {
        revision: before,
        plan: plan(),
    });
    assert!(response.intents.is_empty());
    assert!(app.plan().is_none(), "a stale plan must not be adopted");
    app.handle(Event::ValidationFinished {
        revision: before,
        attempt: 1,
        report: validation(true),
    });
    assert!(
        app.validation().is_none(),
        "a stale validation must not be adopted"
    );
}

// -- 5. no plan, no validation ---------------------------------------------

#[test]
fn a_plan_must_exist_and_be_finished_before_validation() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));

    let response = app.handle(Event::ValidationRequested);
    assert!(response.intents.is_empty());
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::NoPlan)
    );

    // A plan that is still being built is not validatable either.
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    let response = app.handle(Event::ValidationRequested);
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::PlanNotReady)
    );
    assert!(response.intents.is_empty());
}

// -- 6. failed validation blocks apply -------------------------------------

#[test]
fn a_failed_validation_blocks_apply() {
    let mut app = app_with_plan(false);
    assert!(!app.validation().expect("validation").report.success);

    assert_eq!(
        app.apply_readiness(),
        Err(RefusalCode::ValidationFailed),
        "the failed build is the reason, not the diff"
    );

    let response = app.handle(Event::ConfirmationRequested);
    assert!(response.intents.is_empty());
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::ValidationFailed)
    );
    assert_ne!(app.step(), Step::Confirm);
}

// -- 7. unreviewed diff blocks apply ---------------------------------------

#[test]
fn an_unreviewed_diff_blocks_apply() {
    let mut app = app_with_plan(true);
    assert_eq!(app.apply_readiness(), Err(RefusalCode::DiffNotReviewed));

    let response = app.handle(Event::ConfirmationRequested);
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DiffNotReviewed)
    );
    assert!(response.intents.is_empty());
    assert_ne!(app.step(), Step::Confirm);

    // Reviewing the diff is not the same as confirming the write.
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Ok(()));
    let response = app.handle(Event::ConfirmationRequested);
    assert!(
        response.intents.is_empty(),
        "showing the warning is not applying"
    );
    assert_eq!(app.step(), Step::Confirm);
    assert_eq!(app.apply(), &ApplyState::Idle, "nothing has been written");
}

// -- 8. explicit confirmation ----------------------------------------------

#[test]
fn apply_requires_the_confirmation_screen() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);

    // Pressing "apply" from any other screen is refused.
    let response = app.handle(Event::ApplyConfirmed);
    assert!(response.intents.is_empty());
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::NotConfirmed)
    );
    assert_eq!(app.apply(), &ApplyState::Idle);

    // Navigation cannot jump to the confirmation screen either.
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    let response = app.handle(Event::StepRequested(Step::Confirm));
    assert!(response.intents.is_empty());
    assert_eq!(
        app.step(),
        Step::Confirm,
        "the gate opened for a reviewed diff"
    );

    // And cancelling returns without applying.
    app.handle(Event::ConfirmationCancelled);
    assert_eq!(app.step(), Step::Validation);
    assert_eq!(app.apply(), &ApplyState::Idle);

    // The real path: review, confirm, apply.
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let response = app.handle(Event::ApplyConfirmed);
    assert_eq!(response.intents.len(), 1);
    match &response.intents[0] {
        Intent::Apply { revision } => assert_eq!(*revision, app.revision()),
        other => panic!("expected Apply, got {other:?}"),
    }
    assert_eq!(app.apply(), &ApplyState::Running);
    assert_eq!(app.step(), Step::BuildLog);
    assert_eq!(app.confirmed_for(), Some(app.revision()));
}

/// A validation that fails before the write must stop it, even on the
/// confirmation screen.
///
/// One request has exactly one outcome, so a *late second result for the same
/// request* is impossible by design (see `a_duplicate_validation_result_is_ignored`).
/// What can still happen is a fresh validation: the user re-validates from the
/// confirmation screen, it fails, and apply must be refused.
#[test]
fn a_failed_revalidation_after_confirmation_blocks_the_apply() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    assert_eq!(app.step(), Step::Confirm);

    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, false);

    let response = app.handle(Event::ApplyConfirmed);
    assert!(response.intents.is_empty());
    assert_eq!(
        response.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::ValidationFailed),
        "the fresh failure is the reason, not the screen"
    );
    assert_eq!(app.apply(), &ApplyState::Idle);
}

// -- 9. switch -------------------------------------------------------------

#[test]
fn switch_is_always_disabled_and_has_no_intent() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);

    assert!(!app.switch_available());
    assert!(
        app.switch_reason().contains("not available"),
        "{}",
        app.switch_reason()
    );
    assert!(
        app.switch_reason().contains("switch"),
        "the reason must name what is missing: {}",
        app.switch_reason()
    );

    // No event produces an activation intent: the only Apply path is the one
    // above, and it is documented as build-only.
    for event in [
        Event::StepRequested(Step::BuildLog),
        Event::HistoryRequested,
        Event::DiffReviewed,
    ] {
        let response = app.handle(event);
        assert!(
            !response
                .intents
                .iter()
                .any(|intent| matches!(intent, Intent::Apply { .. })),
            "only ApplyConfirmed may request a write"
        );
    }
    assert!(strings::APPLY_IS_BUILD_ONLY.contains("does not activate"));
}

// -- 10. history -----------------------------------------------------------

#[test]
fn history_keeps_generations_and_snapshots_apart_and_read_only() {
    let mut app = App::new();
    app.handle(Event::Discovered(profile_only()));
    let response = app.handle(Event::HistoryRequested);
    assert_eq!(response.intents, vec![Intent::LoadHistory]);

    app.handle(Event::HistoryLoaded {
        generations: vec![nhs_app::GenerationSummary {
            id: Some(3),
            link: PathBuf::from("/home/tester/.local/state/nix/profiles/home-manager-3-link"),
            target: Some(PathBuf::from("/nix/store/abc-home-manager-generation")),
            current: true,
            current_source: CurrentSource::Symlink,
        }],
        snapshots: vec![SnapshotSummary {
            id: "1700000000-1-000001".to_string(),
            created_unix_secs: 1_700_000_000,
            outcome: "applied".to_string(),
            files: 2,
        }],
        snapshots_error: None,
        cross_check: Default::default(),
    });

    let history = app.history().expect("history");
    assert_eq!(history.generations.len(), 1);
    assert_eq!(history.snapshots.len(), 1);
    assert_eq!(history.generations[0].id, Some(3));
    assert_eq!(history.snapshots[0].files, 2);
    assert!(history.read_only());
    assert!(history.read_only_reason().contains("not available"));
    assert_eq!(app.step(), Step::History);

    // Nothing in the history flow can be turned into a write.
    let response = app.handle(Event::StepRequested(Step::History));
    assert!(response.intents.is_empty());
}

// -- 11. apply outcome -----------------------------------------------------

#[test]
fn apply_success_and_failure_land_in_different_states() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    app.handle(Event::ApplyFinished {
        revision: app.revision(),
        result: ApplyResult::Applied {
            snapshot_id: "snap-1".to_string(),
            written: vec![PathBuf::from("/home/tester/.config/home-manager/home.nix")],
            inventory: None,
        },
    });
    match app.apply() {
        ApplyState::Applied {
            snapshot_id,
            written,
            ..
        } => {
            assert_eq!(snapshot_id, "snap-1");
            assert_eq!(written.len(), 1);
        }
        other => panic!("expected Applied, got {other:?}"),
    }
    assert_eq!(
        app.build_log().status.as_deref(),
        Some(strings::APPLY_SUCCEEDED)
    );

    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    app.handle(Event::ApplyFinished {
        revision: app.revision(),
        result: ApplyResult::Failed {
            message: "disk full".to_string(),
        },
    });
    match app.apply() {
        ApplyState::Failed { message, .. } => assert_eq!(message, "disk full"),
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(
        app.build_log().status.as_deref(),
        Some(strings::APPLY_FAILED)
    );
}

/// A successful apply consumes the plan and the explicit sets: walking back to
/// the confirmation screen cannot authorise a second write.
#[test]
fn a_written_plan_cannot_be_applied_again() {
    let mut app = app_with_plan(true);
    let applied_revision = app.revision();
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    app.handle(Event::ApplyFinished {
        revision: app.revision(),
        result: ApplyResult::Applied {
            snapshot_id: "snap-1".to_string(),
            written: vec![PathBuf::from("/home/tester/.config/home-manager/home.nix")],
            inventory: None,
        },
    });

    assert!(
        app.additions().is_empty() && app.removals().is_empty(),
        "a successful apply consumes both explicit sets"
    );
    assert!(app.revision() > applied_revision, "the revision moves");
    assert!(app.plan().is_none(), "the written plan is not reusable");

    let reopen = app.handle(Event::ConfirmationRequested);
    assert!(
        reopen.intents.is_empty(),
        "returning to confirm must not authorise another write"
    );
    assert_eq!(
        reopen.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::AlreadyApplied)
    );

    let direct = app.handle(Event::StepRequested(Step::Confirm));
    assert!(direct.intents.is_empty());
    assert_eq!(
        direct.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::AlreadyApplied)
    );

    // A new selection is a new revision and may be applied once it is planned,
    // validated and reviewed again. Without a post-apply read the inventory is
    // unknown, so the window re-checks before editing.
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));
    add(&mut app, "ripgrep");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    let again = app.handle(Event::ConfirmationRequested);
    assert!(
        again.refusal.is_none(),
        "a changed selection must be applyable again: {:?}",
        again.refusal
    );
}

/// A result that arrives after the selection changed is still recorded: the write
/// happened, and pretending otherwise would misreport the disk.
#[test]
fn a_late_apply_result_is_recorded_rather_than_dropped() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    let applied_for = app.revision();

    add(&mut app, "ripgrep");
    app.handle(Event::ApplyFinished {
        revision: applied_for,
        result: ApplyResult::Applied {
            snapshot_id: "snap-late".to_string(),
            written: Vec::new(),
            inventory: None,
        },
    });
    match app.apply() {
        ApplyState::Applied {
            revision,
            snapshot_id,
            ..
        } => {
            assert_eq!(*revision, applied_for);
            assert_eq!(snapshot_id, "snap-late");
        }
        other => panic!("expected the write to be recorded, got {other:?}"),
    }
}

// -- 12. log lines are not state -------------------------------------------

#[test]
fn log_and_progress_lines_never_change_the_flow_state() {
    let mut app = app_with_plan(true);
    let before = (app.step(), app.apply().clone(), app.plan_state().clone());

    for text in [
        "applied snapshot 123",
        "switching configuration",
        "error: attribute 'x' missing",
        "rolling back",
    ] {
        app.handle(Event::LogLine {
            stream: LogStream::Stdout,
            text: text.to_string(),
        });
    }
    app.handle(Event::Progress("validating…".to_string()));

    assert_eq!(app.step(), before.0, "a log line is not a transition");
    assert_eq!(app.apply(), &before.1);
    assert_eq!(app.plan_state(), &before.2);
    assert_eq!(app.build_log().lines.len(), 4);
    assert_eq!(app.build_log().status.as_deref(), Some("validating…"));
    assert!(
        app.build_log()
            .lines
            .iter()
            .all(|line| line.text != "switching configuration" || line.stream == LogStream::Stdout),
        "log lines keep their stream"
    );
}

#[test]
fn the_build_log_is_bounded() {
    let mut app = App::new();
    for index in 0..(MAX_LOG_LINES + 25) {
        app.handle(Event::LogLine {
            stream: LogStream::Stderr,
            text: format!("line {index}"),
        });
    }
    let log = app.build_log();
    assert_eq!(log.lines.len(), MAX_LOG_LINES);
    assert_eq!(log.dropped, 25);
    assert_eq!(
        log.lines.last().expect("last").text,
        format!("line {}", MAX_LOG_LINES + 24)
    );
}

// -- settings are part of the selection ------------------------------------

#[test]
fn settings_are_part_of_the_selection_and_invalidate_it_too() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::SettingAdded(nhs_core::Setting {
        path: "programs.git.enable".to_string(),
        value: SettingValue::Bool(true),
        scope: nhs_core::Scope::Home,
    }));
    assert_eq!(app.additions().len(), 0);
    assert_eq!(app.settings().len(), 1);

    // A setting alone is enough to plan.
    ensure_inventory(&mut app);
    let response = app.handle(Event::PlanRequested);
    assert_eq!(response.intents.len(), 1);

    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    assert!(app.validation().is_some());

    app.handle(Event::SettingRemoved("programs.git.enable".to_string()));
    assert!(
        app.plan().is_none(),
        "removing a setting invalidates the plan"
    );
    assert!(app.validation().is_none());
}

// -- the boundary this crate must not cross --------------------------------

/// The app layer must not be able to touch the world. This is the same kind of
/// source scan gate G3 uses for the core, applied to the crate that the GUI will
/// call.
#[test]
fn the_app_layer_has_no_filesystem_process_or_toolkit_dependency() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = 0;
    for entry in std::fs::read_dir(&src).expect("read src") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        checked += 1;
        for needle in [
            "std::fs",
            "std::process",
            "Command::new",
            "std::io::stdin",
            "tauri",
            "iced",
            "slint",
            "eframe",
            "gtk",
        ] {
            assert!(
                !text.contains(needle),
                "{} must not contain `{needle}`: the app layer is pure state",
                path.display()
            );
        }
    }
    assert!(checked >= 2, "expected the app's sources, found {checked}");

    let manifest =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("read manifest");
    for toolkit in ["tauri", "iced", "slint", "eframe", "gtk"] {
        assert!(
            !manifest.contains(toolkit),
            "no UI toolkit may be a dependency of the app layer: {toolkit}"
        );
    }
}

// -- same selection, two plans in flight -----------------------------------

/// Two plans for the same selection are still two different plans.
///
/// Sequence from the review: request A, request B, B finishes and is validated
/// and reviewed, then A arrives late. A must not replace B, and B's validation
/// must not be able to authorise A.
#[test]
fn a_late_plan_for_the_same_selection_cannot_replace_the_reviewed_one() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");

    // Plan A.
    let response = app.handle(Event::PlanRequested);
    let plan_a = match response.intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    // Plan B, same selection.
    let response = app.handle(Event::PlanRequested);
    let plan_b = match response.intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    assert_ne!(plan_a, plan_b, "two requests must have two identities");

    // B arrives first and goes through validation and review.
    app.handle(Event::PlanBuilt {
        revision: plan_b,
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Ok(()));

    // A arrives last.
    app.handle(Event::PlanBuilt {
        revision: plan_a,
        plan: plan(),
    });

    // The plan is still B's, and the readiness still refers to it.
    assert_eq!(app.revision(), plan_b, "B is still the current plan");
    assert_eq!(app.plan_state(), &PlanState::Ready);
    assert_eq!(app.apply_readiness(), Ok(()));

    // And the intent that would be applied carries B's identity, not A's.
    app.handle(Event::ConfirmationRequested);
    let response = app.handle(Event::ApplyConfirmed);
    match response.intents.first() {
        Some(Intent::Apply { revision }) => assert_eq!(*revision, plan_b),
        other => panic!("expected Apply, got {other:?}"),
    }
}

/// A failed plan for a superseded request must not mark the current one failed.
#[test]
fn a_late_plan_failure_for_an_old_request_is_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    let first = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    let second = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    app.handle(Event::PlanBuilt {
        revision: second,
        plan: plan(),
    });

    app.handle(Event::PlanFailed {
        revision: first,
        kind: nhs_app::PlanFailureKind::Other,
        message: "hand-modified block".to_string(),
        inventory: None,
    });
    assert_eq!(
        app.plan_state(),
        &PlanState::Ready,
        "the old failure must not touch the current plan"
    );
    assert!(app.plan().is_some());
}

/// A second result for a request that already produced a plan is ignored.
#[test]
fn a_duplicate_plan_result_is_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    let request = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    let mut first = plan();
    first.notes = vec!["first".to_string()];
    app.handle(Event::PlanBuilt {
        revision: request,
        plan: first,
    });
    let mut second = plan();
    second.notes = vec!["second".to_string()];
    app.handle(Event::PlanBuilt {
        revision: request,
        plan: second,
    });
    assert_eq!(
        app.plan().expect("plan").notes,
        vec!["first".to_string()],
        "the first result for a request wins; a duplicate is a bug, not a replacement"
    );
}

/// Two validation runs for the same plan: the older result cannot overwrite the
/// newer one, in either direction.
#[test]
fn validation_results_are_ordered_by_attempt() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });

    let first = request_validation(&mut app);
    let second = request_validation(&mut app);
    assert_ne!(first, second, "each run has its own number");

    // The newer run reports failure, then the older run reports success late.
    finish_validation(&mut app, second, false);
    finish_validation(&mut app, first, true);

    let validation = app.validation().expect("a result");
    assert!(
        !validation.report.success,
        "the late success of an older run must not overwrite the newer failure"
    );
    app.handle(Event::DiffReviewed);
    assert_eq!(
        app.apply_readiness(),
        Err(RefusalCode::ValidationFailed),
        "the current result is the failure, so apply stays blocked"
    );
}

/// A validation result with no request behind it is refused.
#[test]
fn a_validation_result_without_a_request_is_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });

    app.handle(Event::ValidationFinished {
        revision: app.revision(),
        attempt: 0,
        report: validation(true),
    });
    assert!(
        app.validation().is_none(),
        "attempt 0 means nothing was asked for"
    );
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NotValidated));
}

/// Re-discovery that finds a different layout invalidates a plan staged against
/// the old one; a refresh of the same layout keeps it.
#[test]
fn rediscovery_invalidates_a_plan_only_when_the_layout_moved() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    let revision = app.revision();

    // Same layout again: a refresh, nothing to invalidate.
    app.handle(Event::Discovered(classic_home()));
    assert_eq!(
        app.revision(),
        revision,
        "an identical layout is not a change"
    );
    assert!(app.plan().is_some());
    assert!(app.validation().is_some());

    // A different layout: the plan was staged against other paths.
    app.handle(Event::Discovered(flake_home()));
    assert!(app.plan().is_none(), "the plan belonged to the old tree");
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NoPlan));
}

// -- layout identity and duplicate results (review round 3) ------------------

/// A plan that is still being built must not survive a layout change.
///
/// The failure this guards: `Planning` has no `plan` value yet, so an
/// "invalidate only if something exists" rule would let the old layout's result
/// arrive after the switch and be adopted.
#[test]
fn a_pending_plan_is_invalidated_by_a_layout_change() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    let stale = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    assert_eq!(app.plan_state(), &PlanState::Pending);

    // The user re-discovers and gets a different layout while the plan is in
    // flight.
    app.handle(Event::Discovered(flake_home()));
    assert_ne!(app.revision(), stale, "the pending request must be voided");

    app.handle(Event::PlanBuilt {
        revision: stale,
        plan: plan(),
    });
    assert!(
        app.plan().is_none(),
        "a plan built against the old layout must not be adopted"
    );
    assert_eq!(app.plan_state(), &PlanState::None);
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NoPlan));
}

/// The flake attribute decides which `homeConfigurations.<attr>` a plan targets,
/// so a re-discovery that changes only the attribute invalidates the plan.
#[test]
fn a_different_flake_attribute_invalidates_the_plan() {
    let mut app = App::new();
    app.handle(Event::Discovered(flake_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Ok(()));

    // Same root, same main file, different attribute: another target.
    app.handle(Event::Discovered(discovery(Layout::FlakeHome {
        root: PathBuf::from("/home/tester/dotfiles"),
        main_file: PathBuf::from("/home/tester/dotfiles/home.nix"),
        attr: "someone-else".to_string(),
    })));

    assert!(app.plan().is_none(), "the plan targeted another attribute");
    assert!(app.validation().is_none());
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NoPlan));
}

/// One validation request produces exactly one outcome: a second result for the
/// same request is a duplicate and must not overwrite the first.
#[test]
fn a_duplicate_validation_result_is_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });

    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, false);
    assert!(!app.validation().expect("validation").report.success);

    // The same request reports success afterwards. That must not unlock apply.
    finish_validation(&mut app, attempt, true);
    let validation = app.validation().expect("validation");
    assert!(
        !validation.report.success,
        "the first outcome of a request is its outcome"
    );
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Err(RefusalCode::ValidationFailed));

    // A *new* request is allowed to report, and its result counts.
    let next = request_validation(&mut app);
    assert_ne!(next, attempt);
    finish_validation(&mut app, next, true);
    assert!(app.validation().expect("validation").report.success);
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Ok(()));
}

/// Reviewing before validating must work: a new validation voids the old
/// *result*, not the user's acknowledgement of the diff.
#[test]
fn reviewing_before_validating_survives_the_validation() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });

    // The order a person actually uses.
    app.handle(Event::DiffReviewed);
    let attempt = request_validation(&mut app);
    assert_eq!(
        app.review(),
        ReviewState::Acknowledged {
            revision: app.revision()
        },
        "validating must not discard the review"
    );
    finish_validation(&mut app, attempt, true);

    app.handle(Event::ConfirmationRequested);
    assert_eq!(app.step(), Step::Confirm);
    let response = app.handle(Event::ApplyConfirmed);
    assert_eq!(response.intents.len(), 1, "the write is requested");

    // A *new plan* still clears everything, review included.
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    add(&mut app, "ripgrep");
    assert_eq!(app.review(), ReviewState::NotReviewed);
}

/// Asking for detection produces exactly one intent, and the answer lands.
#[test]
fn discovery_can_be_requested_and_reported() {
    let mut app = App::new();
    let response = app.handle(Event::DiscoverRequested);
    assert_eq!(response.intents, vec![Intent::Discover]);
    assert!(response.refusal.is_none());
    assert!(app.discovery().is_none(), "asking is not the answer");

    app.handle(Event::Discovered(classic_home()));
    assert!(app.editable());
    assert_eq!(app.step(), Step::Discover);

    // Asking again is allowed: re-detection after the user changed something.
    let response = app.handle(Event::DiscoverRequested);
    assert_eq!(response.intents, vec![Intent::Discover]);

    // A failed detection is reported, not swallowed.
    app.handle(Event::DiscoveryFailed("permission denied".to_string()));
    assert_eq!(app.discovery_error(), Some("permission denied"));
}

/// Re-detecting after a plan exists must go through the same invalidation gate.
#[test]
fn a_re_detection_that_moves_the_layout_voids_the_plan() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    assert_eq!(app.apply_readiness(), Ok(()));

    // Same layout: the plan survives a refresh.
    let _ = app.handle(Event::DiscoverRequested);
    app.handle(Event::Discovered(classic_home()));
    assert!(app.plan().is_some());

    // Different layout: it does not.
    let _ = app.handle(Event::DiscoverRequested);
    app.handle(Event::Discovered(flake_home()));
    assert!(app.plan().is_none());
    assert_eq!(app.apply_readiness(), Err(RefusalCode::NoPlan));
}

// -- 9. read-only inventory (M7-hm WP3.1) ----------------------------------

fn managed(packages: &[&str]) -> Inventory {
    Inventory::Valid(ManagedBlock {
        packages: packages.iter().map(|name| (*name).to_string()).collect(),
    })
}

#[test]
fn discovery_requests_an_inventory_read_and_accepts_it() {
    let mut app = App::new();
    let response = app.handle(Event::Discovered(classic_home()));
    assert_eq!(response.intents, vec![Intent::ReadInventory]);
    assert_eq!(app.inventory(), &InventoryState::Pending);

    let response = app.handle(Event::InventoryRead(Some(managed(&["firefox", "ripgrep"]))));
    assert!(response.intents.is_empty());
    match app.inventory() {
        InventoryState::Loaded(Inventory::Valid(block)) => {
            assert_eq!(block.packages, vec!["firefox", "ripgrep"]);
        }
        other => panic!("expected Loaded(Valid), got {other:?}"),
    }
}

#[test]
fn a_late_inventory_read_cannot_replace_the_current_one() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));
    app.handle(Event::InventoryRead(Some(managed(&["stale"]))));
    match app.inventory() {
        InventoryState::Loaded(Inventory::Valid(block)) => {
            assert_eq!(block.packages, vec!["firefox"]);
        }
        other => panic!("expected the first read, got {other:?}"),
    }
}

#[test]
fn an_uneditable_layout_is_not_applicable_not_absent() {
    let mut app = App::new();
    app.handle(Event::Discovered(profile_only()));
    app.handle(Event::InventoryRead(None));
    assert_eq!(app.inventory(), &InventoryState::NotApplicable);

    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Absent)));
    assert_eq!(
        app.inventory(),
        &InventoryState::Loaded(Inventory::Absent),
        "an editable layout with no sidecar is a different fact"
    );
}

#[test]
fn an_invalid_inventory_is_kept_verbatim() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Invalid(
        InventoryProblem::NotImported,
    ))));
    match app.inventory() {
        InventoryState::Loaded(Inventory::Invalid(InventoryProblem::NotImported)) => {}
        other => panic!("expected Loaded(Invalid), got {other:?}"),
    }
}

#[test]
fn a_layout_change_drops_the_previous_inventory() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));

    let response = app.handle(Event::Discovered(flake_home()));
    assert_eq!(response.intents, vec![Intent::ReadInventory]);
    assert_eq!(app.inventory(), &InventoryState::Pending);

    app.handle(Event::InventoryRead(Some(Inventory::Absent)));
    assert_eq!(app.inventory(), &InventoryState::Loaded(Inventory::Absent));
}

#[test]
fn discovery_failure_clears_the_inventory() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));
    app.handle(Event::DiscoveryFailed("boom".to_string()));
    assert_eq!(app.inventory(), &InventoryState::Unknown);
}

#[test]
fn reading_the_inventory_does_not_invalidate_a_plan() {
    let mut app = app_with_plan(true);
    let revision = app.revision();
    let attempt = app.validation_attempt();

    let response = app.handle(Event::Discovered(classic_home()));
    assert_eq!(response.intents, vec![Intent::ReadInventory]);
    // Same shape as the plan was built on: no create/rewrite change, so the
    // plan is still the one the user reviewed.
    app.handle(Event::InventoryRead(Some(Inventory::Absent)));

    assert_eq!(app.revision(), revision, "the inventory is not a selection");
    assert_eq!(app.validation_attempt(), attempt);
    assert_eq!(app.plan_state(), &PlanState::Ready);
}

// -- 10. explicit add and remove (M7-hm WP3.2) ------------------------------

fn app_with_managed(packages: &[&str]) -> App {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(packages))));
    app
}

#[test]
fn add_and_remove_are_separate_operations() {
    let mut app = app_with_managed(&["firefox"]);

    add(&mut app, "ripgrep");
    assert_eq!(app.additions(), ["ripgrep".to_string()]);
    assert!(app.removals().is_empty());
    assert!(app.is_added("ripgrep"));
    assert!(!app.is_removed("ripgrep"));

    remove(&mut app, "firefox");
    assert_eq!(app.removals(), ["firefox".to_string()]);
    assert!(app.is_removed("firefox"));

    // Adding a removed attr cancels the removal; it is not a second addition.
    add(&mut app, "firefox");
    assert!(app.removals().is_empty(), "the removal is cancelled");
    assert!(
        !app.is_added("firefox"),
        "a managed attr is not an addition"
    );

    // Removing an added attr cancels the addition.
    remove(&mut app, "ripgrep");
    assert!(app.additions().is_empty(), "the addition is cancelled");
    assert!(app.removals().is_empty(), "nothing was managed to remove");
}

#[test]
fn a_repeated_add_keeps_one_copy() {
    let mut app = app_with_managed(&[]);
    add(&mut app, "firefox");
    add(&mut app, "firefox");
    assert_eq!(app.additions(), ["firefox".to_string()]);
}

#[test]
fn adding_a_managed_or_uncurated_attr_changes_no_set() {
    let mut app = app_with_managed(&["firefox"]);
    add(&mut app, "firefox");
    assert!(
        app.additions().is_empty(),
        "already managed is not an addition"
    );

    add(&mut app, "not-a-curated-attribute");
    assert!(
        app.additions().is_empty(),
        "the GUI has no package source outside the curated catalogue"
    );
}

#[test]
fn removing_an_unmanaged_or_uncurated_attr_changes_no_set() {
    let mut app = app_with_managed(&["firefox"]);
    remove(&mut app, "firefox-bin");
    assert!(app.removals().is_empty(), "an exact attr is required");
    remove(&mut app, "firefox");
    assert_eq!(app.removals(), ["firefox".to_string()]);
    remove(&mut app, "firefox");
    assert_eq!(app.removals(), ["firefox".to_string()], "still one copy");
}

#[test]
fn every_explicit_operation_invalidates_the_derived_state() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let before = app.revision();

    // A no-op add still counts as one rule: the revision moves and the plan,
    // validation, review and confirmation cannot outlive it.
    add(&mut app, "firefox");

    assert!(app.revision() > before, "the revision must move");
    assert!(app.plan().is_none(), "the old plan is gone");
    assert_eq!(app.plan_state(), &PlanState::None);
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.confirmed_for(), None);
}

#[test]
fn a_search_never_touches_the_sets_or_the_plan() {
    let mut app = app_with_plan(true);
    let revision = app.revision();
    let additions = app.additions().to_vec();
    let removals = app.removals().to_vec();

    app.handle(Event::SearchSubmitted {
        query: "ripgrep".to_string(),
        filters: Filters::default(),
        page: 2,
        per_page: 20,
    });
    app.handle(Event::SearchResults {
        hits: vec![],
        total: 0,
        page: 2,
        pages: 0,
    });

    assert_eq!(app.revision(), revision, "a search is not a selection");
    assert_eq!(app.additions(), additions);
    assert_eq!(app.removals(), removals);
    assert_eq!(app.plan_state(), &PlanState::Ready, "the plan survives");
}

#[test]
fn removing_the_last_package_is_a_reviewable_plan() {
    let mut app = app_with_managed(&["firefox"]);
    remove(&mut app, "firefox");

    assert!(app.managed_packages() == ["firefox".to_string()]);
    assert!(
        app.desired_packages().is_empty(),
        "nothing remains after the plan"
    );
    assert!(app.has_explicit_changes());

    let response = app.handle(Event::PlanRequested);
    match response.intents.first() {
        Some(Intent::BuildPlan {
            additions,
            removals,
            ..
        }) => {
            assert!(additions.is_empty());
            assert_eq!(removals, &["firefox".to_string()]);
        }
        other => panic!("expected BuildPlan, got {other:?}"),
    }
}

#[test]
fn explicitly_clearing_everything_differs_from_never_selecting() {
    let mut app = app_with_managed(&["firefox"]);
    assert_eq!(
        app.handle(Event::PlanRequested)
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::EmptySelection),
        "nothing was requested"
    );

    remove(&mut app, "firefox");
    assert!(
        app.handle(Event::PlanRequested).refusal.is_none(),
        "removing every managed package is an explicit request"
    );
}

#[test]
fn an_invalid_inventory_refuses_add_remove_and_plan() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Invalid(
        InventoryProblem::NotImported,
    ))));

    assert_eq!(
        app.handle(Event::PackageAdded("firefox".to_string()))
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryInvalid)
    );
    assert_eq!(
        app.handle(Event::PackageRemoved("firefox".to_string()))
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryInvalid)
    );
    assert_eq!(
        app.handle(Event::PlanRequested)
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryInvalid)
    );
    assert!(app.additions().is_empty() && app.removals().is_empty());
}

#[test]
fn a_pending_inventory_refuses_explicit_operations() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    assert_eq!(app.inventory(), &InventoryState::Pending);

    assert_eq!(
        app.handle(Event::PackageAdded("firefox".to_string()))
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryPending)
    );
    assert_eq!(
        app.handle(Event::PlanRequested)
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryPending)
    );
}

#[test]
fn a_fresh_inventory_failure_replaces_the_snapshot_and_keeps_the_sets() {
    let mut app = app_with_managed(&["firefox"]);
    add(&mut app, "ripgrep");
    let revision = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    let before = app.revision();

    app.handle(Event::PlanFailed {
        revision,
        kind: nhs_app::PlanFailureKind::InventoryChanged,
        message: "`firefox` is no longer managed".to_string(),
        inventory: Some(managed(&["firefox"])),
    });

    assert!(app.revision() > before, "the stale revision is void");
    assert_eq!(
        app.additions(),
        ["ripgrep".to_string()],
        "the user's explicit set is kept until a re-check"
    );
    assert!(app.plan().is_none());
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    match app.plan_state() {
        PlanState::Failed { code, .. } => assert_eq!(*code, "inventory_changed"),
        other => panic!("expected a failed plan, got {other:?}"),
    }
    match app.inventory() {
        InventoryState::Loaded(Inventory::Valid(block)) => {
            assert_eq!(block.packages, vec!["firefox"]);
        }
        other => panic!("expected the fresh inventory, got {other:?}"),
    }
}

#[test]
fn an_ordinary_plan_failure_only_fails_the_plan() {
    let mut app = app_with_managed(&["firefox"]);
    add(&mut app, "ripgrep");
    let revision = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    let before = app.revision();

    app.handle(Event::PlanFailed {
        revision,
        kind: nhs_app::PlanFailureKind::Other,
        message: "hand-modified block".to_string(),
        inventory: None,
    });

    assert_eq!(app.revision(), before, "nothing about the selection moved");
    assert_eq!(app.additions(), ["ripgrep".to_string()]);
    assert!(app.plan().is_none());
    match app.plan_state() {
        PlanState::Failed { code, .. } => assert_eq!(*code, "plan_failed"),
        other => panic!("expected a failed plan, got {other:?}"),
    }
}

#[test]
fn an_apply_failure_keeps_the_explicit_sets() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    let revision = app.revision();

    app.handle(Event::ApplyFinished {
        revision,
        result: ApplyResult::Failed {
            message: "build failed".to_string(),
        },
    });

    assert_eq!(
        app.additions(),
        ["firefox".to_string()],
        "no removal is claimed"
    );
    assert!(matches!(app.apply(), ApplyState::Failed { .. }));
}

#[test]
fn the_desired_set_is_computed_from_the_snapshot_for_display() {
    let mut app = app_with_managed(&["firefox", "ripgrep"]);
    remove(&mut app, "firefox");
    add(&mut app, "zoxide");
    assert_eq!(
        app.desired_packages(),
        ["ripgrep".to_string(), "zoxide".to_string()]
    );
}

#[test]
fn a_recheck_prunes_a_removal_the_sidecar_no_longer_lists() {
    let mut app = app_with_managed(&["firefox", "ripgrep"]);
    remove(&mut app, "firefox");
    let revision = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    // The attribute vanished externally before the plan was built.
    app.handle(Event::PlanFailed {
        revision,
        kind: nhs_app::PlanFailureKind::InventoryChanged,
        message: "`firefox` is no longer managed".to_string(),
        inventory: Some(managed(&["ripgrep"])),
    });
    assert_eq!(
        app.removals(),
        ["firefox".to_string()],
        "the explicit removal is kept until a re-check"
    );
    let before = app.revision();

    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["ripgrep"]))));

    assert!(
        app.removals().is_empty(),
        "the re-check drops a removal that no longer names a managed attr"
    );
    assert!(app.revision() > before, "the stale state is void");
    assert!(!app.has_explicit_changes(), "there is nothing left to plan");
    assert!(app.plan().is_none());
    assert_eq!(app.plan_state(), &PlanState::None);
}

#[test]
fn a_recheck_on_an_absent_sidecar_clears_stale_removals() {
    let mut app = app_with_managed(&["firefox"]);
    remove(&mut app, "firefox");

    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Absent)));

    assert!(
        app.removals().is_empty(),
        "an absent sidecar has no managed attr to remove"
    );
    assert_eq!(app.inventory(), &InventoryState::Loaded(Inventory::Absent));
    assert!(!app.has_explicit_changes());
}

#[test]
fn a_recheck_keeps_an_addition_that_became_managed() {
    // The plan was built while the sidecar existed (an empty Valid block), so
    // a re-check that only grows the managed set keeps the same file operation.
    let mut app = app_with_managed(&[]);
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = app.revision();

    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));

    assert_eq!(
        app.additions(),
        ["firefox".to_string()],
        "the union holds one copy, so the addition is harmless"
    );
    assert_eq!(
        app.revision(),
        revision,
        "a harmless overlap does not discard a valid plan"
    );
    assert_eq!(app.plan_state(), &PlanState::Ready);

    // The overlap must not need two clicks: one Remove drops the redundant
    // addition and records the actual removal.
    remove(&mut app, "firefox");
    assert!(
        app.additions().is_empty(),
        "the redundant addition is dropped"
    );
    assert_eq!(
        app.removals(),
        ["firefox".to_string()],
        "the managed attr is recorded as removed in the same operation"
    );
    assert!(
        app.desired_packages().is_empty(),
        "the desired set loses the attr in one click"
    );
}

#[test]
fn a_recheck_that_changes_the_sidecar_shape_clears_a_reviewed_plan() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Absent)));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: create_plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = app.revision();

    // The sidecar appeared externally: the plan would create a file that now
    // exists, so it must not survive the re-check even though the desired set
    // is unchanged.
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));

    assert_eq!(
        app.additions(),
        ["firefox".to_string()],
        "the explicit addition stays"
    );
    assert!(
        app.revision() > revision,
        "the stale plan's revision is void"
    );
    assert!(app.plan().is_none());
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.confirmed_for(), None);
}

#[test]
fn a_discovery_failure_voids_a_reviewed_plan_but_keeps_the_explicit_set() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(Inventory::Absent)));
    add(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: create_plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = app.revision();

    app.handle(Event::DiscoveryFailed("permission denied".to_string()));

    assert_eq!(app.inventory(), &InventoryState::Unknown);
    assert_eq!(
        app.additions(),
        ["firefox".to_string()],
        "the user's explicit edit survives a failed discovery"
    );
    assert!(app.revision() > revision, "the unreviewable plan is void");
    assert!(app.plan().is_none());
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.confirmed_for(), None);

    // Re-discovering a sidecar that now exists must not resurrect the plan.
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["firefox"]))));
    assert!(app.plan().is_none());
    assert_eq!(app.additions(), ["firefox".to_string()]);
}

#[test]
fn a_recheck_that_prunes_a_removal_clears_a_reviewed_plan() {
    let mut app = app_with_managed(&["firefox", "ripgrep"]);
    remove(&mut app, "firefox");
    app.handle(Event::PlanRequested);
    app.handle(Event::PlanBuilt {
        revision: app.revision(),
        plan: plan(),
    });
    let attempt = request_validation(&mut app);
    finish_validation(&mut app, attempt, true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    let revision = app.revision();

    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::InventoryRead(Some(managed(&["ripgrep"]))));

    assert!(app.removals().is_empty(), "the stale removal is pruned");
    assert!(app.revision() > revision, "the reviewed plan is void");
    assert!(app.plan().is_none());
    assert!(app.validation().is_none());
    assert_eq!(app.review(), ReviewState::NotReviewed);
    assert_eq!(app.confirmed_for(), None);
}

#[test]
fn notices_report_already_managed_without_changing_desired() {
    let mut app = app_with_managed(&["firefox"]);
    search_hits(&mut app, vec![hit_named("firefox", "Firefox")]);
    let desired = app.desired_packages();

    let notices = app.notices();
    assert!(notices
        .iter()
        .any(|notice| { notice.code == NoticeCode::AlreadyManaged && notice.attr == "firefox" }));
    assert_eq!(
        app.desired_packages(),
        desired,
        "a notice is not a selection"
    );

    let response = app.handle(Event::PackageAdded("firefox".to_string()));
    assert!(response.refusal.is_none());
    assert!(app
        .notices()
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyManaged));
}

#[test]
fn notices_report_already_added_without_changing_desired() {
    let mut app = app_with_managed(&[]);
    add(&mut app, "firefox");
    search_hits(&mut app, vec![hit_named("firefox", "Firefox")]);
    let desired = app.desired_packages();

    let notices = app.notices();
    assert!(notices
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyAdded && notice.attr == "firefox"));
    assert_eq!(app.desired_packages(), desired);

    let response = app.handle(Event::PackageAdded("firefox".to_string()));
    assert!(response.refusal.is_none());
    assert!(app
        .notices()
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyAdded));
}

#[test]
fn a_removed_managed_hit_does_not_say_already_managed() {
    let mut app = app_with_managed(&["firefox"]);
    search_hits(&mut app, vec![hit_named("firefox", "Firefox")]);
    remove(&mut app, "firefox");

    let notices = app.notices();
    assert!(
        notices
            .iter()
            .all(|notice| notice.code != NoticeCode::AlreadyManaged),
        "the managed row is Restore, so the notice must not ask for Remove: {notices:?}"
    );
}

#[test]
fn notices_report_a_defensive_remove_of_an_unmanaged_attr() {
    let mut app = app_with_managed(&["firefox"]);
    let desired = app.desired_packages();
    remove(&mut app, "ripgrep");

    let notices = app.notices();
    assert!(notices
        .iter()
        .any(|notice| notice.code == NoticeCode::NotManaged && notice.attr == "ripgrep"));
    assert_eq!(app.desired_packages(), desired, "nothing was removed");
}

#[test]
fn same_name_notice_uses_display_names_but_keeps_exact_attrs() {
    let catalog = notice_catalog(
        r#"
[[entries]]
attr = "firefox"
name = "Firefox"
description = "browser"
category = "internet"

[[entries]]
attr = "firefox-esr"
name = "Firefox"
description = "browser"
category = "internet"
"#,
    );

    let notices = conflict_notices(
        &catalog,
        &["firefox".to_string()],
        &[],
        &[],
        &[hit_named("firefox-esr", "Firefox")],
    );
    let same = notices
        .iter()
        .filter(|notice| notice.code == NoticeCode::SameName)
        .collect::<Vec<_>>();
    assert_eq!(same.len(), 1, "{notices:?}");
    assert_eq!(same[0].related_attrs, ["firefox".to_string()]);
    assert_eq!(same[0].attr, "firefox-esr", "different attrs stay separate");
}

#[test]
fn duplicate_display_names_produce_one_notice_per_hit_and_never_merge() {
    let catalog = notice_catalog(
        r#"
[[entries]]
attr = "firefox"
name = "Firefox"
description = "browser"
category = "internet"

[[entries]]
attr = "firefox-esr"
name = "Firefox"
description = "browser"
category = "internet"
"#,
    );

    let notices = conflict_notices(
        &catalog,
        &["firefox".to_string(), "firefox-esr".to_string()],
        &[],
        &[],
        &[hit_named("firefox-bin", "Firefox")],
    );
    let same = notices
        .iter()
        .filter(|notice| notice.code == NoticeCode::SameName)
        .collect::<Vec<_>>();
    assert_eq!(
        same.len(),
        1,
        "one notice for the affected hit: {notices:?}"
    );
    assert_eq!(
        same[0].related_attrs,
        ["firefox".to_string(), "firefox-esr".to_string()],
        "the related attrs are reported, not merged into one package"
    );
}

#[test]
fn same_name_ignores_a_managed_attr_the_user_removed() {
    let catalog = notice_catalog(
        r#"
[[entries]]
attr = "firefox"
name = "Firefox"
description = "browser"
category = "internet"
"#,
    );
    let notices = conflict_notices(
        &catalog,
        &["firefox".to_string()],
        &[],
        &["firefox".to_string()],
        &[hit_named("firefox-bin", "Firefox")],
    );
    assert!(
        notices
            .iter()
            .all(|notice| notice.code != NoticeCode::SameName),
        "a removed attr is not presented as a managed name conflict: {notices:?}"
    );
}

#[test]
fn a_managed_attr_outside_the_catalogue_has_no_name_notice() {
    let catalog = notice_catalog(
        r#"
[[entries]]
attr = "firefox"
name = "Firefox"
description = "browser"
category = "internet"
"#,
    );
    let notices = conflict_notices(
        &catalog,
        &["myLocalPackage".to_string()],
        &[],
        &[],
        &[hit_named("firefox", "Firefox")],
    );
    assert!(
        notices
            .iter()
            .all(|notice| notice.code != NoticeCode::SameName),
        "an unknown managed name is not evidence of identity: {notices:?}"
    );
}

#[test]
fn same_name_never_matches_the_same_exact_attr() {
    let catalog = notice_catalog(
        r#"
[[entries]]
attr = "firefox"
name = "Firefox"
description = "browser"
category = "internet"
"#,
    );
    let notices = conflict_notices(
        &catalog,
        &["firefox".to_string()],
        &[],
        &[],
        &[hit_named("firefox", "Firefox")],
    );
    assert!(
        notices
            .iter()
            .all(|notice| notice.code != NoticeCode::SameName),
        "an exact attr is not a different package: {notices:?}"
    );
    assert!(notices
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyManaged));
}

#[test]
fn a_plan_failure_clears_a_transient_notice() {
    let mut app = app_with_managed(&["firefox"]);
    add(&mut app, "zoxide");
    app.handle(Event::PackageAdded("firefox".to_string()));
    assert!(app
        .notices()
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyManaged));

    let revision = match app.handle(Event::PlanRequested).intents.first() {
        Some(Intent::BuildPlan { revision, .. }) => *revision,
        other => panic!("expected BuildPlan, got {other:?}"),
    };
    app.handle(Event::PlanFailed {
        revision,
        kind: nhs_app::PlanFailureKind::InventoryChanged,
        message: "changed".to_string(),
        inventory: Some(managed(&[])),
    });

    assert!(app
        .notices()
        .iter()
        .all(|notice| notice.code != NoticeCode::AlreadyManaged));
}

#[test]
fn a_late_inventory_read_does_not_clear_a_transient_notice() {
    let mut app = app_with_managed(&["firefox"]);
    app.handle(Event::PackageAdded("firefox".to_string()));
    assert!(app
        .notices()
        .iter()
        .any(|notice| notice.code == NoticeCode::AlreadyManaged));

    app.handle(Event::InventoryRead(Some(managed(&[]))));
    assert!(
        app.notices()
            .iter()
            .any(|notice| notice.code == NoticeCode::AlreadyManaged),
        "an ignored late read must not clear the current notice"
    );
}

#[test]
fn a_successful_apply_without_a_fresh_read_marks_the_inventory_unknown() {
    let mut app = app_with_plan(true);
    app.handle(Event::DiffReviewed);
    app.handle(Event::ConfirmationRequested);
    app.handle(Event::ApplyConfirmed);
    app.handle(Event::ApplyFinished {
        revision: app.revision(),
        result: ApplyResult::Applied {
            snapshot_id: "snap-1".to_string(),
            written: vec![PathBuf::from("/home/tester/.config/home-manager/home.nix")],
            inventory: None,
        },
    });

    assert_eq!(
        app.inventory(),
        &InventoryState::Unknown,
        "the pre-apply snapshot must not outlive the write"
    );
    assert!(app.additions().is_empty() && app.removals().is_empty());
    assert_eq!(
        app.handle(Event::PlanRequested)
            .refusal
            .map(|refusal| refusal.code),
        Some(RefusalCode::InventoryPending),
        "the window must re-check before deciding ownership again"
    );
}

#[test]
fn flake_requests_are_attempted_and_stale_results_are_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(flake_home()));
    let response = app.handle(Event::FlakeRequested);
    assert_eq!(
        response.intents,
        vec![Intent::LoadFlake { attempt: 1 }],
        "the Flake page asks the adapter for one static read"
    );
    assert_eq!(app.step(), Step::Flake);

    let snapshot = nhs_core::flake::parse_snapshot(
        std::path::Path::new("/home/tester/dotfiles"),
        nhs_core::flake::FileInput::found(
            "/home/tester/dotfiles/flake.nix".into(),
            "{ outputs = { self, ... }: { homeConfigurations.tester = { }; }; }".to_string(),
        ),
        &nhs_core::flake::FileInput::state(
            "/home/tester/dotfiles/flake.lock".into(),
            nhs_core::flake::FileState::Missing,
        ),
        "x86_64",
        "linux",
    );
    app.handle(Event::FlakeLoaded {
        attempt: 2,
        snapshot: Some(Box::new(snapshot.clone())),
    });
    assert!(app.flake().is_none(), "a stale attempt must be ignored");
    app.handle(Event::FlakeLoaded {
        attempt: 1,
        snapshot: Some(Box::new(snapshot)),
    });
    assert!(app.flake().is_some());
    assert!(app.flake_available());
}

fn doctor_report(state: DoctorState, all_absent: bool) -> DoctorReport {
    DoctorReport {
        format_version: 1,
        root: PathBuf::from("/home/tester/.config/home-manager"),
        generated_unix_secs: 1,
        state,
        tools: ToolId::ALL
            .into_iter()
            .map(|id| ToolReport {
                id,
                availability: if all_absent || !id.is_runnable() {
                    ToolAvailability::Absent
                } else {
                    ToolAvailability::Found {
                        path: PathBuf::from(format!("/bin/{}", id.name())),
                        version: nhs_core::doctor::VersionState::Unknown,
                    }
                },
                run: ToolRunState::NotRun,
                command: None,
                elapsed_ms: 0,
            })
            .collect(),
        files: Vec::new(),
        diagnostics: Vec::new(),
        previews: Vec::new(),
        limits: DoctorLimits::default(),
        unknowns: Vec::new(),
    }
}

fn doctor_report_with_preview() -> DoctorReport {
    let mut report = doctor_report(DoctorState::Complete, false);
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    for tool in &mut report.tools {
        if tool.id == ToolId::Nixfmt {
            tool.availability = ToolAvailability::Found {
                path: PathBuf::from("/bin/nixfmt"),
                version: nhs_core::doctor::VersionState::Unknown,
            };
        }
    }
    report.previews.push(FormatPreview {
        file: file.clone(),
        changed: true,
        expected_sha256: Sha256::of_bytes(b"{ }"),
        diff: "--- old\n+++ new\n".to_string(),
    });
    report
}

#[test]
fn doctor_requests_are_attempted_and_stale_results_are_ignored() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    let response = app.handle(Event::DoctorRequested);
    assert_eq!(
        response.intents,
        vec![Intent::LoadDoctor {
            attempt: 1,
            root: PathBuf::from("/home/tester/.config/home-manager"),
        }],
        "Doctor asks the adapter for one bounded run"
    );
    assert_eq!(app.step(), Step::Doctor);
    assert_eq!(app.doctor_status(), DoctorStatus::Running);

    app.handle(Event::DoctorFinished {
        attempt: 2,
        result: DoctorResult::Failed {
            code: "stale".to_string(),
            detail: "old".to_string(),
        },
    });
    assert_eq!(app.doctor_status(), DoctorStatus::Running);

    app.handle(Event::DoctorFinished {
        attempt: 1,
        result: DoctorResult::Report(Box::new(doctor_report(DoctorState::Complete, true))),
    });
    assert_eq!(app.doctor_status(), DoctorStatus::ToolsAbsent);
    assert!(app.doctor().is_some());

    let response = app.handle(Event::StepRequested(Step::Doctor));
    assert!(matches!(
        response.intents.first(),
        Some(Intent::LoadDoctor { .. })
    ));
}

#[test]
fn doctor_root_boundary_rejects_system_and_missing_roots_without_an_intent() {
    let mut app = App::new();
    app.handle(Event::Discovered(nixos()));
    let response = app.handle(Event::DoctorRequested);
    assert!(response.intents.is_empty());
    assert_eq!(app.doctor_status(), DoctorStatus::SystemRootNotSupported);
    assert!(!app.doctor_available());
    assert_eq!(app.step(), Step::Doctor);

    let mut app = App::new();
    app.handle(Event::Discovered(profile_only()));
    let response = app.handle(Event::DoctorRequested);
    assert!(response.intents.is_empty());
    assert_eq!(app.doctor_status(), DoctorStatus::NoConfigRoot);
    assert!(!app.doctor_available());
}

#[test]
fn a_layout_change_invalidates_a_doctor_report() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: 1,
        result: DoctorResult::Report(Box::new(doctor_report(DoctorState::Complete, false))),
    });
    assert_eq!(app.doctor_status(), DoctorStatus::Complete);

    app.handle(Event::Discovered(nixos()));
    assert_eq!(app.doctor_status(), DoctorStatus::Idle);
    assert!(app.doctor().is_none());
    assert!(!app.doctor_available());
}

#[test]
fn doctor_fix_requires_review_validation_and_explicit_apply() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: app.doctor_attempt(),
        result: DoctorResult::Report(Box::new(doctor_report_with_preview())),
    });
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    let hash = Sha256::of_bytes(b"{ }");
    let response = app.handle(Event::DoctorFixRequested {
        path: file.clone(),
        expected_sha256: hash,
    });
    let fix_attempt = app.doctor_fix().attempt;
    assert!(matches!(
        response.intents.first(),
        Some(Intent::BuildDoctorFix { attempt, .. }) if *attempt == fix_attempt
    ));
    assert_eq!(app.doctor_fix().state, DoctorFixState::Pending);

    app.handle(Event::DoctorFixBuilt {
        attempt: fix_attempt,
        plan: Plan::default(),
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::Ready);

    let refused = app.handle(Event::DoctorFixValidationRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixNotReviewed)
    );
    app.handle(Event::DoctorFixReviewed);
    let refused = app.handle(Event::DoctorFixApplyRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixNotValidated),
        "apply before validation must be refused"
    );
    let validated = app.handle(Event::DoctorFixValidationRequested);
    assert!(matches!(
        validated.intents.first(),
        Some(Intent::ValidateDoctorFix { attempt }) if *attempt == fix_attempt
    ));
    app.handle(Event::DoctorFixValidated {
        attempt: fix_attempt,
        report: validation(true),
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::Validated);

    let apply = app.handle(Event::DoctorFixApplyRequested);
    assert!(matches!(
        apply.intents.first(),
        Some(Intent::ApplyDoctorFix { attempt }) if *attempt == fix_attempt
    ));
    app.handle(Event::DoctorFixApplied {
        attempt: fix_attempt,
        result: ApplyResult::Applied {
            snapshot_id: "snap-format".to_string(),
            written: vec![file],
            inventory: None,
        },
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::Applied);
    assert!(
        app.doctor().is_none(),
        "the preview must be stale after apply"
    );
}

#[test]
fn doctor_fix_rejects_a_stale_preview_and_a_failed_validation() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: app.doctor_attempt(),
        result: DoctorResult::Report(Box::new(doctor_report_with_preview())),
    });
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    let refused = app.handle(Event::DoctorFixRequested {
        path: file,
        expected_sha256: Sha256::of_bytes(b"changed"),
    });
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixUnavailable)
    );

    app.handle(Event::DoctorFixFailed {
        attempt: app.doctor_fix().attempt,
        code: DoctorFixFailure::StaleCandidate,
        detail: "changed".to_string(),
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::Stale);
}

#[test]
fn doctor_fix_failed_validation_blocks_apply() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: app.doctor_attempt(),
        result: DoctorResult::Report(Box::new(doctor_report_with_preview())),
    });
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    app.handle(Event::DoctorFixRequested {
        path: file,
        expected_sha256: Sha256::of_bytes(b"{ }"),
    });
    app.handle(Event::DoctorFixBuilt {
        attempt: app.doctor_fix().attempt,
        plan: Plan::default(),
    });
    app.handle(Event::DoctorFixReviewed);
    app.handle(Event::DoctorFixValidationRequested);
    app.handle(Event::DoctorFixValidated {
        attempt: app.doctor_fix().attempt,
        report: validation(false),
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::ValidationFailed);
    let refused = app.handle(Event::DoctorFixApplyRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixNotValidated)
    );
}

#[test]
fn doctor_fix_validation_unavailable_keeps_preview_and_blocks_apply() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: app.doctor_attempt(),
        result: DoctorResult::Report(Box::new(doctor_report_with_preview())),
    });
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    app.handle(Event::DoctorFixRequested {
        path: file,
        expected_sha256: Sha256::of_bytes(b"{ }"),
    });
    app.handle(Event::DoctorFixBuilt {
        attempt: app.doctor_fix().attempt,
        plan: Plan::default(),
    });
    app.handle(Event::DoctorFixReviewed);
    app.handle(Event::DoctorFixValidationRequested);
    app.handle(Event::DoctorFixFailed {
        attempt: app.doctor_fix().attempt,
        code: DoctorFixFailure::ValidationUnavailable,
        detail: "no build for this layout".to_string(),
    });
    assert_eq!(
        app.doctor_fix().state,
        DoctorFixState::ValidationUnavailable
    );
    assert!(app.doctor().is_some(), "the preview must remain visible");
    let refused = app.handle(Event::DoctorFixApplyRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixNotValidated)
    );
}

#[test]
fn doctor_rerun_clears_the_format_fix_and_review() {
    let mut app = App::new();
    app.handle(Event::Discovered(classic_home()));
    app.handle(Event::DoctorRequested);
    app.handle(Event::DoctorFinished {
        attempt: app.doctor_attempt(),
        result: DoctorResult::Report(Box::new(doctor_report_with_preview())),
    });
    let file = PathBuf::from("/home/tester/.config/home-manager/home.nix");
    app.handle(Event::DoctorFixRequested {
        path: file,
        expected_sha256: Sha256::of_bytes(b"{ }"),
    });
    app.handle(Event::DoctorFixBuilt {
        attempt: app.doctor_fix().attempt,
        plan: Plan::default(),
    });
    app.handle(Event::DoctorFixReviewed);
    app.handle(Event::DoctorFixValidationRequested);
    app.handle(Event::DoctorFixValidated {
        attempt: app.doctor_fix().attempt,
        report: validation(true),
    });
    assert_eq!(app.doctor_fix().state, DoctorFixState::Validated);

    let response = app.handle(Event::DoctorRequested);
    assert!(matches!(
        response.intents.first(),
        Some(Intent::LoadDoctor { .. })
    ));
    assert_eq!(app.doctor_fix().state, DoctorFixState::None);
    assert!(!app.doctor_fix().reviewed);
    let refused = app.handle(Event::DoctorFixApplyRequested);
    assert_eq!(
        refused.refusal.map(|refusal| refusal.code),
        Some(RefusalCode::DoctorFixNotValidated)
    );
}

#[test]
fn history_can_report_an_incomplete_snapshot_list() {
    let mut app = App::new();
    app.handle(Event::HistoryLoaded {
        generations: Vec::new(),
        snapshots: Vec::new(),
        snapshots_error: Some("snapshot broken.json could not be read".to_string()),
        cross_check: Default::default(),
    });
    let history = app.history().expect("history");
    assert_eq!(
        history.snapshots_error.as_deref(),
        Some("snapshot broken.json could not be read")
    );
    assert!(!history.snapshots_complete());
    assert!(history.snapshots.is_empty());
}

#[test]
fn doctor_fix_failure_strings_are_stable() {
    assert_eq!(
        DoctorFixFailure::SystemRootNotSupported.as_str(),
        "system_root_not_supported"
    );
    assert_eq!(DoctorFixFailure::NoConfigRoot.as_str(), "no_config_root");
    assert_eq!(DoctorFixFailure::FormatError.as_str(), "format_error");
    assert_eq!(DoctorFixFailure::StaleCandidate.as_str(), "stale_candidate");
    assert_eq!(
        DoctorFixFailure::ValidationUnavailable.as_str(),
        "validation_unavailable"
    );
    assert_eq!(
        DoctorFixFailure::ValidationError.as_str(),
        "validation_error"
    );
    assert_eq!(
        DoctorFixFailure::WorkerStartFailed.as_str(),
        "worker_start_failed"
    );
}

#[test]
fn history_preserves_three_state_and_current_source_projection() {
    let mut app = App::new();
    app.handle(Event::HistoryLoaded {
        generations: vec![nhs_app::GenerationSummary {
            id: Some(3),
            link: PathBuf::from("/profiles/home-manager-3-link"),
            target: None,
            current: true,
            current_source: CurrentSource::FallbackHighest,
        }],
        snapshots: Vec::new(),
        snapshots_error: None,
        cross_check: nhs_app::GenerationCrossCheck::Disagree {
            mismatch: nhs_core::discovery::GenerationMismatch::IdSetsDiffer {
                missing_from_engine: vec![3],
                extra_in_engine: Vec::new(),
            },
        },
    });
    let history = app.history().expect("history");
    assert_eq!(
        history.generations[0].current_source,
        CurrentSource::FallbackHighest
    );
    assert!(matches!(
        history.cross_check,
        nhs_app::GenerationCrossCheck::Disagree { .. }
    ));
}

// -- M11 P3B: migration state (read-only) -----------------------------------

use nhs_app::{MigrationStage, MigrationState};
use nhs_core::machine_profile::{DistributionInfo, HostExtras, MachineProfileV1};
use nhs_core::migration::{DimensionId, Status};
use nhs_core::profile::{
    ConfigProfile, Fact, HostProfile, PackageInventory, Presence, ProfileUnknownCode, ProfileV1,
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
    .expect("base migration profile");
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
    .expect("machine migration profile")
}

#[test]
fn migration_source_request_is_an_intent_and_preserves_target() {
    let target = migration_profile(
        "x86_64",
        Presence::Absent,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
    );
    let mut app = App::new();
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    let response = app.handle(Event::MigrationSourceRequested {
        path: PathBuf::from("/tmp/source.json"),
    });
    assert_eq!(
        response.intents,
        vec![Intent::LoadSourceProfile {
            path: PathBuf::from("/tmp/source.json")
        }]
    );
    assert_eq!(app.migration().stage, MigrationStage::SourceLoading);
    assert!(app.migration().target.is_some());
    assert!(app.migration().source.is_none());
    assert!(app.migration().error.is_none());
}

#[test]
fn migration_source_request_without_target_still_only_returns_intent() {
    let mut app = App::new();
    let response = app.handle(Event::MigrationSourceRequested {
        path: PathBuf::from("/tmp/source.json"),
    });
    assert_eq!(
        response.intents,
        vec![Intent::LoadSourceProfile {
            path: PathBuf::from("/tmp/source.json")
        }]
    );
    assert_eq!(app.migration().stage, MigrationStage::SourceLoading);
    assert!(app.migration().target.is_none());
}

#[test]
fn migration_compares_nine_dimensions_and_plans_without_execution() {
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
    let mut app = App::new();
    let response = app.handle(Event::MigrationTargetRequested);
    assert_eq!(response.intents, vec![Intent::LoadTargetProfile]);
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    app.handle(Event::MigrationSourceLoaded { result: Ok(source) });
    let response = app.handle(Event::MigrationCompareRequested);
    assert!(response.intents.is_empty());
    let comparison = app.migration().comparison.as_ref().expect("comparison");
    assert_eq!(comparison.dimensions.len(), 9);
    assert_eq!(
        comparison
            .dimensions
            .iter()
            .find(|row| row.dimension == DimensionId::HomeManagerPackages)
            .expect("hm row")
            .status,
        Status::Indeterminate
    );
    assert_ne!(comparison.overall, Status::Compatible);
    app.handle(Event::MigrationPlanRequested);
    let plan = app.migration().plan.as_ref().expect("plan");
    assert!(plan.verify_digest());
    assert!(plan
        .steps()
        .iter()
        .any(|step| step.id().as_str() == "nix_presence"));
    assert!(app.migration().error.is_none());
}

#[test]
fn migration_decline_recomputes_and_never_executes() {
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
    let mut app = App::new();
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    app.handle(Event::MigrationSourceLoaded { result: Ok(source) });
    app.handle(Event::MigrationCompareRequested);
    app.handle(Event::MigrationPlanRequested);
    let plan = app.migration().plan.as_ref().expect("plan");
    let before = plan.digest().clone();
    let presence_id = plan
        .steps()
        .iter()
        .find(|step| step.id().as_str() == "nix_presence")
        .expect("presence step")
        .id()
        .clone();
    let response = app.handle(Event::MigrationStepsDeclined {
        ids: vec![presence_id],
    });
    assert!(response.intents.is_empty());
    let declined = app.migration().plan.as_ref().expect("declined plan");
    assert_ne!(declined.digest(), &before);
    assert!(declined.verify_digest());
    assert!(declined
        .steps()
        .iter()
        .any(|step| step.id().as_str() == "nix_profile_packages"
            && step.status() == nhs_core::migration::StepStatus::Blocked));
    assert!(app
        .handle(Event::StepRequested(Step::Migration))
        .intents
        .is_empty());
    assert_eq!(app.migration().stage, MigrationStage::Planned);
}

#[test]
fn migration_rejects_missing_profiles_without_intents() {
    let mut app = App::new();
    let response = app.handle(Event::MigrationCompareRequested);
    assert!(response.intents.is_empty());
    assert_eq!(app.migration().stage, MigrationStage::Failed);
    assert!(app.migration().error.is_some());
    assert!(matches!(
        app.migration(),
        MigrationState {
            target: None,
            source: None,
            ..
        }
    ));
}

#[test]
fn migration_plan_is_stable_without_profile_projection() {
    let target = migration_profile(
        "x86_64",
        Presence::Present,
        Fact::Known("2.35.4".to_string()),
    );
    let source = migration_profile(
        "x86_64",
        Presence::Present,
        Fact::Known("2.35.4".to_string()),
    );
    let mut app = App::new();
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    app.handle(Event::MigrationSourceLoaded { result: Ok(source) });
    app.handle(Event::MigrationCompareRequested);
    app.handle(Event::MigrationPlanRequested);
    assert!(app.migration().plan.is_some());
    let before = app
        .migration()
        .plan
        .as_ref()
        .expect("plan")
        .digest()
        .clone();
    // No raw profile identity is exposed to JS/service in this app state.
    assert_eq!(app.migration().stage, MigrationStage::Planned);
    assert_eq!(
        app.migration().plan.as_ref().expect("plan").digest(),
        &before
    );
}

// P3B decline-ID resolution tests ------------------------------------------------

fn migration_app_with_plan() -> App {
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
    let mut app = App::new();
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    app.handle(Event::MigrationSourceLoaded { result: Ok(source) });
    app.handle(Event::MigrationCompareRequested);
    app.handle(Event::MigrationPlanRequested);
    app
}

#[test]
fn migration_decline_request_resolves_known_string_id() {
    let mut app = migration_app_with_plan();
    let before = app
        .migration()
        .plan
        .as_ref()
        .expect("plan")
        .digest()
        .clone();
    let id = app.migration().plan.as_ref().expect("plan").steps()[0]
        .id()
        .as_str()
        .to_string();
    let response = app.handle(Event::MigrationStepsDeclineRequested { ids: vec![id] });
    assert!(response.intents.is_empty());
    let plan = app.migration().plan.as_ref().expect("declined plan");
    assert_ne!(plan.digest(), &before);
    assert!(plan.verify_digest());
    assert_eq!(app.migration().stage, MigrationStage::Planned);
    assert!(app.migration().error.is_none());
}

#[test]
fn migration_decline_request_unknown_id_preserves_plan() {
    let mut app = migration_app_with_plan();
    let before = app
        .migration()
        .plan
        .as_ref()
        .expect("plan")
        .digest()
        .clone();
    let response = app.handle(Event::MigrationStepsDeclineRequested {
        ids: vec!["missing".to_string()],
    });
    assert!(response.intents.is_empty());
    assert_eq!(app.migration().stage, MigrationStage::Failed);
    assert!(app
        .migration()
        .error
        .as_deref()
        .is_some_and(|error| error.contains("missing")));
    assert_eq!(
        app.migration()
            .plan
            .as_ref()
            .expect("plan retained")
            .digest(),
        &before
    );
}

#[test]
fn migration_decline_request_deduplicates_ids() {
    let mut app = migration_app_with_plan();
    let id = app.migration().plan.as_ref().expect("plan").steps()[0]
        .id()
        .as_str()
        .to_string();
    let response = app.handle(Event::MigrationStepsDeclineRequested {
        ids: vec![id.clone(), id],
    });
    assert!(response.intents.is_empty());
    let plan = app.migration().plan.as_ref().expect("plan");
    assert!(plan.verify_digest());
    assert_eq!(
        plan.steps()
            .iter()
            .filter(|step| step.status() == nhs_core::migration::StepStatus::Declined)
            .count(),
        1
    );
}

#[test]
fn migration_decline_request_without_plan_is_stable_and_has_no_intent() {
    let mut app = App::new();
    let response = app.handle(Event::MigrationStepsDeclineRequested {
        ids: vec!["architecture".to_string()],
    });
    assert!(response.intents.is_empty());
    assert_eq!(app.migration().stage, MigrationStage::Failed);
    assert!(app.migration().error.is_some());
}
