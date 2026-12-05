//! M8 static flake parser tests. No process, network, store or write.

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::path::Path;

use nhs_core::flake::{
    parse_snapshot, FactSource, FactState, FileInput, FileState, InputKind, UnknownCode,
};

const FLAKE: &str = r#"
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    home-manager.url = "github:nix-community/home-manager";
    home-manager.follows = "nixpkgs";
    local.url = "path:./local";
  };
  outputs = { self, nixpkgs, home-manager, ... }: {
    homeConfigurations."tester" = home-manager.lib.homeManagerConfiguration {
      modules = [ ./home.nix ];
    };
    nixosConfigurations.box = nixpkgs.lib.nixosSystem {
      modules = [ ./configuration.nix ];
    };
    packages.x86_64-linux.default = nixpkgs.legacyPackages.x86_64-linux.hello;
  };
}
"#;

const LOCK: &str = r#"{
  "version": 7,
  "root": "root",
  "nodes": {
    "root": { "inputs": { "nixpkgs": "nixpkgs", "home-manager": "home-manager", "local": "local" } },
    "nixpkgs": { "locked": { "type": "github", "rev": "abc123", "narHash": "sha256-nixpkgs" } },
    "home-manager": { "locked": { "type": "github", "rev": "def456", "narHash": "sha256-hm" } },
    "local": { "locked": { "type": "path", "path": "./local" } },
    "unmatched": { "locked": { "type": "git", "rev": "unused" } }
  }
}"#;

fn snapshot(flake: FileInput, lock: FileInput) -> nhs_core::flake::FlakeSnapshot {
    parse_snapshot(Path::new("/home/t/flake"), flake, &lock, "x86_64", "linux")
}

#[test]
fn static_flake_and_lock_facts_keep_provenance_and_order() {
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found("/home/t/flake/flake.lock".into(), LOCK.to_string()),
    );
    assert_eq!(parsed.format_version, 1);
    assert_eq!(parsed.flake_nix.provenance.source, FactSource::Static);
    assert_eq!(
        parsed.compatibility.host_provenance.source,
        FactSource::Host
    );
    assert_eq!(
        parsed.compatibility.flake_provenance.source,
        FactSource::Static
    );
    assert_eq!(parsed.compatibility.declared_systems, vec!["x86_64-linux"]);
    assert_eq!(
        parsed.home_manager.as_ref().unwrap().attr.as_deref(),
        Some("tester")
    );
    assert_eq!(
        parsed.home_manager.as_ref().unwrap().references_home_nix,
        Some(true)
    );
    assert_eq!(parsed.nixos.as_ref().unwrap().host.as_deref(), Some("box"));
    assert!(parsed
        .inputs
        .iter()
        .any(|input| input.name == "local" && input.kind == InputKind::Path));
    assert!(parsed
        .inputs
        .iter()
        .any(|input| input.name == "home-manager" && !input.follows.is_empty()));
    assert_eq!(
        parsed
            .flake_lock
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        vec!["root", "nixpkgs", "home-manager", "local", "unmatched"],
        "lock node order is preserved"
    );
    assert_eq!(
        parsed
            .inputs
            .iter()
            .map(|input| input.name.as_str())
            .collect::<Vec<_>>(),
        vec!["home-manager", "local", "nixpkgs"],
        "inputs are sorted"
    );
    assert!(parsed
        .outputs
        .attribute_names
        .iter()
        .any(|output| output.name == "homeConfigurations"));
}

#[test]
fn missing_lock_does_not_invent_inputs() {
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(parsed.flake_lock.state, FileState::Missing);
    assert!(parsed.flake_lock.nodes.is_empty());
    let nixpkgs = parsed
        .inputs
        .iter()
        .find(|input| input.name == "nixpkgs")
        .expect("flake input");
    assert_eq!(nixpkgs.state, FactState::MissingLock);
    assert!(nixpkgs.locked.is_none());
}

#[test]
fn malformed_lock_is_explicit_not_guessed() {
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found("/home/t/flake/flake.lock".into(), "{ not json".to_string()),
    );
    assert!(matches!(
        parsed.flake_lock.state,
        FileState::Malformed { .. }
    ));
    assert!(parsed.flake_lock.nodes.is_empty());
}

