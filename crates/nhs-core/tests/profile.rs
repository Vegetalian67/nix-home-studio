//! `ProfileV1` format tests. No process, network, store, or user-file write.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::{Path, PathBuf};

use nhs_core::flake::{parse_snapshot, FileInput, FileState, FlakeSnapshot};
use nhs_core::profile::{
    ConfigLayout, ConfigProfile, Fact, HostProfile, PackageInventory, PackageProfile, Presence,
    ProfileError, ProfileUnknown, ProfileUnknownCode, ProfileV1, RelativePath, Sanitizer,
    ToolInvocation, ToolProfile, ToolchainProfile,
};
use serde_json::{json, Value};

const ROOT: &str = "/home/tester/.config/home-manager";
const FLAKE: &str = r#"
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    home-manager.url = "github:nix-community/home-manager";
    local.url = "path:./local";
  };
  outputs = { self, nixpkgs, home-manager, ... }: {
    homeConfigurations."tester" = home-manager.lib.homeManagerConfiguration {
      modules = [ ./home.nix ];
    };
    nixosConfigurations.box = nixpkgs.lib.nixosSystem {
      modules = [ ./configuration.nix ];
    };
  };
}
"#;
const LOCK: &str = r#"{
  "version": 7,
  "root": "root",
  "nodes": {
    "root": { "inputs": { "nixpkgs": "nixpkgs", "home-manager": "home-manager", "local": "local" } },
    "nixpkgs": {
      "original": { "type": "github", "owner": "NixOS", "repo": "nixpkgs", "url": "https://user:token@example.invalid/nixpkgs" },
      "locked": { "type": "github", "owner": "NixOS", "repo": "nixpkgs", "rev": "abc123", "narHash": "sha256-nixpkgs", "url": "https://user:token@example.invalid/nixpkgs" }
    },
    "home-manager": {
      "locked": { "type": "github", "owner": "nix-community", "repo": "home-manager", "rev": "def456", "narHash": "sha256-hm" }
    },
    "local": { "locked": { "type": "path", "path": "./local" } }
  }
}"#;

fn raw_snapshot() -> FlakeSnapshot {
    parse_snapshot(
        Path::new(ROOT),
        FileInput::found(
            PathBuf::from(format!("{ROOT}/flake.nix")),
            FLAKE.to_string(),
        ),
        &FileInput::found(
            PathBuf::from(format!("{ROOT}/flake.lock")),
            LOCK.to_string(),
        ),
        "x86_64",
        "linux",
    )
}

fn sanitized() -> (Fact<Box<FlakeSnapshot>>, Vec<ProfileUnknown>) {
    Sanitizer::new(Path::new(ROOT))
        .with_scrub_text("/home/tester")
        .flake(raw_snapshot())
}

fn host() -> HostProfile {
    HostProfile {
        os: Fact::Known("linux".to_string()),
        arch: Fact::Known("x86_64".to_string()),
        user: Fact::Known("tester".to_string()),
    }
}

fn config() -> ConfigProfile {
    ConfigProfile {
        layout: ConfigLayout::Flake,
        main_file: Fact::Known(RelativePath::new("home.nix").expect("relative path")),
        flake_references_home_nix: Fact::Known(true),
    }
}

fn toolchain() -> ToolchainProfile {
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
            invocation: Fact::Known(ToolInvocation::FromStore),
        },
    }
}

fn package_known() -> PackageInventory {
    PackageInventory::Known {
        packages: vec![
            PackageProfile {
                name: "hello".to_string(),
                version: Fact::Absent,
            },
            PackageProfile {
                name: "git".to_string(),
                version: Fact::Known("2.47".to_string()),
            },
        ],
    }
}

fn valid_profile() -> ProfileV1 {
    let (flake, unknowns) = sanitized();
    ProfileV1::new(
        host(),
        config(),
        toolchain(),
        flake,
        package_known(),
        unknowns,
    )
    .expect("valid profile")
}

fn profile_json_with_flake() -> Value {
    serde_json::from_str(&valid_profile().to_json().expect("profile JSON")).expect("profile JSON")
}

fn decode_json(value: &Value) -> Result<ProfileV1, ProfileError> {
    ProfileV1::decode(&serde_json::to_string(value).expect("serialize test JSON"))
}

