//! Headless M10 machine-profile tests. No process, file or user-config write.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::PathBuf;

use nhs_core::discovery::Layout;
use nhs_core::flake::{parse_snapshot, FileInput, FileState};
use nhs_core::profile::{
    config_layout, parse_kernel_release, parse_nix_profile_json, parse_os_release,
    parse_version_line, ConfigLayout, ConfigProfile, DistributionInfo, Fact, HostExtras,
    HostProfile, MachineProfileError, MachineProfileV1, PackageInventory, PackageProfile, Presence,
    ProfileError, ProfileUnknown, ProfileUnknownCode, ProfileV1, RelativePath, Sanitizer,
    ToolInvocation, ToolProfile, ToolchainProfile,
};
use nhs_core::{resolve_toolchain, EnvView, MemFs};
use serde_json::json;

fn base() -> ProfileV1 {
    ProfileV1::new(
        HostProfile {
            os: Fact::Known("linux".to_string()),
            arch: Fact::Known("x86_64".to_string()),
            user: Fact::Known("tester".to_string()),
        },
        ConfigProfile {
            layout: ConfigLayout::ClassicHome,
            main_file: Fact::Known(RelativePath::new("home.nix").expect("path")),
            flake_references_home_nix: Fact::Absent,
        },
        ToolchainProfile {
            nix: ToolProfile {
                presence: Presence::Present,
                version: Fact::Unknown {
                    code: ProfileUnknownCode::NotProbed,
                },
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
            home_manager: ToolProfile {
                presence: Presence::Present,
                version: Fact::Unknown {
                    code: ProfileUnknownCode::NotProbed,
                },
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
        },
        Fact::Absent,
        PackageInventory::Absent,
        Vec::new(),
    )
    .expect("base")
}

fn base_with_flake() -> ProfileV1 {
    let root = std::path::Path::new("/home/tester/config");
    let snapshot = parse_snapshot(
        root,
        FileInput::found(
            root.join("flake.nix"),
            "{ inputs = {}; outputs = { }: {}; }".to_string(),
        ),
        &FileInput::state(root.join("flake.lock"), FileState::Missing),
        "x86_64",
        "linux",
    );
    let (flake, _) = Sanitizer::new(root).flake(snapshot);
    ProfileV1::new(
        HostProfile {
            os: Fact::Known("linux".to_string()),
            arch: Fact::Known("x86_64".to_string()),
            user: Fact::Known("tester".to_string()),
        },
        ConfigProfile {
            layout: ConfigLayout::Flake,
            main_file: Fact::Known(RelativePath::new("home.nix").expect("path")),
            flake_references_home_nix: Fact::Known(true),
        },
        ToolchainProfile {
            nix: ToolProfile {
                presence: Presence::Present,
                version: Fact::Unknown {
                    code: ProfileUnknownCode::NotProbed,
                },
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
            home_manager: ToolProfile {
                presence: Presence::Present,
                version: Fact::Unknown {
                    code: ProfileUnknownCode::NotProbed,
                },
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
        },
        flake,
        PackageInventory::Absent,
        Vec::new(),
    )
    .expect("base with flake")
}

fn host_extras() -> HostExtras {
    HostExtras {
        distribution: Fact::Known(DistributionInfo {
            id: Fact::Known("cachyos".to_string()),
            version_id: Fact::Absent,
            pretty_name: Fact::Known("CachyOS".to_string()),
        }),
        kernel: Fact::Known("6.1.0".to_string()),
    }
}

fn nix_profile() -> Fact<Vec<PackageProfile>> {
    Fact::Known(vec![
        PackageProfile {
            name: "hello".to_string(),
            version: Fact::Absent,
        },
        PackageProfile {
            name: "git".to_string(),
            version: Fact::Known("2.47".to_string()),
        },
    ])
}

fn profile() -> MachineProfileV1 {
    MachineProfileV1::new(
        base(),
        host_extras(),
        nix_profile(),
        vec![ProfileUnknown {
            code: ProfileUnknownCode::NotProbed,
            scope: "host.kernel".to_string(),
        }],
    )
    .expect("profile")
}

#[test]
fn machine_profile_round_trips() {
    let profile = profile();
    let json = profile.to_json().expect("json");
    let decoded = MachineProfileV1::decode(&json).expect("decode");
    assert_eq!(decoded, profile);
}

#[test]
fn machine_profile_encoding_is_byte_deterministic() {
    let profile = profile();
    assert_eq!(
        profile.to_json().expect("json"),
        profile.to_json().expect("json")
    );
    let scopes: Vec<&str> = profile
        .unknowns()
        .iter()
        .map(|unknown| unknown.scope.as_str())
        .collect();
    let mut sorted = scopes.clone();
    sorted.sort_unstable();
    assert_eq!(scopes, sorted);
}

#[test]
fn machine_profile_rejects_version_two() {
    let mut value: serde_json::Value =
        serde_json::from_str(&profile().to_json().expect("json")).expect("value");
    value["version"] = json!(2);
    assert_eq!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::UnsupportedVersion(2))
    );
}

#[test]
fn machine_profile_rejects_foreign_format() {
    let mut value: serde_json::Value =
        serde_json::from_str(&profile().to_json().expect("json")).expect("value");
    value["format"] = json!("other");
    assert!(matches!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::UnsupportedFormat(format)) if format == "other"
    ));
}