#[test]
fn dynamic_outputs_are_partial_with_a_stable_code() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            FLAKE.replace(
                "packages.x86_64-linux.default",
                "packages.${system}.default",
            ),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(parsed.outputs.state, FactState::Partial);
    assert!(parsed
        .unknowns
        .iter()
        .any(|unknown| unknown.code == UnknownCode::DynamicExpression));
}

#[test]
fn too_large_and_unreadable_states_stay_explicit() {
    let parsed = snapshot(
        FileInput::state(
            "/home/t/flake/flake.nix".into(),
            FileState::TooLarge {
                limit: 2 * 1024 * 1024,
            },
        ),
        FileInput::state(
            "/home/t/flake/flake.lock".into(),
            FileState::Unreadable {
                code: "read".into(),
                detail: "denied".into(),
            },
        ),
    );
    assert!(matches!(parsed.flake_nix.state, FileState::TooLarge { .. }));
    assert!(matches!(
        parsed.flake_lock.state,
        FileState::Unreadable { .. }
    ));
    assert!(parsed.inputs.is_empty());
}

#[test]
fn unparseable_flake_is_malformed_and_produces_no_guessed_facts() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            "{ this is not nix".to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert!(matches!(
        parsed.flake_nix.state,
        FileState::Malformed { .. }
    ));
    assert!(parsed.home_manager.is_none());
    assert!(parsed.nixos.is_none());
}

#[test]
fn flake_utils_multi_system_is_conservative() {
    let text = r#"{ inputs = { nixpkgs.url = "github:NixOS/nixpkgs"; flake-utils.url = "github:numtide/flake-utils"; }; outputs = { self, nixpkgs, flake-utils, ... }: flake-utils.lib.eachDefaultSystem (system: { packages.${system}.default = nixpkgs.legacyPackages.${system}.hello; }); }"#;
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), text.to_string()),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert!(matches!(parsed.outputs.state, FactState::Partial));
    assert!(parsed
        .outputs
        .attribute_names
        .iter()
        .any(|output| output.name == "packages"));
}

fn lock_with_nodes(nodes: &str) -> FileInput {
    FileInput::found(
        "/home/t/flake/flake.lock".into(),
        format!(r#"{{"version":7,"root":"root","nodes":{{{nodes}}}}}"#),
    )
}

#[test]
fn lock_unmatched_missing_and_cycle_are_explicit() {
    let unmatched = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        lock_with_nodes(r#""root":{"inputs":{"nixpkgs":"nixpkgs"}},"nixpkgs":{},"orphan":{}"#),
    );
    assert!(unmatched
        .flake_lock
        .unmatched_nodes
        .contains(&"orphan".to_string()));
    assert!(unmatched
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::UnmatchedLockNode));

    let missing = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        lock_with_nodes(r#""root":{"inputs":{"nixpkgs":"gone"}}"#),
    );
    assert_eq!(missing.flake_lock.root_inputs[0].state, FactState::Unknown);
    assert!(missing
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::MissingLockEntry));

    let cycle = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        lock_with_nodes(r#""root":{"inputs":{"a":"a"}},"a":{"inputs":{"root":"root"}}"#),
    );
    assert!(cycle
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::LockCycle));
}

#[test]
fn non_found_flake_states_never_produce_found_outputs_or_compatibility() {
    for (state, expected) in [
        (FileState::Missing, FactState::Unknown),
        (
            FileState::Malformed {
                code: "x".into(),
                line: None,
                detail: "bad".into(),
            },
            FactState::Unsupported,
        ),
        (
            FileState::Unreadable {
                code: "x".into(),
                detail: "bad".into(),
            },
            FactState::Unknown,
        ),
        (
            FileState::TooLarge {
                limit: 2 * 1024 * 1024,
            },
            FactState::TooLarge,
        ),
        (
            FileState::Unsupported {
                code: "x".into(),
                detail: "bad".into(),
            },
            FactState::Unsupported,
        ),
    ] {
        let parsed = snapshot(
            FileInput::state("/home/t/flake/flake.nix".into(), state),
            FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
        );
        assert_eq!(parsed.outputs.state, expected, "outputs for {expected:?}");
        assert_ne!(parsed.compatibility.state, FactState::Found);
        assert!(
            !parsed.unknowns.is_empty(),
            "non-found state must explain itself"
        );
    }
}

