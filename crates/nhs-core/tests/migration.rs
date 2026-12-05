//! M11 P0/P1 pure comparison and plan tests. No I/O, process or write.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::Path;

use nhs_core::flake::{parse_snapshot, FileInput, FlakeSnapshot};
use nhs_core::machine_profile::{DistributionInfo, HostExtras, MachineProfileV1};
use nhs_core::migration::{
    compare, plan, profile_digest, same_profile, with_declined, ComparisonV1, DimensionId,
    PlanError, ProfileInput, Role, Status, StepStatus,
};
use nhs_core::profile::{
    ConfigLayout, ConfigProfile, Fact, HostProfile, PackageInventory, PackageProfile, Presence,
    ProfileUnknownCode, ProfileV1, Sanitizer, ToolInvocation, ToolProfile, ToolchainProfile,
};

#[derive(Clone)]
struct Parts {
    arch: Fact<String>,
    distro: Fact<DistributionInfo>,
    nix: Fact<String>,
    hm: Fact<String>,
    layout: ConfigLayout,
    flake: Fact<Box<FlakeSnapshot>>,
    packages: PackageInventory,
    nix_profile: Fact<Vec<PackageProfile>>,
    nix_presence: Presence,
    hm_presence: Presence,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            arch: Fact::Known("x86_64".to_string()),
            distro: Fact::Known(DistributionInfo {
                id: Fact::Known("cachyos".to_string()),
                version_id: Fact::Known("1".to_string()),
                pretty_name: Fact::Known("CachyOS".to_string()),
            }),
            nix: Fact::Known("2.35.4".to_string()),
            hm: Fact::Known("26.11".to_string()),
            layout: ConfigLayout::ClassicHome,
            flake: Fact::Absent,
            packages: PackageInventory::Absent,
            nix_profile: Fact::Absent,
            nix_presence: Presence::Present,
            hm_presence: Presence::Present,
        }
    }
}

fn profile(parts: Parts) -> MachineProfileV1 {
    let base = ProfileV1::new(
        HostProfile {
            os: Fact::Known("linux".to_string()),
            arch: parts.arch,
            user: Fact::Known("tester".to_string()),
        },
        ConfigProfile {
            layout: parts.layout,
            main_file: Fact::Absent,
            flake_references_home_nix: Fact::Absent,
        },
        ToolchainProfile {
            nix: ToolProfile {
                presence: parts.nix_presence,
                version: parts.nix,
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
            home_manager: ToolProfile {
                presence: parts.hm_presence,
                version: parts.hm,
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
        },
        parts.flake,
        parts.packages,
        Vec::new(),
    )
    .expect("base profile");
    MachineProfileV1::new(
        base,
        HostExtras {
            distribution: parts.distro,
            kernel: Fact::Known("6.1.0".to_string()),
        },
        parts.nix_profile,
        Vec::new(),
    )
    .expect("machine profile")
}

fn input<'a>(profile: &'a MachineProfileV1, role: Role, label: &str) -> ProfileInput<'a> {
    ProfileInput {
        role,
        label: label.to_string(),
        profile,
    }
}

fn status(comparison: &ComparisonV1, dimension: DimensionId) -> Status {
    comparison
        .dimensions
        .iter()
        .find(|result| result.dimension == dimension)
        .expect("dimension")
        .status
}

fn package(name: &str) -> PackageProfile {
    PackageProfile {
        name: name.to_string(),
        version: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
    }
}

fn known_packages(names: &[&str]) -> PackageInventory {
    PackageInventory::Known {
        packages: names.iter().map(|name| package(name)).collect(),
    }
}

