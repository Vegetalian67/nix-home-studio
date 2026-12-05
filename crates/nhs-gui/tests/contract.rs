//! The JSON contract and the read-only gate, tested without a window.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use nhs_app::{App, Event, Step};
use nhs_core::machine_profile::{DistributionInfo, HostExtras, MachineProfileV1};
use nhs_core::profile::{
    ConfigProfile, Fact, HostProfile, PackageInventory, Presence, ProfileUnknownCode, ProfileV1,
    ToolInvocation, ToolProfile, ToolchainProfile,
};
use nhs_core::EnvView;
use nhs_gui::bridge::{event_from_json, state_of, DoctorFixView, NoticeView, STATE_VERSION};
use nhs_gui::service::Service;
use serde_json::{json, Value};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let unique = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "nhs-gui-test-{name}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A scratch HOME with a classic Home Manager layout and an empty store.
fn scratch() -> Result<(TempDir, Service, PathBuf), Box<dyn Error>> {
    let dir = TempDir::new("service")?;
    let home = dir.path().join("home");
    let config = home.join(".config/home-manager");
    fs::create_dir_all(&config)?;
    fs::write(
        config.join("home.nix"),
        "{ pkgs, ... }:\n{\n  imports = [ ];\n  home.stateVersion = \"24.05\";\n}\n",
    )?;
    let state = dir.path().join("state");
    let env = EnvView {
        home,
        user: Some("tester".to_string()),
        path_entries: Vec::new(),
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: dir.path().join("store"),
    };
    Ok((
        dir,
        Service::new(nhs_adapter::Session::with_env(env, state.clone())),
        state,
    ))
}

#[test]
fn state_has_a_version_and_no_capabilities_yet() -> Result<(), Box<dyn Error>> {
    let state = state_of(&App::new());
    let value = serde_json::to_value(&state)?;
    let field = |path: &[&str]| -> Value {
        let mut current = &value;
        for key in path {
            current = &current[key];
        }
        current.clone()
    };
    assert_eq!(field(&["version"]), json!(STATE_VERSION));
    assert_eq!(field(&["app", "name"]), json!("Nix Home Studio"));
    assert_eq!(field(&["app", "identifier"]), json!("dev.local.nhs.studio"));
    assert_eq!(field(&["step"]), json!("discover"));
    assert_eq!(field(&["discovery"]), Value::Null);
    for capability in ["catalog", "plan", "validate", "apply"] {
        assert_eq!(
            field(&["capabilities", capability]),
            json!(true),
            "{capability} is implemented by the backend and must be reported"
        );
    }
    assert_eq!(field(&["switch", "available"]), json!(false));
    assert_eq!(field(&["capabilities", "flake"]), json!(false));
    assert_eq!(field(&["capabilities", "doctor"]), json!(false));
    assert_eq!(field(&["capabilities", "migration"]), json!(true));
    assert_eq!(field(&["migration"]), Value::Null);
    assert_eq!(field(&["flake"]), Value::Null);
    assert_eq!(field(&["doctor", "state"]), json!("idle"));
    assert_eq!(field(&["doctor", "report"]), Value::Null);
    assert_eq!(field(&["doctor_fix"]), Value::Null);
    assert_eq!(field(&["notices"]), json!([]));
    assert_eq!(field(&["busy"]), Value::Null);
    assert_eq!(field(&["apply", "state"]), json!("idle"));
    assert_eq!(field(&["log", "lines"]), json!([]));
    assert_eq!(
        field(&["switch", "reason_code"]),
        json!("switch_disabled"),
        "the UI translates by code, so the code must be stable"
    );
    Ok(())
}