#[test]
fn machine_profile_rejects_unknown_top_level_field() {
    let mut value: serde_json::Value =
        serde_json::from_str(&profile().to_json().expect("json")).expect("value");
    value["future"] = json!(true);
    assert!(matches!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::Json(_))
    ));
}

#[test]
fn machine_profile_rejects_unknown_nested_field() {
    let mut value: serde_json::Value =
        serde_json::from_str(&profile().to_json().expect("json")).expect("value");
    value["host_extras"]["future"] = json!(true);
    assert!(matches!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::Json(_))
    ));
}

#[test]
fn machine_profile_rejects_missing_base_field() {
    let mut value: serde_json::Value =
        serde_json::from_str(&profile().to_json().expect("json")).expect("value");
    value.as_object_mut().expect("object").remove("base");
    assert!(matches!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::Json(_))
    ));
}

#[test]
fn machine_profile_maps_base_error() {
    let profile = MachineProfileV1::new(base_with_flake(), host_extras(), Fact::Absent, Vec::new())
        .expect("profile");
    let mut value: serde_json::Value =
        serde_json::from_str(&profile.to_json().expect("json")).expect("value");
    value["base"]["flake"]["value"]["root"] = json!(".");
    assert!(matches!(
        MachineProfileV1::decode(&value.to_string()),
        Err(MachineProfileError::Base(ProfileError::Invalid(_)))
    ));
}

#[test]
fn machine_profile_has_no_public_deserialize() {
    // The real D1-style evidence is the compile_fail doctest on
    // MachineProfileV1; this test only pins the independent format.
    assert_eq!(
        nhs_core::profile::MACHINE_PROFILE_FORMAT,
        "nhs-machine-profile"
    );
    assert_eq!(nhs_core::profile::MACHINE_PROFILE_VERSION, 1);
}

#[test]
fn new_host_string_fields_reject_absolute_and_parent() {
    let bad_values = ["/home/x", "~/.config", "a/../b", "https://x/y", "a\0b"];
    for value in bad_values {
        let extras = HostExtras {
            distribution: Fact::Known(DistributionInfo {
                id: Fact::Known(value.to_string()),
                version_id: Fact::Absent,
                pretty_name: Fact::Absent,
            }),
            kernel: Fact::Absent,
        };
        assert!(MachineProfileV1::new(base(), extras, Fact::Absent, Vec::new()).is_err());
    }
    for value in bad_values {
        let extras = HostExtras {
            distribution: Fact::Known(DistributionInfo {
                id: Fact::Known("linux".to_string()),
                version_id: Fact::Known(value.to_string()),
                pretty_name: Fact::Absent,
            }),
            kernel: Fact::Absent,
        };
        assert!(MachineProfileV1::new(base(), extras, Fact::Absent, Vec::new()).is_err());
    }
    for value in bad_values {
        let extras = HostExtras {
            distribution: Fact::Known(DistributionInfo {
                id: Fact::Known("linux".to_string()),
                version_id: Fact::Absent,
                pretty_name: Fact::Known(value.to_string()),
            }),
            kernel: Fact::Absent,
        };
        assert!(MachineProfileV1::new(base(), extras, Fact::Absent, Vec::new()).is_err());
    }
    for value in bad_values {
        let extras = HostExtras {
            distribution: Fact::Absent,
            kernel: Fact::Known(value.to_string()),
        };
        assert!(MachineProfileV1::new(base(), extras, Fact::Absent, Vec::new()).is_err());
    }
    for value in bad_values {
        assert!(MachineProfileV1::new(
            base(),
            host_extras(),
            Fact::Known(vec![PackageProfile {
                name: value.to_string(),
                version: Fact::Absent,
            }]),
            Vec::new()
        )
        .is_err());
    }
}

#[test]
fn distribution_missing_version_id_is_absent() {
    let info = parse_os_release("ID=cachyos\nPRETTY_NAME='CachyOS'\n").expect("parse");
    assert_eq!(info.id, Fact::Known("cachyos".to_string()));
    assert_eq!(info.version_id, Fact::Absent);
    assert_eq!(info.pretty_name, Fact::Known("CachyOS".to_string()));
}