#[test]
fn comments_and_strings_do_not_create_facts() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"
{
  # homeConfigurations nixosConfigurations packages checks x86_64-linux ${ home.nix
  outputs = { self, ... }: {
    description = "homeConfigurations packages checks x86_64-linux home.nix";
  };
}
"#
            .to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert!(parsed.home_manager.is_none());
    assert!(parsed.nixos.is_none());
    assert!(parsed
        .outputs
        .attribute_names
        .iter()
        .all(|output| !matches!(
            output.name.as_str(),
            "homeConfigurations" | "nixosConfigurations" | "packages" | "checks"
        )));
    assert!(parsed.compatibility.declared_systems.is_empty());
    assert_eq!(
        parsed.outputs.state,
        FactState::Found,
        "comments are not dynamic"
    );
}

#[test]
fn quoted_home_configuration_uses_the_literal_attr() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { homeConfigurations."alice" = { }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        parsed.home_manager.and_then(|hm| hm.attr).as_deref(),
        Some("alice")
    );
}

#[test]
fn output_merge_is_partial_not_found() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = inputs // { packages = { }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(parsed.outputs.state, FactState::Partial);
    assert!(parsed
        .outputs
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::UnsupportedSyntax
            || u.code == UnknownCode::DynamicExpression));
}

#[test]
fn literal_outputs_are_exact() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { packages = { }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        parsed
            .outputs
            .attribute_names
            .iter()
            .map(|o| o.name.as_str())
            .collect::<Vec<_>>(),
        vec!["packages"]
    );
}

#[test]
fn nixos_main_file_and_home_manager_relation_are_only_literal() {
    let with_path = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { nixosConfigurations.box = { modules = [ ./nixos/configuration.nix ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        with_path
            .nixos
            .as_ref()
            .and_then(|nixos| nixos.main_file.clone()),
        Some(std::path::PathBuf::from(
            "/home/t/flake/nixos/configuration.nix"
        ))
    );
    assert_eq!(
        with_path
            .nixos
            .as_ref()
            .and_then(|nixos| nixos.home_manager_module),
        None,
        "no literal home-manager relation is visible"
    );

    let comment_only = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { nixosConfigurations.box = { modules = [ ]; }; }; } # home-manager"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        comment_only
            .nixos
            .as_ref()
            .and_then(|nixos| nixos.home_manager_module),
        None
    );
    assert_ne!(
        comment_only
            .nixos
            .as_ref()
            .and_then(|nixos| nixos.main_file.clone()),
        Some(std::path::PathBuf::from("/home/t/flake/flake.nix"))
    );
}