#[test]
fn known_events_parse_and_unknown_ones_do_not() -> Result<(), Box<dyn Error>> {
    assert!(matches!(
        event_from_json(&json!({ "kind": "discover" })),
        Ok(Event::DiscoverRequested)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "step", "step": "discover" })),
        Ok(Event::StepRequested(Step::Discover))
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "step", "step": "flake" })),
        Ok(Event::StepRequested(Step::Flake))
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "doctor" })),
        Ok(Event::DoctorRequested)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "step", "step": "doctor" })),
        Ok(Event::StepRequested(Step::Doctor))
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "step", "step": "migration" })),
        Ok(Event::StepRequested(Step::Migration))
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "migration_target" })),
        Ok(Event::MigrationTargetRequested)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "migration_source", "path": "/tmp/source.json" })),
        Ok(Event::MigrationSourceRequested { .. })
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "migration_compare" })),
        Ok(Event::MigrationCompareRequested)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "migration_plan" })),
        Ok(Event::MigrationPlanRequested)
    ));
    assert!(matches!(
        event_from_json(
            &json!({ "kind": "migration_decline", "ids": ["architecture", "architecture"] })
        ),
        Ok(Event::MigrationStepsDeclineRequested { .. })
    ));
    assert!(event_from_json(&json!({ "kind": "migration_source" })).is_err());
    assert!(event_from_json(&json!({ "kind": "migration_decline" })).is_err());
    let hash = "0".repeat(64);
    assert!(matches!(
        event_from_json(
            &json!({ "kind": "doctor_format", "path": "/home/tester/.config/home-manager/home.nix", "hash": hash })
        ),
        Ok(Event::DoctorFixRequested { .. })
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "doctor_fix_reviewed" })),
        Ok(Event::DoctorFixReviewed)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "doctor_fix_validate" })),
        Ok(Event::DoctorFixValidationRequested)
    ));
    assert!(matches!(
        event_from_json(&json!({ "kind": "doctor_fix_apply" })),
        Ok(Event::DoctorFixApplyRequested)
    ));
    assert!(event_from_json(&json!({ "kind": "nope" })).is_err());
    assert!(event_from_json(&json!({})).is_err());
    assert!(event_from_json(&json!({ "kind": "toggle" })).is_err());

    let error = event_from_json(&json!({ "kind": "nope" }))
        .err()
        .ok_or("an unknown kind must be rejected")?;
    assert_eq!(error.code, "bad_event");
    Ok(())
}

#[test]
fn discovery_reads_the_layout_and_writes_nothing() -> Result<(), Box<dyn Error>> {
    let (_dir, service, state_dir) = scratch()?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    let found = state
        .discovery
        .as_ref()
        .ok_or("discovery must report the layout")?;
    assert_eq!(found.kind, "classic-home");
    assert!(found.editable);
    assert_eq!(found.generations, 0);
    assert!(found.main_file.is_some());
    assert!(
        !state_dir.exists(),
        "discovery must not create the state directory"
    );
    Ok(())
}

#[test]
fn out_of_order_actions_do_nothing() -> Result<(), Box<dyn Error>> {
    let (_dir, service, state_dir) = scratch()?;
    // Applying before any plan, validation or review must not reach an intent.
    let error = service
        .dispatch(Event::ApplyConfirmed)
        .err()
        .ok_or("an out-of-order apply must be refused")?;
    assert_eq!(error.code, "refused");
    assert_eq!(
        error.detail.as_deref(),
        Some("layout_not_editable"),
        "without discovery the layout is not editable, and that is the first gate"
    );
    let state = service.snapshot()?;
    assert_eq!(state.apply.state, "idle");
    assert!(state.busy.is_none());
    assert!(state.plan.is_none());
    assert!(state.validation.is_none());
    assert!(!state_dir.exists(), "nothing may be written");
    Ok(())
}

#[test]
fn doctor_is_a_background_job_with_a_stable_view() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    service.dispatch(Event::DiscoverRequested)?;
    let state = service.dispatch(Event::DoctorRequested)?;
    assert_eq!(state.step, "doctor");
    assert!(state.capabilities.doctor);
    assert!(state.doctor.is_some());
    assert_eq!(
        state.busy.as_ref().map(|busy| busy.kind),
        Some("doctor"),
        "Doctor must run on the worker, not block dispatch"
    );
    Ok(())
}

#[test]
fn apply_is_not_advertised_as_cancellable() {
    assert!(nhs_gui::service::job_is_cancellable("validation"));
    assert!(nhs_gui::service::job_is_cancellable("doctor"));
    assert!(nhs_gui::service::job_is_cancellable("doctor_fix_build"));
    assert!(nhs_gui::service::job_is_cancellable("doctor_fix_validate"));
    assert!(!nhs_gui::service::job_is_cancellable("doctor_fix_apply"));
    assert!(
        !nhs_gui::service::job_is_cancellable("apply"),
        "apply does not read the token, so it must not claim to be cancellable"
    );
}

#[test]
fn cancel_does_not_pretend_to_succeed() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    let error = service.cancel().err().ok_or("cancel is not implemented")?;
    assert_eq!(error.code, "cancel_unavailable");
    assert!(
        error.detail.is_none(),
        "nothing was cancelled, so there is no detail"
    );
    Ok(())
}

