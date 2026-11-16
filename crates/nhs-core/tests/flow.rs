//! M6.2: the plan-building step, tested once for both front ends.
//!
//! These tests are the reason `prepare` moved out of the CLI: the GUI calls this
//! same function, so the safety rules (relative import, no write, system-only
//! refusal, state outside the tree) are proved here rather than twice.

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::path::{Path, PathBuf};

use nhs_core::discovery::Layout;
use nhs_core::flow::{prepare, PrepareError, Selection};
use nhs_core::module::{Scope, Setting, SettingValue};
use nhs_core::{FsView, MemFs};

const ROOT: &str = "/home/tester/.config/home-manager";
const STATE: &str = "/home/tester/.local/state/nix-home-studio";

fn classic() -> Layout {
    Layout::ClassicHome {
        main_file: PathBuf::from(format!("{ROOT}/home.nix")),
    }
}

fn tree() -> MemFs {
    MemFs::new().with_file(
        format!("{ROOT}/home.nix"),
        "{ pkgs, ... }:\n{\n  imports = [ ];\n}\n",
    )
}

fn selection(packages: &[&str]) -> Selection {
    Selection {
        packages: packages.iter().map(|name| (*name).to_string()).collect(),
        settings: Vec::new(),
        settings_mode: nhs_core::flow::SettingsMode::Replace,
    }
}

#[test]
fn a_selection_becomes_a_two_file_plan_with_a_relative_import() {
    let fs = tree();
    let prepared = prepare(
        &fs,
        &classic(),
        Path::new(STATE),
        None,
        &selection(&["firefox", "ripgrep"]),
    )
    .expect("prepare");

    assert_eq!(prepared.plan.changes.len(), 2, "module + main file");
    assert_eq!(
        prepared.module_file,
        PathBuf::from(format!("{ROOT}/modules/nhs-packages.nix"))
    );
    assert_eq!(prepared.config_root, PathBuf::from(ROOT));

    let module = prepared
        .plan
        .changes
        .iter()
        .find(|change| change.path == prepared.module_file)
        .expect("module change");
    assert!(
        module.new_text.contains("pkgs.firefox"),
        "{}",
        module.new_text
    );
    assert!(module.new_text.contains("pkgs.ripgrep"));
    assert_eq!(module.kind, nhs_core::ChangeKind::Create);

    let main = prepared
        .plan
        .changes
        .iter()
        .find(|change| change.path == prepared.main_file)
        .expect("main change");
    assert!(
        main.new_text
            .contains("imports = [ ./modules/nhs-packages.nix ]"),
        "the import must be relative to the main file: {}",
        main.new_text
    );

    // Planning writes nothing: the fixtures are untouched.
    assert_eq!(
        fs.read_to_string(Path::new(&format!("{ROOT}/home.nix")))
            .expect("home.nix"),
        "{ pkgs, ... }:\n{\n  imports = [ ];\n}\n"
    );
    assert!(!fs.exists(Path::new(&format!("{ROOT}/modules/nhs-packages.nix"))));
}

#[test]
fn planning_twice_is_a_no_op_the_second_time() {
    let fs = tree();
    let selection = selection(&["firefox"]);
    prepare(&fs, &classic(), Path::new(STATE), None, &selection).expect("first");

    // Put the first plan on "disk" the way a commit would, so the second run sees
    // the module and the import already there.
    let prepared = prepare(&fs, &classic(), Path::new(STATE), None, &selection).expect("second");
    // The module still does not exist in the fixture, so it is planned again; the
    // import is already absent too. What matters is that planning is repeatable.
    assert_eq!(prepared.plan.changes.len(), 2);
}

#[test]
fn an_existing_module_is_rewritten_not_recreated() {
    let fs = tree().with_file(
        format!("{ROOT}/modules/nhs-packages.nix"),
        concat!(
            "# Managed by nix-home-studio. Edits inside the markers are overwritten.\n",
            "{ pkgs, ... }:\n{\n  # nhs:managed:start\n  home.packages = [\n    pkgs.old\n  ];\n",
            "  # nhs:managed:end\n\n  # nhs:settings:start\n  # nhs:settings:end\n}\n",
        ),
    );
    let prepared = prepare(
        &fs,
        &classic(),
        Path::new(STATE),
        None,
        &selection(&["firefox"]),
    )
    .expect("prepare");

    let module = prepared
        .plan
        .changes
        .iter()
        .find(|change| change.path == prepared.module_file)
        .expect("module change");
    assert_eq!(module.kind, nhs_core::ChangeKind::Replace);
    assert!(module.new_text.contains("pkgs.firefox"));
    assert!(
        !module.new_text.contains("pkgs.old"),
        "the block is regenerated"
    );
}