fn node<'a>(value: &'a mut Value, id: &str) -> &'a mut Value {
    value["flake"]["value"]["flake_lock"]["nodes"]
        .as_array_mut()
        .expect("nodes")
        .iter_mut()
        .find(|node| node["id"] == id)
        .expect("node id")
}

#[test]
fn profile_round_trips_through_json() {
    let profile = valid_profile();
    let decoded = ProfileV1::decode(&profile.to_json().expect("profile JSON")).expect("decode");
    assert_eq!(decoded, profile);
}

#[test]
fn profile_encoding_is_byte_deterministic() {
    let profile = valid_profile();
    let first = profile.to_json().expect("profile JSON");
    let second = profile.to_json().expect("profile JSON");
    assert_eq!(first, second);
    let mut unknowns: Vec<String> = profile
        .unknowns()
        .iter()
        .map(|unknown| unknown.scope.clone())
        .collect();
    let sorted = {
        let mut value = unknowns.clone();
        value.sort();
        value
    };
    assert_eq!(unknowns, sorted);
    unknowns.sort();
    assert_eq!(unknowns, sorted);
}

#[test]
fn decode_rejects_version_two() {
    let mut value = profile_json_with_flake();
    value["version"] = json!(2);
    assert_eq!(
        decode_json(&value),
        Err(ProfileError::UnsupportedVersion(2))
    );
}

#[test]
fn decode_rejects_version_zero() {
    let mut value = profile_json_with_flake();
    value["version"] = json!(0);
    assert_eq!(
        decode_json(&value),
        Err(ProfileError::UnsupportedVersion(0))
    );
}

#[test]
fn decode_rejects_foreign_format() {
    let mut value = profile_json_with_flake();
    value["format"] = json!("other");
    assert!(matches!(
        decode_json(&value),
        Err(ProfileError::UnsupportedFormat(format)) if format == "other"
    ));
}

#[test]
fn decode_rejects_unknown_top_level_field() {
    let mut value = profile_json_with_flake();
    value["future_field"] = json!(true);
    assert!(matches!(decode_json(&value), Err(ProfileError::Json(_))));
}

#[test]
fn decode_rejects_unknown_nested_field() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["future_field"] = json!(true);
    assert!(matches!(decode_json(&value), Err(ProfileError::Json(_))));
}

#[test]
fn decode_rejects_missing_required_field() {
    let mut value = profile_json_with_flake();
    value.as_object_mut().expect("object").remove("host");
    assert!(matches!(decode_json(&value), Err(ProfileError::Json(_))));
}