#[test]
fn search_select_plan_and_review() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    service.dispatch(Event::DiscoverRequested)?;

    let state = service.dispatch(Event::SearchSubmitted {
        query: "firefox".to_string(),
        filters: nhs_core::catalog::Filters::default(),
        page: 1,
        per_page: 20,
    })?;
    assert!(state.catalog.searched);
    assert!(
        state.catalog.hits.iter().any(|hit| hit.attr == "firefox"),
        "the curated catalogue must contain firefox"
    );
    assert!(state.additions.is_empty());
    assert!(state.removals.is_empty());
    assert!(state.desired.is_empty());

    let state = service.dispatch(Event::PackageAdded("firefox".to_string()))?;
    assert_eq!(state.additions, vec!["firefox".to_string()]);
    assert!(state
        .catalog
        .hits
        .iter()
        .any(|hit| hit.attr == "firefox" && hit.added));
    assert_eq!(state.desired, vec!["firefox".to_string()]);

    let state = service.dispatch(Event::PlanRequested)?;
    let plan = state.plan.ok_or("plan must be built")?;
    assert_eq!(plan.state, "ready");
    assert!(!plan.files.is_empty(), "the plan must list files");
    assert!(
        plan.files.iter().any(|file| !file.diff.is_empty()),
        "each change carries its unified diff"
    );
    assert!(!state.reviewed);

    let state = service.dispatch(Event::DiffReviewed)?;
    assert!(state.reviewed, "review is recorded");
    Ok(())
}

#[test]
fn catalog_pages_match_the_core_search_and_clamp() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    assert_eq!(state.catalog.total, 0);
    let state = service.dispatch(Event::PackageAdded("zoxide".to_string()))?;
    assert_eq!(state.additions, vec!["zoxide".to_string()]);

    let page = |page: usize| {
        service.dispatch(Event::SearchSubmitted {
            query: String::new(),
            filters: nhs_core::catalog::Filters::default(),
            page,
            per_page: 20,
        })
    };
    let first = page(1)?;
    let second = page(2)?;
    assert_eq!(first.catalog.page, 1);
    assert_eq!(second.catalog.page, 2);
    assert!(first.catalog.pages >= 2);
    assert_eq!(first.catalog.per_page, 20);
    assert_eq!(second.catalog.hits.len(), 20);
    assert_eq!(second.additions, vec!["zoxide".to_string()]);
    assert!(second.removals.is_empty());

    let catalog = nhs_core::catalog::Catalog::builtin()?;
    let host =
        nhs_core::catalog::HostPlatform::from_os_arch(std::env::consts::OS, std::env::consts::ARCH);
    let direct = nhs_core::catalog::search(
        &catalog,
        "",
        &nhs_core::catalog::Filters::default(),
        &host,
        2,
        20,
    );
    assert_eq!(
        second
            .catalog
            .hits
            .iter()
            .map(|hit| hit.attr.as_str())
            .collect::<Vec<_>>(),
        direct
            .hits
            .iter()
            .map(|hit| hit.entry.attr.as_str())
            .collect::<Vec<_>>(),
        "the bridge must expose the same page as the core search"
    );

    let clamped = page(9_999)?;
    assert_eq!(clamped.catalog.page, clamped.catalog.pages);
    Ok(())
}