#[test]
fn home_manager_modules_are_literal_paths_and_partial_when_dynamic() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, home-manager, ... }: { homeConfigurations."alice" = home-manager.lib.homeManagerConfiguration { modules = [ ./home.nix ./modules/common.nix ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    let hm = parsed.home_manager.expect("home manager fact");
    assert_eq!(hm.attr.as_deref(), Some("alice"));
    assert_eq!(
        hm.main_file.as_deref(),
        Some(std::path::Path::new("/home/t/flake/home.nix"))
    );
    assert_eq!(hm.modules.len(), 2);
    assert!(hm
        .modules
        .iter()
        .any(|path| path.ends_with("modules/common.nix")));

    let partial = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, home-manager, ... }: { homeConfigurations.alice = home-manager.lib.homeManagerConfiguration { modules = [ ./home.nix (import ./dynamic.nix) ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        partial.home_manager.expect("home manager").state,
        FactState::Partial
    );
    assert!(partial.unknowns.iter().any(|u| u.scope == "home_manager"));
}

#[test]
fn nixos_main_accepts_any_literal_module_path_and_prefers_configuration_nix() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { nixosConfigurations.box = { modules = [ ./hosts/host/default.nix ./hosts/host/configuration.nix ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        parsed.nixos.expect("nixos fact").main_file.as_deref(),
        Some(std::path::Path::new(
            "/home/t/flake/hosts/host/configuration.nix"
        ))
    );
    let default_only = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { nixosConfigurations.box = { modules = [ ./hosts/host/default.nix ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(
        default_only.nixos.expect("nixos fact").main_file.as_deref(),
        Some(std::path::Path::new("/home/t/flake/hosts/host/default.nix"))
    );
}

#[test]
fn lock_root_and_edge_shape_failures_are_malformed_or_unknown() {
    let missing_root = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found(
            "/home/t/flake/flake.lock".into(),
            r#"{"version":7,"nodes":{}}"#.to_string(),
        ),
    );
    assert!(
        matches!(missing_root.flake_lock.state, FileState::Malformed { ref code, .. } if code == "missing_root")
    );
    assert_ne!(missing_root.compatibility.state, FactState::Found);

    let absent_root = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found(
            "/home/t/flake/flake.lock".into(),
            r#"{"version":7,"root":"root","nodes":{"other":{}}}"#.to_string(),
        ),
    );
    assert!(
        matches!(absent_root.flake_lock.state, FileState::Malformed { ref code, .. } if code == "root_absent")
    );

    let bad_edge = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found("/home/t/flake/flake.lock".into(), r#"{"version":7,"root":"root","nodes":{"root":{"inputs":{"nixpkgs":{}}},"nixpkgs":{}}}"#.to_string()),
    );
    assert_eq!(bad_edge.flake_lock.nodes[0].state, FactState::Unknown);
    assert!(bad_edge
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::UnsupportedSyntax && u.scope == "flake.lock"));
}

#[test]
fn legacy_packages_select_contributes_declared_systems() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, nixpkgs, home-manager, ... }: { homeConfigurations.tester = home-manager.lib.homeManagerConfiguration { pkgs = nixpkgs.legacyPackages.x86_64-linux; modules = [ ./home.nix ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(parsed.compatibility.declared_systems, vec!["x86_64-linux"]);
}

#[test]
fn description_strings_do_not_declare_systems() {
    let parsed = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ description = "x86_64-linux"; outputs = { self, ... }: { packages.x86_64-linux.default = 1; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert_eq!(parsed.compatibility.declared_systems, vec!["x86_64-linux"]);
    let only_description = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ description = "x86_64-linux"; outputs = { self, ... }: {}; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    assert!(only_description.compatibility.declared_systems.is_empty());
}

#[test]
fn partial_facts_carry_their_own_unsupported_unknown() {
    let home = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, home-manager, ... }: { homeConfigurations.alice = home-manager.lib.homeManagerConfiguration { modules = [ ./home.nix (import ./dynamic.nix) ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    let hm = home.home_manager.expect("home manager");
    assert_eq!(hm.state, FactState::Partial);
    assert!(hm
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::UnsupportedSyntax && u.scope == "home_manager"));

    let nixos = snapshot(
        FileInput::found(
            "/home/t/flake/flake.nix".into(),
            r#"{ outputs = { self, ... }: { nixosConfigurations.box = { modules = [ ./host.nix (import ./dynamic.nix) ]; }; }; }"#.to_string(),
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    let nixos = nixos.nixos.expect("nixos");
    assert_eq!(nixos.state, FactState::Partial);
    assert!(nixos
        .unknowns
        .iter()
        .any(|u| u.code == UnknownCode::UnsupportedSyntax && u.scope == "nixos"));
}

/// NHS-B04: strict decoding must reject fields this schema does not know.
#[test]
fn snapshot_rejects_unknown_fields() {
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found("/home/t/flake/flake.lock".into(), LOCK.to_string()),
    );
    let mut value = serde_json::to_value(parsed).expect("snapshot JSON");
    value["unknown_field"] = serde_json::json!(true);
    assert!(serde_json::from_value::<nhs_core::flake::FlakeSnapshot>(value).is_err());
}

/// NHS-B04: a snapshot must survive a JSON round trip unchanged, so Lock &
/// Export can persist it without inventing a second schema.
#[test]
fn snapshot_round_trips_through_json() {
    let parsed = snapshot(
        FileInput::found("/home/t/flake/flake.nix".into(), FLAKE.to_string()),
        FileInput::found("/home/t/flake/flake.lock".into(), LOCK.to_string()),
    );
    let encoded = serde_json::to_string(&parsed).expect("serialize");
    let decoded: nhs_core::flake::FlakeSnapshot =
        serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, parsed);

    let png_states = snapshot(
        FileInput::state(
            "/home/t/flake/flake.nix".into(),
            FileState::TooLarge {
                limit: 2 * 1024 * 1024,
            },
        ),
        FileInput::state("/home/t/flake/flake.lock".into(), FileState::Missing),
    );
    let encoded = serde_json::to_string(&png_states).expect("serialize states");
    let decoded: nhs_core::flake::FlakeSnapshot =
        serde_json::from_str(&encoded).expect("deserialize states");
    assert_eq!(decoded, png_states);
}