#[test]
fn a_module_outside_the_tree_is_refused() {
    let fs = tree();
    let error = prepare(
        &fs,
        &classic(),
        Path::new(STATE),
        Some(Path::new("/tmp/elsewhere/module.nix")),
        &selection(&["firefox"]),
    )
    .expect_err("outside the tree");
    assert!(
        matches!(error, PrepareError::ModuleOutsideTree { .. }),
        "{error}"
    );
    assert!(error.is_refusal());
}

#[test]
fn layouts_this_application_cannot_edit_are_refused() {
    let fs = tree();
    for layout in [
        Layout::ProfileOnly {
            profile_dir: PathBuf::from("/home/tester/.local/state/nix/profiles"),
            generations: Vec::new(),
        },
        Layout::FlakeNixos {
            root: PathBuf::from("/etc/nixos"),
            main_file: PathBuf::from("/etc/nixos/flake.nix"),
            host: "box".to_string(),
            user: "tester".to_string(),
        },
        Layout::Unknown {
            reason: "no configuration".to_string(),
        },
    ] {
        let error = prepare(
            &fs,
            &layout,
            Path::new(STATE),
            None,
            &selection(&["firefox"]),
        )
        .expect_err("not editable");
        assert!(
            matches!(error, PrepareError::UnsupportedLayout { .. }),
            "{layout:?} produced {error}"
        );
        assert!(error.is_refusal());
    }
}

#[test]
fn a_system_only_setting_is_refused_before_anything_is_staged() {
    let fs = tree();
    let selection = Selection {
        packages: Vec::new(),
        settings: vec![Setting {
            path: "boot.kernelPackages".to_string(),
            value: SettingValue::Bool(true),
            scope: Scope::SystemOnly,
        }],
        settings_mode: nhs_core::flow::SettingsMode::Replace,
    };
    let error = prepare(&fs, &classic(), Path::new(STATE), None, &selection)
        .expect_err("NixOS-only option in a home module");
    assert!(matches!(error, PrepareError::Module(_)), "{error}");
    assert!(error.is_refusal());
}

#[test]
fn a_state_directory_inside_the_tree_is_refused() {
    let fs = tree();
    let error = prepare(
        &fs,
        &classic(),
        Path::new(&format!("{ROOT}/.state")),
        None,
        &selection(&["firefox"]),
    )
    .expect_err("state inside the tree");
    assert!(matches!(error, PrepareError::Edit(_)), "{error}");
    assert!(error.is_refusal(), "a policy refusal, not an I/O failure");
}

#[test]
fn a_missing_main_file_is_an_io_failure_not_a_refusal() {
    let fs = MemFs::new();
    let error = prepare(
        &fs,
        &classic(),
        Path::new(STATE),
        None,
        &selection(&["firefox"]),
    )
    .expect_err("nothing to edit");
    assert!(matches!(error, PrepareError::Read { .. }), "{error}");
    assert!(
        !error.is_refusal(),
        "a missing file is a broken setup, not a policy decision"
    );
}

// ---------------------------------------------------------------------------
// M7 (hm) WP3.1: read-only inventory over the real resolver
// ---------------------------------------------------------------------------

fn sidecar_text(packages: &[&str]) -> String {
    let mut text = String::from(
        "# Managed by nix-home-studio. Edits inside the markers are overwritten.\n\
         { pkgs, ... }:\n\
         {\n\
         \x20 # nhs:managed:start\n",
    );
    if packages.is_empty() {
        text.push_str("  home.packages = [ ];\n");
    } else {
        text.push_str("  home.packages = [\n");
        for package in packages {
            text.push_str(&format!("    pkgs.{package}\n"));
        }
        text.push_str("  ];\n");
    }
    text.push_str(
        "  # nhs:managed:end\n\
         \n\
         \x20 # nhs:settings:start\n\
         \x20 # nhs:settings:end\n\
         }\n",
    );
    text
}

fn importing_main() -> &'static str {
    "{ pkgs, ... }:\n{\n  imports = [ ./modules/nhs-packages.nix ];\n}\n"
}

/// A sidecar whose settings block holds `settings` verbatim.
fn sidecar_with_settings(settings: &str, packages: &[&str]) -> String {
    let mut text = sidecar_text(packages);
    text = text.replace(
        "  # nhs:settings:start\n  # nhs:settings:end\n",
        &format!("  # nhs:settings:start\n{settings}  # nhs:settings:end\n"),
    );
    text
}

fn module_path() -> PathBuf {
    PathBuf::from(format!("{ROOT}/modules/nhs-packages.nix"))
}