#[test]
fn a_search_without_matches_is_not_an_error() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    service.dispatch(Event::DiscoverRequested)?;
    let state = service.dispatch(Event::SearchSubmitted {
        query: "definitely-not-a-package".to_string(),
        filters: nhs_core::catalog::Filters::default(),
        page: 1,
        per_page: 20,
    })?;
    assert!(state.catalog.searched);
    assert!(state.catalog.hits.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// M7 (hm) WP3.1: read-only managed inventory through the service
// ---------------------------------------------------------------------------

const VALID_SIDECAR: &str =
    "# Managed by nix-home-studio. Edits inside the markers are overwritten.\n\
{ pkgs, ... }:\n\
{\n\
\x20 # nhs:managed:start\n\
\x20 home.packages = [\n\
\x20   pkgs.ripgrep\n\
\x20   pkgs.firefox\n\
\x20 ];\n\
\x20 # nhs:managed:end\n\
\n\
\x20 # nhs:settings:start\n\
\x20 # nhs:settings:end\n\
}\n";

fn write_main(path: &Path, imports: &str) -> Result<(), Box<dyn Error>> {
    fs::write(
        path,
        format!("{{ pkgs, ... }}:\n{{\n  imports = [ {imports} ];\n}}\n"),
    )?;
    Ok(())
}

#[test]
fn inventory_reports_valid_absent_and_invalid_without_writing() -> Result<(), Box<dyn Error>> {
    let (dir, service, _state) = scratch()?;
    let config = dir.path().join("home/.config/home-manager");
    let main = config.join("home.nix");
    let module = config.join("modules/nhs-packages.nix");

    // Absent: an editable layout with no sidecar. Not the same as invalid.
    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state
        .inventory
        .ok_or("an editable layout reports a state")?;
    assert_eq!(inventory.state, "absent");
    assert!(inventory.packages.is_empty());
    assert!(
        !module.exists(),
        "the inventory read must not create the sidecar"
    );

    // Valid: the sidecar exists and the main file imports it.
    fs::create_dir_all(config.join("modules"))?;
    fs::write(&module, VALID_SIDECAR)?;
    write_main(&main, "./modules/nhs-packages.nix")?;
    let main_before = fs::read(&main)?;
    let module_before = fs::read(&module)?;

    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state.inventory.ok_or("inventory missing")?;
    assert_eq!(inventory.state, "valid");
    assert_eq!(inventory.packages, vec!["firefox", "ripgrep"]);
    assert!(inventory.detail.is_none());
    assert_eq!(
        fs::read(&main)?,
        main_before,
        "the read touched the main file"
    );
    assert_eq!(
        fs::read(&module)?,
        module_before,
        "the read touched the sidecar"
    );

    // Duplicate attribute: invalid, not silently de-duplicated.
    fs::write(
        &module,
        VALID_SIDECAR.replace("    pkgs.ripgrep\n", "    pkgs.firefox\n"),
    )?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state.inventory.ok_or("inventory missing")?;
    assert_eq!(inventory.state, "invalid");
    let detail = inventory
        .detail
        .ok_or("invalid carries the engine reason")?;
    assert!(detail.contains("appears twice"), "{detail}");

    // Exists but not imported: invalid, because it is not part of the config.
    fs::write(&module, VALID_SIDECAR)?;
    write_main(&main, "")?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state.inventory.ok_or("inventory missing")?;
    assert_eq!(inventory.state, "invalid");
    let detail = inventory
        .detail
        .ok_or("invalid carries the engine reason")?;
    assert!(detail.contains("does not import"), "{detail}");

    // Unreadable as UTF-8: invalid, never absent.
    fs::write(&module, [0xff_u8, 0xfe, 0xfd])?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state.inventory.ok_or("inventory missing")?;
    assert_eq!(inventory.state, "invalid");
    let detail = inventory
        .detail
        .ok_or("invalid carries the engine reason")?;
    assert!(detail.contains("cannot read"), "{detail}");
    Ok(())
}

#[test]
fn a_non_editable_layout_has_no_inventory() -> Result<(), Box<dyn Error>> {
    let (dir, service, _state) = scratch()?;
    fs::remove_file(dir.path().join("home/.config/home-manager/home.nix"))?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    let discovery = state.discovery.as_ref().ok_or("discovery")?;
    assert!(!discovery.editable);
    assert!(
        state.inventory.is_none(),
        "a layout NHS may not edit must not be presented as an absent sidecar"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// M7 (hm) WP3.2: explicit add and remove through the bridge
// ---------------------------------------------------------------------------

#[test]
fn notice_views_keep_stable_same_name_and_not_managed_shapes() -> Result<(), Box<dyn Error>> {
    let same_name = NoticeView {
        code: "same_name",
        attr: "firefox-bin".to_string(),
        name: Some("Firefox".to_string()),
        related_attrs: vec!["firefox".to_string()],
    };
    let value = serde_json::to_value(&same_name)?;
    assert_eq!(
        value,
        json!({
            "code": "same_name",
            "attr": "firefox-bin",
            "name": "Firefox",
            "related_attrs": ["firefox"],
        })
    );

    let (_dir, service, _state) = scratch()?;
    let _ = service.dispatch(Event::DiscoverRequested)?;
    let state = service.dispatch(Event::PackageRemoved("ghost".to_string()))?;
    let notice = state
        .notices
        .iter()
        .find(|notice| notice.code == "not_managed")
        .ok_or("not_managed notice missing from the bridge state")?;
    assert_eq!(notice.attr, "ghost");
    assert!(notice.related_attrs.is_empty());
    Ok(())
}

#[test]
fn explicit_add_and_remove_are_separate_sets() -> Result<(), Box<dyn Error>> {
    let (_dir, service, _state) = scratch()?;
    let state = service.dispatch(Event::DiscoverRequested)?;
    assert_eq!(
        state.inventory.as_ref().map(|inventory| inventory.state),
        Some("absent")
    );

    let state = service.dispatch(Event::PackageAdded("firefox".to_string()))?;
    assert_eq!(state.additions, vec!["firefox".to_string()]);
    assert!(state.removals.is_empty());
    assert_eq!(state.desired, vec!["firefox".to_string()]);

    let state = service.dispatch(Event::SearchSubmitted {
        query: "firefox".to_string(),
        filters: nhs_core::catalog::Filters::default(),
        page: 1,
        per_page: 20,
    })?;
    assert!(
        state
            .notices
            .iter()
            .any(|notice| notice.code == "already_added" && notice.attr == "firefox"),
        "the bridge must carry the notice code: {:?}",
        state.notices
    );

    // Removing an addition cancels it; it was never a managed removal.
    let state = service.dispatch(Event::PackageRemoved("firefox".to_string()))?;
    assert!(state.additions.is_empty());
    assert!(state.removals.is_empty());
    assert!(state.desired.is_empty());
    Ok(())
}

#[test]
fn a_valid_inventory_accepts_removal_and_restore() -> Result<(), Box<dyn Error>> {
    let (dir, service, _state) = scratch()?;
    let config = dir.path().join("home/.config/home-manager");
    fs::create_dir_all(config.join("modules"))?;
    fs::write(config.join("modules/nhs-packages.nix"), VALID_SIDECAR)?;
    write_main(&config.join("home.nix"), "./modules/nhs-packages.nix")?;

    let state = service.dispatch(Event::DiscoverRequested)?;
    let inventory = state.inventory.ok_or("inventory missing")?;
    assert_eq!(inventory.state, "valid");
    assert_eq!(inventory.packages, vec!["firefox", "ripgrep"]);
    assert_eq!(state.desired, vec!["firefox", "ripgrep"]);

    let state = service.dispatch(Event::PackageRemoved("firefox".to_string()))?;
    assert_eq!(state.removals, vec!["firefox".to_string()]);
    assert_eq!(state.desired, vec!["ripgrep".to_string()]);

    // Restore is the same add event: it cancels the removal.
    let state = service.dispatch(Event::PackageAdded("firefox".to_string()))?;
    assert!(state.removals.is_empty());
    assert!(state.additions.is_empty());
    assert_eq!(state.desired, vec!["firefox", "ripgrep"]);
    Ok(())
}

#[test]
fn an_invalid_inventory_blocks_add_remove_and_plan() -> Result<(), Box<dyn Error>> {
    let (dir, service, _state) = scratch()?;
    let config = dir.path().join("home/.config/home-manager");
    fs::create_dir_all(config.join("modules"))?;
    // The sidecar exists but the main file does not import it: fail closed.
    fs::write(config.join("modules/nhs-packages.nix"), VALID_SIDECAR)?;

    let state = service.dispatch(Event::DiscoverRequested)?;
    assert_eq!(
        state.inventory.as_ref().map(|inventory| inventory.state),
        Some("invalid")
    );

    for event in [
        Event::PackageAdded("firefox".to_string()),
        Event::PackageRemoved("firefox".to_string()),
        Event::PlanRequested,
    ] {
        let error = service
            .dispatch(event)
            .err()
            .ok_or("an invalid inventory refuses every package operation")?;
        assert_eq!(error.code, "refused", "{}", error.message);
        assert_eq!(
            error.detail.as_deref(),
            Some("inventory_invalid"),
            "the refusal names the inventory, not a generic failure"
        );
    }

    assert!(
        config.join("modules/nhs-packages.nix").exists(),
        "a refusal must not touch or delete the sidecar"
    );
    Ok(())
}

#[test]
fn doctor_fix_view_serializes_its_state_and_attempt() -> Result<(), Box<dyn Error>> {
    let view = DoctorFixView {
        state: "validated",
        attempt: 7,
        file: Some("/home/tester/.config/home-manager/home.nix".to_string()),
        reviewed: true,
        error: None,
        plan: None,
        validation: None,
    };
    let value = serde_json::to_value(view)?;
    assert_eq!(value.get("state"), Some(&json!("validated")));
    assert_eq!(value.get("attempt"), Some(&json!(7)));
    assert_eq!(value.get("reviewed"), Some(&json!(true)));
    assert!(value.get("file").and_then(Value::as_str).is_some());
    Ok(())
}

#[test]
fn history_snapshot_error_is_serialized() -> Result<(), Box<dyn Error>> {
    let view = nhs_gui::bridge::HistoryView {
        reason_code: "history_read_only",
        reason: "read-only",
        generations: Vec::new(),
        snapshots: Vec::new(),
        snapshots_error: Some("snapshot broken.json could not be read".to_string()),
        cross_check: nhs_gui::bridge::CrossCheckView {
            state: "unavailable",
            ids: Vec::new(),
            current: None,
            reason: Some("test".to_string()),
        },
    };
    let value = serde_json::to_value(view)?;
    assert_eq!(
        value.get("snapshots_error").and_then(Value::as_str),
        Some("snapshot broken.json could not be read")
    );
    Ok(())
}

#[test]
fn history_three_state_and_current_source_are_serialized() -> Result<(), Box<dyn Error>> {
    let view = nhs_gui::bridge::HistoryView {
        reason_code: "history_read_only",
        reason: "read-only",
        generations: vec![nhs_gui::bridge::GenerationView {
            id: Some(3),
            link: "/profiles/home-manager-3-link".to_string(),
            target: None,
            current: true,
            current_source: "fallback-highest",
        }],
        snapshots: Vec::new(),
        snapshots_error: None,
        cross_check: nhs_gui::bridge::CrossCheckView {
            state: "disagree",
            ids: Vec::new(),
            current: None,
            reason: Some("generation ids differ".to_string()),
        },
    };
    let value = serde_json::to_value(view)?;
    assert_eq!(
        value
            .get("generations")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("current_source"))
            .and_then(Value::as_str),
        Some("fallback-highest")
    );
    assert_eq!(
        value
            .get("cross_check")
            .and_then(|cross| cross.get("state")),
        Some(&json!("disagree"))
    );
    Ok(())
}

fn migration_profile(
    arch: &str,
    nix_presence: Presence,
    nix_version: Fact<String>,
) -> Result<MachineProfileV1, Box<dyn Error>> {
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
    )?;
    Ok(MachineProfileV1::new(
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
    )?)
}

#[test]
fn migration_view_is_summary_only_and_plan_digest_is_rust_verified() -> Result<(), Box<dyn Error>> {
    let target = migration_profile(
        "x86_64",
        Presence::Absent,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
    )?;
    let source = migration_profile(
        "x86_64",
        Presence::Present,
        Fact::Known("2.35.4".to_string()),
    )?;
    let mut app = App::new();
    app.handle(Event::MigrationTargetLoaded { result: Ok(target) });
    app.handle(Event::MigrationSourceLoaded { result: Ok(source) });
    app.handle(Event::MigrationCompareRequested);
    app.handle(Event::MigrationPlanRequested);
    let state = state_of(&app);
    let value = serde_json::to_value(&state)?;
    assert_eq!(value.pointer("/migration/stage"), Some(&json!("planned")));
    assert_eq!(
        value.pointer("/migration/target/arch"),
        Some(&json!("x86_64"))
    );
    assert_eq!(
        value.pointer("/migration/target/distribution"),
        Some(&json!("cachyos 1"))
    );
    assert_eq!(
        value.pointer("/migration/target/digest_available"),
        Some(&json!(true))
    );
    assert_eq!(
        value.pointer("/migration/plan/digest_valid"),
        Some(&json!(true))
    );
    assert!(value.pointer("/migration/plan/steps").is_some());
    let serialized = serde_json::to_string(&value)?;
    for forbidden in ["\"base\"", "\"user\"", "\"host_extras\"", "/home/"] {
        assert!(
            !serialized.contains(forbidden),
            "migration view leaked {forbidden}"
        );
    }
    Ok(())
}

#[test]
fn migration_source_reads_the_selected_profile_without_writing() -> Result<(), Box<dyn Error>> {
    let (dir, service, state_dir) = scratch()?;
    let source = migration_profile(
        "aarch64",
        Presence::Present,
        Fact::Known("2.35.4".to_string()),
    )?;
    let path = dir.path().join("source-profile.json");
    fs::write(&path, serde_json::to_vec(&source)?)?;
    let state = service.dispatch(Event::MigrationSourceRequested { path })?;
    let migration = state.migration.ok_or("migration state missing")?;
    assert_eq!(migration.stage, "source_loaded");
    assert_eq!(
        migration
            .source
            .as_ref()
            .and_then(|source| source.arch.as_deref()),
        Some("aarch64")
    );
    assert!(state.busy.is_none());
    assert!(
        !state_dir.exists(),
        "reading a source profile must not create the state directory"
    );
    Ok(())
}