#[test]
fn nix_profile_names_drop_paths_urls_and_traversal() {
    let parsed = parse_nix_profile_json(
        r#"{"elements":{"ok":{"storePaths":["/nix/store/secret"],"originalUrl":"https://token"},"/home/x":{},"https://u:t@h/x":{},"a/../b":{}}}"#,
    )
    .expect("partial");
    assert_eq!(parsed.names, vec!["ok"]);
    assert_eq!(parsed.filtered.len(), 3);
    assert!(parsed
        .filtered
        .iter()
        .all(|unknown| unknown.code == ProfileUnknownCode::SensitiveFieldCleared));
}

#[test]
fn nix_profile_keeps_at_in_names() {
    let parsed = parse_nix_profile_json(r#"{"elements":{"python3@3.12":{},"nixpkgs#foo@bar":{}}}"#)
        .expect("at names");
    assert_eq!(parsed.names, vec!["nixpkgs#foo@bar", "python3@3.12"]);
}

#[test]
fn nix_profile_sorted_and_duplicates_rejected() {
    let parsed = parse_nix_profile_json(r#"{"elements":{"z":{},"a":{}}}"#).expect("sorted");
    assert_eq!(parsed.names, vec!["a", "z"]);
    assert!(MachineProfileV1::new(
        base(),
        host_extras(),
        Fact::Known(vec![
            PackageProfile {
                name: "same".to_string(),
                version: Fact::Absent,
            },
            PackageProfile {
                name: "same".to_string(),
                version: Fact::Absent,
            },
        ]),
        Vec::new(),
    )
    .is_err());
}

#[test]
fn os_release_parses_quotes_and_partial_fields() {
    let info =
        parse_os_release("ID=\"cachyos\"\nVERSION_ID='1'\nPRETTY_NAME=\"CachyOS \\\"test\\\"\"\n")
            .expect("parse");
    assert_eq!(info.id, Fact::Known("cachyos".to_string()));
    assert_eq!(info.version_id, Fact::Known("1".to_string()));
    assert_eq!(
        info.pretty_name,
        Fact::Known("CachyOS \\\"test\\\"".to_string())
    );
}

#[test]
fn os_release_without_id_is_unparsable() {
    assert_eq!(
        parse_os_release("VERSION_ID=1\nPRETTY_NAME=x\n"),
        Err(ProfileUnknownCode::ProbeOutputUnparsable)
    );
}

#[test]
fn parse_kernel_release_rejects_nul_and_empty() {
    assert_eq!(
        parse_kernel_release(b""),
        Err(ProfileUnknownCode::ProbeOutputUnparsable)
    );
    assert_eq!(
        parse_kernel_release(b"\0"),
        Err(ProfileUnknownCode::ProbeOutputUnparsable)
    );
    assert_eq!(parse_kernel_release(b"6.1\0"), Ok("6.1".to_string()));
    assert!(parse_kernel_release(b"6.1\0bad").is_err());
    assert!(parse_kernel_release(&[0xff]).is_err());
}

#[test]
fn version_line_extracts_token() {
    assert_eq!(
        parse_version_line("nix (Nix) 2.24.11"),
        Some("2.24.11".to_string())
    );
    assert_eq!(
        parse_version_line("home-manager 24.11"),
        Some("24.11".to_string())
    );
    assert_eq!(parse_version_line("tool 1.2.3,"), Some("1.2.3".to_string()));
}

#[test]
fn version_line_rejects_garbage() {
    assert_eq!(parse_version_line(""), None);
    assert_eq!(parse_version_line("garbage"), None);
    assert_eq!(parse_version_line("v2.24.11"), None);
    assert_eq!(parse_version_line("tool 24"), None);
}

#[test]
fn config_layout_drops_reason() {
    let (layout, unknowns) = config_layout(&Layout::Unknown {
        reason: "/home/x/secret".to_string(),
    });
    assert_eq!(
        layout,
        ConfigLayout::Unknown {
            code: ProfileUnknownCode::UnsupportedLayout
        }
    );
    let encoded = serde_json::to_string(&(layout, unknowns)).expect("json");
    assert!(!encoded.contains("/home/x"));
    assert!(encoded.contains("unsupported_layout"));
}

#[test]
fn toolchain_marks_nix_presence_typed() {
    let env = EnvView {
        home: PathBuf::from("/home/tester"),
        user: Some("tester".to_string()),
        path_entries: Vec::new(),
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: PathBuf::from("/nix/store"),
    };
    let absent = resolve_toolchain(&MemFs::new(), &env);
    assert!(!absent.nix_present);
    assert_eq!(absent.nix, PathBuf::from("nix"));
    let present = resolve_toolchain(&MemFs::new().with_file("/usr/bin/nix", "#!/bin/sh\n"), &env);
    assert!(present.nix_present);
    assert_eq!(present.nix, PathBuf::from("/usr/bin/nix"));
}