#[test]
fn decode_rejects_dot_root() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["root"] = json!(".");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_root() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["root"] = json!("/home/x");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_file_path() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["flake_nix"]["path"] = json!("/home/x/flake.nix");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_lock_string_path() {
    let mut value = profile_json_with_flake();
    node(&mut value, "nixpkgs")["original"]["path"] = json!("/home/x/local");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_empty_unknown_scope() {
    let mut value = profile_json_with_flake();
    value["unknowns"][0]["scope"] = json!("");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_flake_lock_path() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["flake_lock"]["path"] = json!("/home/x/flake.lock");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_home_manager_main_file() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["home_manager"]["main_file"] = json!("/home/x/home.nix");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_nixos_main_file() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["nixos"]["main_file"] = json!("/home/x/configuration.nix");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_parent_dir_in_file_path() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["flake_nix"]["path"] = json!("../escape.nix");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_input_raw() {
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["inputs"][0]["original"]["raw"] = json!("/home/x/flake");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_locked_path() {
    let mut value = profile_json_with_flake();
    node(&mut value, "local")["locked"]["path"] = json!("/home/x/local");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_rejects_absolute_locked_url() {
    let mut value = profile_json_with_flake();
    node(&mut value, "nixpkgs")["locked"]["url"] = json!("/home/x/url");
    assert!(matches!(decode_json(&value), Err(ProfileError::Invalid(_))));
}

#[test]
fn decode_accepts_absolute_paths_in_free_text_only() {
    // Deliberately excluded from path validation: free-text diagnostics are
    // scrubbed at construction by `Sanitizer` (see
    // `sanitizer_scrubs_home_prefix_from_strings`), not rejected by decode.
    let mut value = profile_json_with_flake();
    value["flake"]["value"]["flake_nix"]["state"] = json!({
        "unreadable": {
            "code": "read_failed",
            "detail": "cannot read /home/x/flake.nix"
        }
    });
    let profile = decode_json(&value).expect("free text is not a path");
    let Fact::Known(snapshot) = profile.flake() else {
        panic!("fixture must keep a known flake");
    };
    let FileState::Unreadable { detail, .. } = &snapshot.flake_nix.state else {
        panic!("state must remain unreadable");
    };
    assert_eq!(detail, "cannot read /home/x/flake.nix");
}

#[test]
fn sanitizer_sets_root_sentinel_and_relative_paths() {
    let (fact, _) = sanitized();
    let Fact::Known(snapshot) = fact else {
        panic!("sanitizer returns Known");
    };
    assert!(snapshot.root.as_os_str().is_empty());
    assert_eq!(snapshot.flake_nix.path, PathBuf::from("flake.nix"));
    assert_eq!(snapshot.flake_lock.path, PathBuf::from("flake.lock"));
    assert_no_absolute_paths(&snapshot);
}

#[test]
fn sanitizer_clears_raw_and_url_with_unknowns() {
    let (fact, unknowns) = sanitized();
    let Fact::Known(snapshot) = fact else {
        panic!("sanitizer returns Known");
    };
    assert!(snapshot.inputs.iter().all(|input| {
        input
            .original
            .as_ref()
            .is_some_and(|original| original.raw.is_empty())
    }));
    for node in &snapshot.flake_lock.nodes {
        if let Some(original) = &node.original {
            assert!(original.raw.is_none());
            assert!(original.url.is_none());
        }
        if let Some(locked) = &node.locked {
            assert!(locked.raw.is_none());
            assert!(locked.url.is_none());
        }
    }
    assert!(unknowns.iter().any(|unknown| {
        unknown.code == ProfileUnknownCode::SensitiveFieldCleared
            && field_suffix(&unknown.scope, "raw")
    }));
    assert!(unknowns.iter().any(|unknown| {
        unknown.code == ProfileUnknownCode::SensitiveFieldCleared
            && field_suffix(&unknown.scope, "url")
    }));
}

#[test]
fn sanitizer_marks_outside_root_paths() {
    let mut snapshot = raw_snapshot();
    snapshot.flake_nix.path = PathBuf::from("/etc/outside.nix");
    let (fact, unknowns) = Sanitizer::new(Path::new(ROOT)).flake(snapshot);
    let Fact::Known(snapshot) = fact else {
        panic!("sanitizer returns Known");
    };
    assert_eq!(snapshot.flake_nix.path, PathBuf::from("<outside-root>"));
    assert!(unknowns.iter().any(|unknown| {
        unknown.code == ProfileUnknownCode::PathOutsideRoot
            && unknown.scope == "flake.files[0].path"
    }));
}

#[test]
fn sanitizer_scrubs_home_prefix_from_strings() {
    let mut snapshot = raw_snapshot();
    snapshot.flake_nix.state = FileState::Unreadable {
        code: "read_failed".to_string(),
        detail: format!("cannot read {ROOT}/flake.nix"),
    };
    let (fact, unknowns) = Sanitizer::new(Path::new(ROOT))
        .with_scrub_text("/home/tester")
        .flake(snapshot);
    let Fact::Known(snapshot) = fact else {
        panic!("sanitizer returns Known");
    };
    let FileState::Unreadable { detail, .. } = &snapshot.flake_nix.state else {
        panic!("state remains unreadable");
    };
    assert!(!detail.contains("/home/tester"));
    assert!(detail.contains("<root>"));
    assert!(unknowns.iter().any(|unknown| {
        unknown.code == ProfileUnknownCode::StringScrubbed
            && unknown.scope == "flake.flake_nix.state.detail"
    }));
}

#[test]
fn absent_and_unknown_are_distinct() {
    let absent = ProfileV1::new(
        host(),
        config(),
        toolchain(),
        Fact::Absent,
        PackageInventory::Absent,
        Vec::new(),
    )
    .expect("absent profile");
    let unknown = ProfileV1::new(
        host(),
        config(),
        toolchain(),
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed,
        },
        PackageInventory::Absent,
        Vec::new(),
    )
    .expect("unknown profile");
    let absent_json = absent.to_json().expect("absent JSON");
    let unknown_json = unknown.to_json().expect("unknown JSON");
    assert_ne!(absent_json, unknown_json);
    assert_eq!(
        ProfileV1::decode(&absent_json).expect("decode absent"),
        absent
    );
    assert_eq!(
        ProfileV1::decode(&unknown_json).expect("decode unknown"),
        unknown
    );
}

#[test]
fn package_inventory_states_round_trip() {
    let states = vec![
        PackageInventory::Known {
            packages: vec![
                PackageProfile {
                    name: "zeta".to_string(),
                    version: Fact::Absent,
                },
                PackageProfile {
                    name: "alpha".to_string(),
                    version: Fact::Known("1".to_string()),
                },
            ],
        },
        PackageInventory::Absent,
        PackageInventory::NotApplicable,
        PackageInventory::Invalid {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        },
        PackageInventory::Unknown {
            code: ProfileUnknownCode::PackageInventoryUnavailable,
        },
    ];
    for packages in states {
        let profile = ProfileV1::new(
            host(),
            config(),
            toolchain(),
            Fact::Absent,
            packages,
            Vec::new(),
        )
        .expect("inventory profile");
        let decoded = ProfileV1::decode(&profile.to_json().expect("inventory JSON"))
            .expect("inventory decode");
        assert_eq!(decoded, profile);
        if let PackageInventory::Known { packages } = profile.packages() {
            assert_eq!(
                packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
                vec!["alpha", "zeta"]
            );
        }
    }
}

#[test]
fn constructor_rejects_unsorted_or_duplicate_packages() {
    let duplicate = PackageInventory::Known {
        packages: vec![
            PackageProfile {
                name: "same".to_string(),
                version: Fact::Absent,
            },
            PackageProfile {
                name: "same".to_string(),
                version: Fact::Known("2".to_string()),
            },
        ],
    };
    assert!(matches!(
        ProfileV1::new(
            host(),
            config(),
            toolchain(),
            Fact::Absent,
            duplicate,
            Vec::new()
        ),
        Err(ProfileError::Invalid(message)) if message.contains("duplicate")
    ));

    let unsorted = PackageInventory::Known {
        packages: vec![
            PackageProfile {
                name: "z".to_string(),
                version: Fact::Absent,
            },
            PackageProfile {
                name: "a".to_string(),
                version: Fact::Absent,
            },
        ],
    };
    let profile = ProfileV1::new(
        host(),
        config(),
        toolchain(),
        Fact::Absent,
        unsorted,
        Vec::new(),
    )
    .expect("new sorts package names");
    assert!(matches!(
        profile.packages(),
        PackageInventory::Known { packages }
            if packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>() == vec!["a", "z"]
    ));
}

#[test]
fn relative_path_rejects_absolute_and_dotdot() {
    for text in [
        "/home/x",
        "../x",
        "a/../b",
        "./x",
        "",
        "~/.config",
        "a//b",
        "a/",
    ] {
        assert!(
            RelativePath::new(text).is_err(),
            "{text:?} must be rejected"
        );
    }
    assert_eq!(
        RelativePath::new("modules/nhs.nix")
            .expect("valid relative path")
            .as_str(),
        "modules/nhs.nix"
    );
}

fn field_suffix(scope: &str, field: &str) -> bool {
    scope
        .rsplit_once('.')
        .is_some_and(|(_, suffix)| suffix == field)
}

fn assert_no_absolute_paths(snapshot: &FlakeSnapshot) {
    assert!(snapshot.root.as_os_str().is_empty());
    assert!(!snapshot.flake_nix.path.is_absolute());
    assert!(!snapshot.flake_lock.path.is_absolute());
    if let Some(home_manager) = &snapshot.home_manager {
        if let Some(path) = &home_manager.main_file {
            assert!(!path.is_absolute());
        }
        for path in &home_manager.modules {
            assert!(!path.is_absolute());
        }
    }
    if let Some(nixos) = &snapshot.nixos {
        if let Some(path) = &nixos.main_file {
            assert!(!path.is_absolute());
        }
    }
}