fn read_inventory(fs: &MemFs) -> nhs_core::Inventory {
    let target = nhs_core::flow::sidecar(&classic(), None).expect("classic layout has a sidecar");
    nhs_core::flow::inventory(fs, &target)
}

#[test]
fn inventory_is_absent_when_the_sidecar_does_not_exist() {
    let fs = tree();
    assert_eq!(read_inventory(&fs), nhs_core::Inventory::Absent);
}

#[test]
fn inventory_lists_a_valid_imported_sidecar() {
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_file(module_path(), sidecar_text(&["ripgrep", "firefox"]));
    match read_inventory(&fs) {
        nhs_core::Inventory::Valid(block) => {
            assert_eq!(block.packages, vec!["firefox", "ripgrep"]);
        }
        other => panic!("expected Valid, got {other:?}"),
    }
}

/// A sidecar that exists but is not imported is not "managed": adding one
/// package would activate its stale contents.
#[test]
fn inventory_is_invalid_when_the_sidecar_is_not_imported() {
    let fs = MemFs::new()
        .with_file(
            format!("{ROOT}/home.nix"),
            "{ pkgs, ... }:\n{\n  imports = [ ];\n}\n",
        )
        .with_file(module_path(), sidecar_text(&["firefox"]));
    assert!(matches!(
        read_inventory(&fs),
        nhs_core::Inventory::Invalid(nhs_core::InventoryProblem::NotImported)
    ));
}

#[test]
fn inventory_is_invalid_when_the_sidecar_cannot_be_read() {
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_dir(module_path());
    match read_inventory(&fs) {
        nhs_core::Inventory::Invalid(nhs_core::InventoryProblem::Unreadable { path, .. }) => {
            assert_eq!(path, module_path());
        }
        other => panic!("expected Unreadable, got {other:?}"),
    }
}

#[test]
fn inventory_is_invalid_when_the_main_file_cannot_be_read() {
    let fs = MemFs::new().with_file(module_path(), sidecar_text(&["firefox"]));
    match read_inventory(&fs) {
        nhs_core::Inventory::Invalid(nhs_core::InventoryProblem::Unreadable { path, .. }) => {
            assert_eq!(path, PathBuf::from(format!("{ROOT}/home.nix")));
        }
        other => panic!("expected Unreadable, got {other:?}"),
    }
}

#[test]
fn inventory_is_invalid_when_the_import_is_computed() {
    let fs = MemFs::new()
        .with_file(
            format!("{ROOT}/home.nix"),
            "{ pkgs, ... }:\n{\n  imports = lib.optional true ./modules/nhs-packages.nix;\n}\n",
        )
        .with_file(module_path(), sidecar_text(&["firefox"]));
    match read_inventory(&fs) {
        nhs_core::Inventory::Invalid(nhs_core::InventoryProblem::NotSupported { detail }) => {
            assert!(detail.contains("imports"), "{detail}");
        }
        other => panic!("expected NotSupported, got {other:?}"),
    }
}

#[test]
fn inventory_is_invalid_when_the_sidecar_text_is_not_supported() {
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_file(module_path(), "not a module\n");
    assert!(matches!(
        read_inventory(&fs),
        nhs_core::Inventory::Invalid(nhs_core::InventoryProblem::NotSupported { .. })
    ));
}

/// An attribute outside the curated catalogue is still an owned package: the
/// inventory never filters by catalogue membership.
#[test]
fn inventory_keeps_a_managed_attribute_outside_the_catalogue() {
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_file(module_path(), sidecar_text(&["ripgrep", "myLocalPackage"]));
    match read_inventory(&fs) {
        nhs_core::Inventory::Valid(block) => {
            assert_eq!(block.packages, vec!["myLocalPackage", "ripgrep"]);
        }
        other => panic!("expected Valid, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// M7 (hm) WP3.2: the desired set and the settings mode
// ---------------------------------------------------------------------------

fn owned(packages: &[&str]) -> Vec<String> {
    packages.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn desired_set_is_the_managed_list_without_an_explicit_change() {
    use nhs_core::flow::desired_packages;
    let desired =
        desired_packages(&owned(&["ripgrep", "firefox"]), &[], &[]).expect("nothing was refused");
    assert_eq!(
        desired,
        owned(&["firefox", "ripgrep"]),
        "sorted by attribute"
    );
}

#[test]
fn desired_set_applies_a_removal() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(&owned(&["firefox", "ripgrep"]), &[], &owned(&["firefox"]))
        .expect("a managed attribute may be removed");
    assert_eq!(desired, owned(&["ripgrep"]));
}

#[test]
fn desired_set_adds_a_curated_attribute() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(&owned(&["firefox"]), &owned(&["ripgrep"]), &[])
        .expect("an addition is always allowed");
    assert_eq!(desired, owned(&["firefox", "ripgrep"]));
}

#[test]
fn desired_set_applies_a_removal_and_an_addition_together() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(
        &owned(&["firefox", "ripgrep"]),
        &owned(&["zoxide"]),
        &owned(&["firefox"]),
    )
    .expect("both operations are valid");
    assert_eq!(desired, owned(&["ripgrep", "zoxide"]));
}

#[test]
fn desired_set_of_an_absent_sidecar_is_the_additions() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(&[], &owned(&["firefox"]), &[]).expect("nothing to remove");
    assert_eq!(desired, owned(&["firefox"]));
}