fn flake(rev: &str) -> Fact<Box<FlakeSnapshot>> {
    let root = Path::new("/home/tester/root");
    let flake_text = r#"
    {
      inputs = { nixpkgs.url = "github:NixOS/nixpkgs"; };
      outputs = { self, nixpkgs }: { homeConfigurations.tester = {}; };
    }
    "#;
    let lock_text = format!(
        r#"{{
          "version": 7,
          "root": "root",
          "nodes": {{
            "root": {{ "inputs": {{ "nixpkgs": "nixpkgs" }} }},
            "nixpkgs": {{ "locked": {{ "type": "github", "owner": "NixOS", "repo": "nixpkgs", "rev": "{rev}", "narHash": "sha256-x" }} }}
          }}
        }}"#
    );
    let parsed = parse_snapshot(
        root,
        FileInput::found(root.join("flake.nix"), flake_text.to_string()),
        &FileInput::found(root.join("flake.lock"), lock_text),
        "x86_64",
        "linux",
    );
    Sanitizer::new(root).flake(parsed).0
}

fn basic() -> Parts {
    Parts::default()
}

#[test]
fn architecture_same_different_unknown() {
    let same = profile(basic());
    let same_input = input(&same, Role::Source, "source");
    let same_target = input(&same, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&same_input, &same_target),
            DimensionId::Architecture
        ),
        Status::Compatible
    );

    let other = profile(Parts {
        arch: Fact::Known("aarch64".to_string()),
        ..basic()
    });
    let other_input = input(&other, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&same_input, &other_input),
            DimensionId::Architecture
        ),
        Status::Incompatible
    );

    let unknown = profile(Parts {
        arch: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let unknown_input = input(&unknown, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&same_input, &unknown_input),
            DimensionId::Architecture
        ),
        Status::Indeterminate
    );
}

#[test]
fn distribution_version_and_cross_distro_are_action_required() {
    let source = profile(basic());
    let same_version = input(&source, Role::Source, "source");
    let target = input(&source, Role::Target, "target");
    assert_eq!(
        status(&compare(&same_version, &target), DimensionId::Distribution),
        Status::Compatible
    );

    let newer = profile(Parts {
        distro: Fact::Known(DistributionInfo {
            id: Fact::Known("cachyos".to_string()),
            version_id: Fact::Known("2".to_string()),
            pretty_name: Fact::Absent,
        }),
        ..basic()
    });
    let newer_input = input(&newer, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&same_version, &newer_input),
            DimensionId::Distribution
        ),
        Status::ActionRequired
    );

    let other = profile(Parts {
        distro: Fact::Known(DistributionInfo {
            id: Fact::Known("ubuntu".to_string()),
            version_id: Fact::Known("24.04".to_string()),
            pretty_name: Fact::Absent,
        }),
        ..basic()
    });
    let other_input = input(&other, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&same_version, &other_input),
            DimensionId::Distribution
        ),
        Status::ActionRequired
    );
}

#[test]
fn versions_parse_major_minor_and_reject_non_numeric() {
    let source = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let patch = profile(Parts {
        nix: Fact::Known("2.35.99".to_string()),
        ..basic()
    });
    let patch_input = input(&patch, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &patch_input),
            DimensionId::NixVersion
        ),
        Status::Compatible
    );

    let minor = profile(Parts {
        nix: Fact::Known("2.36.0".to_string()),
        ..basic()
    });
    let minor_input = input(&minor, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &minor_input),
            DimensionId::NixVersion
        ),
        Status::ActionRequired
    );

    let bad = profile(Parts {
        nix: Fact::Known("2.x".to_string()),
        ..basic()
    });
    let bad_input = input(&bad, Role::Target, "target");
    assert_eq!(
        status(&compare(&source_input, &bad_input), DimensionId::NixVersion),
        Status::Indeterminate
    );

    let short = profile(Parts {
        hm: Fact::Known("26".to_string()),
        ..basic()
    });
    let short_input = input(&short, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &short_input),
            DimensionId::HomeManagerVersion
        ),
        Status::Indeterminate
    );
}

#[test]
fn flake_absent_equal_different_and_partial() {
    let absent = profile(basic());
    let absent_input = input(&absent, Role::Source, "source");
    let target = input(&absent, Role::Target, "target");
    assert_eq!(
        status(&compare(&absent_input, &target), DimensionId::Flake),
        Status::Compatible
    );

    let locked = profile(Parts {
        layout: ConfigLayout::Flake,
        flake: flake("abc"),
        ..basic()
    });
    let locked_input = input(&locked, Role::Source, "source");
    let locked_target = input(&locked, Role::Target, "target");
    assert_eq!(
        status(&compare(&locked_input, &locked_target), DimensionId::Flake),
        Status::Compatible
    );

    let different = profile(Parts {
        layout: ConfigLayout::Flake,
        flake: flake("def"),
        ..basic()
    });
    let different_input = input(&different, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&locked_input, &different_input),
            DimensionId::Flake
        ),
        Status::ActionRequired
    );

    let one_absent = profile(Parts {
        layout: ConfigLayout::Flake,
        ..basic()
    });
    let one_absent_input = input(&one_absent, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&locked_input, &one_absent_input),
            DimensionId::Flake
        ),
        Status::Indeterminate
    );
}

#[test]
fn config_profile_only_and_unknown() {
    let source = profile(basic());
    let profile_only = profile(Parts {
        layout: ConfigLayout::ProfileOnly,
        ..basic()
    });
    let profile_only_input = input(&profile_only, Role::Target, "target");
    let source_input = input(&source, Role::Source, "source");
    assert_eq!(
        status(
            &compare(&source_input, &profile_only_input),
            DimensionId::ConfigLayout
        ),
        Status::ActionRequired
    );

    let unknown = profile(Parts {
        layout: ConfigLayout::Unknown {
            code: ProfileUnknownCode::UnsupportedLayout,
        },
        ..basic()
    });
    let unknown_input = input(&unknown, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &unknown_input),
            DimensionId::ConfigLayout
        ),
        Status::Indeterminate
    );

    let two_profile_only = profile(Parts {
        layout: ConfigLayout::ProfileOnly,
        ..basic()
    });
    let two_input = input(&two_profile_only, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&profile_only_input, &two_input),
            DimensionId::ConfigLayout
        ),
        Status::ActionRequired
    );
}

#[test]
fn packages_sidecar_and_nix_profile_three_states() {
    let source = profile(Parts {
        packages: known_packages(&["a", "b"]),
        nix_profile: Fact::Known(vec![package("x")]),
        ..basic()
    });
    let same = profile(Parts {
        packages: known_packages(&["a", "b"]),
        nix_profile: Fact::Known(vec![package("x")]),
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let same_input = input(&same, Role::Target, "target");
    let comparison = compare(&source_input, &same_input);
    assert_eq!(
        status(&comparison, DimensionId::NhsSidecarPackages),
        Status::Compatible
    );
    assert_eq!(
        status(&comparison, DimensionId::NixProfilePackages),
        Status::Compatible
    );

    let absent = profile(Parts {
        packages: PackageInventory::Absent,
        nix_profile: Fact::Absent,
        ..basic()
    });
    let absent_input = input(&absent, Role::Target, "target");
    let comparison = compare(&source_input, &absent_input);
    assert_eq!(
        status(&comparison, DimensionId::NhsSidecarPackages),
        Status::ActionRequired
    );
    assert_eq!(
        status(&comparison, DimensionId::NixProfilePackages),
        Status::Indeterminate
    );
    let unknown = profile(Parts {
        packages: PackageInventory::Unknown {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        },
        ..basic()
    });
    let unknown_input = input(&unknown, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &unknown_input),
            DimensionId::NhsSidecarPackages
        ),
        Status::Indeterminate
    );
}

#[test]
fn both_sidecar_and_nix_profile_absent_are_dimension_compatible() {
    let source = profile(basic());
    let target = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let comparison = compare(&source_input, &target_input);
    assert_eq!(
        status(&comparison, DimensionId::NhsSidecarPackages),
        Status::Compatible
    );
    assert_eq!(
        status(&comparison, DimensionId::NixProfilePackages),
        Status::Compatible
    );
    assert_eq!(comparison.overall, Status::Indeterminate);
}