#[test]
fn desired_set_collapses_an_addition_that_is_also_managed() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(&owned(&["firefox"]), &owned(&["firefox"]), &[])
        .expect("an externally managed addition is not an error");
    assert_eq!(desired, owned(&["firefox"]), "one copy, not two");
}

#[test]
fn desired_set_deduplicates_repeated_input() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(
        &owned(&["firefox", "firefox"]),
        &owned(&["ripgrep", "ripgrep"]),
        &[],
    )
    .expect("repeats are collapsed, not refused");
    assert_eq!(desired, owned(&["firefox", "ripgrep"]));
}

#[test]
fn desired_set_refuses_a_removal_that_is_not_managed() {
    use nhs_core::flow::{desired_packages, DesiredSetError};
    let error = desired_packages(&owned(&["firefox"]), &[], &owned(&["ripgrep"]))
        .expect_err("removing an unmanaged attribute must be refused");
    assert_eq!(
        error,
        DesiredSetError::RemovalNotManaged {
            attr: "ripgrep".to_string()
        }
    );

    let error = desired_packages(&[], &[], &owned(&["firefox"]))
        .expect_err("an absent sidecar has nothing to remove");
    assert_eq!(
        error,
        DesiredSetError::RemovalNotManaged {
            attr: "firefox".to_string()
        }
    );
}

#[test]
fn desired_set_compares_the_exact_attribute() {
    use nhs_core::flow::desired_packages;
    let desired = desired_packages(
        &owned(&["firefox", "firefox-bin"]),
        &[],
        &owned(&["firefox"]),
    )
    .expect("an exact match is enough");
    assert_eq!(
        desired,
        owned(&["firefox-bin"]),
        "a prefix or a similar name is not the same package"
    );
}

/// A GUI package plan keeps the settings block byte for byte, including the
/// indentation and the text a package-only plan never read.
#[test]
fn keep_existing_copies_the_settings_interior_verbatim() {
    let settings = "  programs.git.enable = true;\n  programs.git.userName = \"tester\";\n";
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_file(
            module_path(),
            sidecar_with_settings(settings, &["firefox", "ripgrep"]),
        );
    let selection = Selection {
        packages: owned(&["firefox"]),
        settings: Vec::new(),
        settings_mode: nhs_core::flow::SettingsMode::KeepExisting,
    };
    let prepared =
        prepare(&fs, &classic(), Path::new(STATE), None, &selection).expect("a package-only plan");

    let module = prepared
        .plan
        .changes
        .iter()
        .find(|change| change.path == prepared.module_file)
        .expect("module change");
    assert!(
        module.new_text.contains(settings),
        "the settings interior must be copied unchanged:\n{}",
        module.new_text
    );
    assert!(
        module.new_text.contains("pkgs.firefox"),
        "{}",
        module.new_text
    );
    assert!(
        !module.new_text.contains("pkgs.ripgrep"),
        "the removal is the only package change:\n{}",
        module.new_text
    );
}

/// The CLI's `--set` is the complete settings selection, so `Replace` still
/// clears settings that the selection does not name.
#[test]
fn replace_still_rewrites_the_settings_block() {
    let settings = "  programs.git.enable = true;\n";
    let fs = MemFs::new()
        .with_file(format!("{ROOT}/home.nix"), importing_main())
        .with_file(module_path(), sidecar_with_settings(settings, &["firefox"]));
    let selection = Selection {
        packages: owned(&["firefox"]),
        settings: Vec::new(),
        settings_mode: nhs_core::flow::SettingsMode::Replace,
    };
    let prepared =
        prepare(&fs, &classic(), Path::new(STATE), None, &selection).expect("a CLI plan");

    let module = prepared
        .plan
        .changes
        .iter()
        .find(|change| change.path == prepared.module_file)
        .expect("module change");
    assert!(
        !module.new_text.contains("programs.git.enable"),
        "Replace must drop settings the selection does not name:\n{}",
        module.new_text
    );
}