#[test]
fn invalid_and_not_applicable_package_states_are_indeterminate() {
    let source = profile(Parts {
        packages: PackageInventory::Invalid {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        },
        nix_profile: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let target = profile(Parts {
        packages: PackageInventory::NotApplicable,
        nix_profile: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let comparison = compare(
        &input(&source, Role::Source, "source"),
        &input(&target, Role::Target, "target"),
    );
    assert_eq!(
        status(&comparison, DimensionId::NhsSidecarPackages),
        Status::Indeterminate
    );
    assert_eq!(
        status(&comparison, DimensionId::NixProfilePackages),
        Status::Indeterminate
    );
}

#[test]
fn flake_shape_missing_is_indeterminate() {
    let source = profile(Parts {
        layout: ConfigLayout::Flake,
        flake: Fact::Absent,
        ..basic()
    });
    let target = profile(Parts {
        layout: ConfigLayout::Flake,
        flake: Fact::Absent,
        ..basic()
    });
    let comparison = compare(
        &input(&source, Role::Source, "source"),
        &input(&target, Role::Target, "target"),
    );
    assert_eq!(
        status(&comparison, DimensionId::ConfigLayout),
        Status::Indeterminate
    );
}

#[test]
fn version_overflow_is_indeterminate() {
    let source = profile(basic());
    let target = profile(Parts {
        nix: Fact::Known("18446744073709551616.1".to_string()),
        ..basic()
    });
    assert_eq!(
        status(
            &compare(
                &input(&source, Role::Source, "source"),
                &input(&target, Role::Target, "target")
            ),
            DimensionId::NixVersion
        ),
        Status::Indeterminate
    );
}

#[test]
fn overall_is_incompatible_or_indeterminate_under_current_m10() {
    let source = profile(basic());
    let same = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&same, Role::Target, "target");
    let comparison = compare(&source_input, &target_input);
    assert_eq!(comparison.overall, Status::Indeterminate);
    assert_eq!(
        status(&comparison, DimensionId::HomeManagerPackages),
        Status::Indeterminate
    );

    let hard = profile(Parts {
        arch: Fact::Known("aarch64".to_string()),
        ..basic()
    });
    let hard_input = input(&hard, Role::Target, "target");
    assert_eq!(
        compare(&source_input, &hard_input).overall,
        Status::Incompatible
    );
}

#[test]
fn kernel_is_info_only_and_symmetry_holds() {
    let source = profile(basic());
    let target = profile(Parts {
        arch: Fact::Known("aarch64".to_string()),
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let forward = compare(&source_input, &target_input);
    let reverse = compare(&target_input, &source_input);
    assert!(forward.kernel.info_only);
    assert_eq!(forward.overall, reverse.overall);
    for (left, right) in forward.dimensions.iter().zip(reverse.dimensions.iter()) {
        assert_eq!(left.status, right.status);
    }
}

#[test]
fn same_profile_uses_value_equality() {
    let source = profile(basic());
    let same = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let same_input = input(&same, Role::Target, "target");
    assert!(same_profile(&source_input, &same_input));
}

#[test]
fn plan_is_deterministic_and_label_does_not_change_digest() {
    let source = profile(Parts {
        layout: ConfigLayout::ProfileOnly,
        ..basic()
    });
    let target = profile(Parts {
        layout: ConfigLayout::ClassicHome,
        ..basic()
    });
    let source_input = input(&source, Role::Source, "alpha");
    let target_input = input(&target, Role::Target, "beta");
    let first = plan(&source_input, &target_input).expect("plan");
    let second = plan(&source_input, &target_input).expect("plan");
    assert_eq!(first.digest().clone(), second.digest().clone());
    let relabeled_source = input(&source, Role::Source, "different");
    let relabeled = plan(&relabeled_source, &target_input).expect("plan");
    assert_eq!(first.digest().clone(), relabeled.digest().clone());
}

#[test]
fn incompatible_plan_refuses_actionable_steps() {
    let source = profile(basic());
    let target = profile(Parts {
        arch: Fact::Known("aarch64".to_string()),
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let plan = plan(&source_input, &target_input).expect("plan");
    assert!(plan.refused());
    assert!(plan
        .steps()
        .iter()
        .all(|step| !matches!(step.kind(), nhs_core::migration::StepKind::Action)));
}

#[test]
fn plan_indeterminate_has_blocked_warning_and_hm_unknown() {
    let source = profile(basic());
    let target = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let plan = plan(&source_input, &target_input).expect("plan");
    assert!(!plan.refused());
    assert!(plan
        .unknowns()
        .iter()
        .any(|unknown| { unknown.code == "home_manager_packages_not_collected" }));
    assert!(plan
        .steps()
        .iter()
        .any(|step| step.status() == StepStatus::Blocked));
}

#[test]
fn presence_steps_are_target_only() {
    let source = profile(Parts {
        nix_presence: Presence::Present,
        ..basic()
    });
    let target_absent = profile(Parts {
        nix_presence: Presence::Absent,
        nix: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target_absent, Role::Target, "target");
    let planned = plan(&source_input, &target_input).expect("plan");
    let step = planned
        .steps()
        .iter()
        .find(|step| step.id().as_str() == "nix_presence")
        .expect("presence step");
    assert_eq!(step.kind(), nhs_core::migration::StepKind::Action);
    assert_eq!(step.evidence()[1].profile, Role::Target);

    let source_absent = profile(Parts {
        nix_presence: Presence::Absent,
        nix: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let source_absent_input = input(&source_absent, Role::Source, "source");
    let planned_absent = plan(
        &source_absent_input,
        &input(&source, Role::Target, "target"),
    )
    .expect("plan");
    assert!(!planned_absent
        .steps()
        .iter()
        .any(|step| step.id().as_str() == "nix_presence"));

    let both_absent = profile(Parts {
        nix_presence: Presence::Absent,
        nix: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let planned = plan(
        &input(&both_absent, Role::Source, "source"),
        &input(&both_absent, Role::Target, "target"),
    )
    .expect("plan");
    assert_eq!(
        planned
            .steps()
            .iter()
            .filter(|step| step.id().as_str() == "nix_presence")
            .count(),
        1
    );
}

#[test]
fn decline_blocks_dependent_and_changes_digest() {
    let source = profile(Parts {
        nix_presence: Presence::Present,
        ..basic()
    });
    let target = profile(Parts {
        nix_presence: Presence::Absent,
        nix: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let plan = plan(&source_input, &target_input).expect("plan");
    let old_digest = plan.digest().clone();
    let presence_id = plan
        .steps()
        .iter()
        .find(|step| step.id().as_str() == "nix_presence")
        .expect("presence")
        .id()
        .clone();
    let declined = with_declined(plan, &[presence_id]).expect("decline");
    assert_ne!(declined.digest().clone(), old_digest);
    assert!(declined
        .steps()
        .iter()
        .any(|step| step.id().as_str() == "nix_profile_packages"
            && step.status() == StepStatus::Blocked));
    let other_target = profile(Parts {
        hm_presence: Presence::Absent,
        hm: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let other_plan =
        nhs_core::migration::plan(&source_input, &input(&other_target, Role::Target, "other"))
            .expect("other plan");
    let unknown_id = other_plan
        .steps()
        .iter()
        .find(|step| step.id().as_str() == "home_manager_presence")
        .expect("hm presence")
        .id()
        .clone();
    assert!(with_declined(declined, &[unknown_id]).is_err());
}

#[test]
fn digest_unavailable_when_last_modified_exceeds_exact_range() {
    let known = flake("abc");
    let Fact::Known(mut snapshot) = known else {
        panic!("known flake");
    };
    for node in &mut snapshot.flake_lock.nodes {
        if let Some(locked) = node.locked.as_mut() {
            locked.last_modified = Some(9_007_199_254_740_992);
        }
    }
    let parts = Parts {
        layout: ConfigLayout::Flake,
        flake: Fact::Known(snapshot),
        ..basic()
    };
    let profile = profile(parts);
    assert_eq!(profile_digest(&profile), Err(PlanError::DigestUnavailable));
}

#[test]
fn version_absent_is_defensive_indeterminate() {
    let source = profile(basic());
    let target = profile(Parts {
        nix: Fact::Absent,
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    assert_eq!(
        status(
            &compare(&source_input, &target_input),
            DimensionId::NixVersion
        ),
        Status::Indeterminate
    );
}

#[test]
fn plan_has_no_execution_fields_and_profile_digest_is_stable() {
    let source = profile(basic());
    let target = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let first = plan(&source_input, &target_input).expect("plan");
    let second = plan(&source_input, &target_input).expect("plan");
    assert_eq!(first.digest().clone(), second.digest().clone());
    let serialized = serde_json::to_string(&first).expect("plan json");
    assert!(!serialized.contains("argv"));
    assert!(!serialized.contains("/nix/store"));
    assert!(profile_digest(&source).is_ok());
}

#[test]
fn free_text_like_strings_are_not_paths_or_commands() {
    let source = profile(Parts {
        packages: known_packages(&["a;b", "x/y", "$()", "https://u:t@h"]),
        ..basic()
    });
    let target = profile(Parts {
        packages: known_packages(&["a;b", "x/y", "$()", "https://u:t@h"]),
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let plan = plan(&source_input, &target_input).expect("plan");
    let serialized = serde_json::to_string(&plan).expect("json");
    assert!(!serialized.contains("argv"));
    assert!(!serialized.contains("/nix/store"));
}

#[test]
fn version_segments_are_strict() {
    let source = profile(basic());
    let source_input = input(&source, Role::Source, "source");
    for version in [
        "2.35.x",
        "2.35.",
        "2.35.0pre2024",
        "2.35.18446744073709551616",
    ] {
        let target = profile(Parts {
            nix: Fact::Known(version.to_string()),
            ..basic()
        });
        assert_eq!(
            status(
                &compare(&source_input, &input(&target, Role::Target, "target")),
                DimensionId::NixVersion
            ),
            Status::Indeterminate,
            "{version}"
        );
    }
    let target = profile(Parts {
        nix: Fact::Known("2.35.11.5".to_string()),
        ..basic()
    });
    assert_eq!(
        status(
            &compare(&source_input, &input(&target, Role::Target, "target")),
            DimensionId::NixVersion
        ),
        Status::Compatible
    );
}

#[test]
fn plan_verifies_digest_after_decline() {
    let source = profile(Parts {
        nix_presence: Presence::Present,
        ..basic()
    });
    let target = profile(Parts {
        nix_presence: Presence::Absent,
        nix: Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        ..basic()
    });
    let source_input = input(&source, Role::Source, "source");
    let target_input = input(&target, Role::Target, "target");
    let plan = plan(&source_input, &target_input).expect("plan");
    assert!(plan.verify_digest());
    let presence_id = plan
        .steps()
        .iter()
        .find(|step| step.id().as_str() == "nix_presence")
        .expect("presence")
        .id()
        .clone();
    let declined = with_declined(plan, &[presence_id]).expect("decline");
    assert!(declined.verify_digest());
}

#[test]
fn plan_rejects_wrong_roles() {
    let source = profile(basic());
    let target = profile(basic());
    let wrong_source = input(&source, Role::Target, "source");
    let wrong_target = input(&target, Role::Source, "target");
    assert_eq!(
        plan(&wrong_source, &wrong_target),
        Err(PlanError::InvalidRole)
    );
}
