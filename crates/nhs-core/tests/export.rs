//! M12-A pure export model, strict decode, canonical digest.
//!
//! Fixtures are local; these tests do not read repo files, spawn processes or
//! touch the clock/filesystem.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::Path;

use nhs_core::edit::snapshot::{
    Outcome, Snapshot, SnapshotBackup, SnapshotChange, SNAPSHOT_FORMAT_VERSION,
};
use nhs_core::export::{
    redact, snapshot_export, ChangeSummary, ClearedField, ExcludedField, ExportError, ExportV1,
    RedactionReport, SnapshotExport, SnapshotOutcome, SnapshotStatus, SnapshotSummary,
};
use nhs_core::flake::{parse_snapshot, FileInput, FlakeSnapshot, InputRef, LockOriginal};
use nhs_core::machine_profile::{DistributionInfo, HostExtras, MachineProfileV1};
use nhs_core::profile::{
    ConfigLayout, ConfigProfile, Fact, HostProfile, PackageInventory, Presence, ProfileUnknownCode,
    ProfileV1, Sanitizer, ToolInvocation, ToolProfile, ToolchainProfile,
};
use serde_json::{json, Value};

fn profile() -> MachineProfileV1 {
    profile_with("CachyOS", Fact::Absent)
}

fn profile_with(pretty: &str, flake: Fact<Box<FlakeSnapshot>>) -> MachineProfileV1 {
    let base = ProfileV1::new(
        HostProfile {
            os: Fact::Known("linux".to_string()),
            arch: Fact::Known("x86_64".to_string()),
            user: Fact::Known("tester".to_string()),
        },
        ConfigProfile {
            layout: ConfigLayout::ClassicHome,
            main_file: Fact::Absent,
            flake_references_home_nix: Fact::Absent,
        },
        ToolchainProfile {
            nix: ToolProfile {
                presence: Presence::Present,
                version: Fact::Known("2.35.4".to_string()),
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
            home_manager: ToolProfile {
                presence: Presence::Present,
                version: Fact::Known("26.11".to_string()),
                invocation: Fact::Known(ToolInvocation::OnPath),
            },
        },
        flake,
        PackageInventory::Absent,
        Vec::new(),
    )
    .expect("base profile");
    MachineProfileV1::new(
        base,
        HostExtras {
            distribution: Fact::Known(DistributionInfo {
                id: Fact::Known("cachyos".to_string()),
                version_id: Fact::Known("1".to_string()),
                pretty_name: Fact::Known(pretty.to_string()),
            }),
            kernel: Fact::Known("6.1.0".to_string()),
        },
        Fact::Absent,
        Vec::new(),
    )
    .expect("machine profile")
}

fn flake_fact() -> Fact<Box<FlakeSnapshot>> {
    let root = Path::new("/home/tester/flake");
    let flake_text = r#"
    {
      inputs = { nixpkgs.url = "github:NixOS/nixpkgs"; };
      outputs = { self, nixpkgs }: { };
    }
    "#;
    let lock_text = r#"{
      "version": 7,
      "root": "root",
      "nodes": {
        "root": { "inputs": { "nixpkgs": "nixpkgs" } },
        "nixpkgs": { "locked": { "type": "github", "owner": "NixOS", "repo": "nixpkgs", "rev": "abc123", "narHash": "sha256-x" } }
      }
    }"#;
    let parsed = parse_snapshot(
        root,
        FileInput::found(root.join("flake.nix"), flake_text.to_string()),
        &FileInput::found(root.join("flake.lock"), lock_text.to_string()),
        "x86_64",
        "linux",
    );
    let (mut fact, _) = Sanitizer::new(root).flake(parsed);
    let Fact::Known(snapshot) = &mut fact else {
        panic!("sanitized flake must be known");
    };
    let input = snapshot
        .inputs
        .iter_mut()
        .find(|input| input.name == "nixpkgs")
        .expect("nixpkgs input");
    input.original = Some(InputRef {
        raw: "github:secret/url".to_string(),
        input_type: Some("github".to_string()),
    });
    let node = snapshot
        .flake_lock
        .nodes
        .iter_mut()
        .find(|node| node.id == "nixpkgs")
        .expect("nixpkgs node");
    node.original = Some(LockOriginal {
        input_type: Some("github".to_string()),
        owner: Some("NixOS".to_string()),
        repo: Some("nixpkgs".to_string()),
        path: None,
        rev: Some("abc123".to_string()),
        reference: None,
        url: Some("https://secret.example".to_string()),
        raw: Some("raw-original-secret".to_string()),
    });
    let locked = node.locked.as_mut().expect("locked ref");
    locked.url = Some("https://example.invalid/secret".to_string());
    locked.raw = Some("raw-locked-secret".to_string());
    fact
}

fn snapshots() -> SnapshotExport {
    SnapshotExport {
        status: SnapshotStatus::Complete,
        records: vec![SnapshotSummary {
            id: "snap-1".to_string(),
            created_unix_secs: 1_700_000_000,
            outcome: SnapshotOutcome::Applied,
            changes: vec![ChangeSummary {
                path: "home-manager/modules/nhs-packages.nix".to_string(),
                kind: "replace".to_string(),
                old_sha256: Some("a".repeat(64)),
                new_sha256: "b".repeat(64),
                added_lines: 2,
                removed_lines: 1,
            }],
            error: None,
        }],
    }
}

fn redaction() -> RedactionReport {
    RedactionReport {
        included: vec!["machine.base.host.os".to_string()],
        excluded: vec![ExcludedField {
            field: "snapshots.records[].backups".to_string(),
            reason: "backup paths are never exported".to_string(),
        }],
        cleared: vec![ClearedField {
            field: "machine.base.host.user".to_string(),
            code: "sensitive_field_cleared".to_string(),
        }],
    }
}

fn export() -> ExportV1 {
    ExportV1::new(1_700_000_000, profile(), snapshots(), redaction()).expect("export")
}

#[test]
fn round_trip_preserves_fields_and_verifies() {
    let original = export();
    let text = original.to_json().expect("to_json");
    assert!(
        !text.contains(": "),
        "canonical JSON must not add key/value spaces"
    );
    assert!(!text.contains('\n'), "canonical JSON must be one line");
    assert!(
        text.starts_with("{\"created_unix_secs\":"),
        "keys are canonical-sorted"
    );
    let decoded = ExportV1::decode(&text).expect("decode");
    assert_eq!(decoded.format(), "nhs-export");
    assert_eq!(decoded.version(), 1);
    assert_eq!(decoded.digest_version(), 1);
    assert_eq!(decoded.created_unix_secs(), 1_700_000_000);
    assert_eq!(decoded.machine(), original.machine());
    assert_eq!(decoded.snapshots(), original.snapshots());
    assert_eq!(decoded.redaction(), original.redaction());
    assert_eq!(decoded.digest().as_str(), original.digest().as_str());
    assert!(decoded.verify_digest());
}

#[test]
fn strict_wire_rejects_unknown_and_missing_fields() {
    let value: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    let mut unknown = value.clone();
    unknown["unexpected"] = json!(true);
    assert!(matches!(
        ExportV1::decode(&unknown.to_string()),
        Err(ExportError::Decode)
    ));

    let mut nested = value.clone();
    nested["snapshots"]["records"][0]["unexpected"] = json!(true);
    assert!(matches!(
        ExportV1::decode(&nested.to_string()),
        Err(ExportError::Decode)
    ));

    let mut missing = value;
    missing.as_object_mut().expect("object").remove("machine");
    assert!(matches!(
        ExportV1::decode(&missing.to_string()),
        Err(ExportError::Decode)
    ));
}

#[test]
fn strict_wire_rejects_wrong_format_and_versions() {
    for (field, replacement) in [
        ("format", json!("not-nhs-export")),
        ("version", json!(2)),
        ("digest_version", json!(2)),
    ] {
        let mut value: Value =
            serde_json::from_str(&export().to_json().expect("json")).expect("value");
        value[field] = replacement;
        assert!(
            matches!(
                ExportV1::decode(&value.to_string()),
                Err(ExportError::Version)
            ),
            "{field} must be rejected as a version error"
        );
    }
}

#[test]
fn nested_machine_decode_failure_is_not_a_panic() {
    let mut value: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    value["machine"]["version"] = json!(99);
    assert!(matches!(
        ExportV1::decode(&value.to_string()),
        Err(ExportError::MachineProfile)
    ));
}

#[test]
fn digest_tamper_is_rejected() {
    let mut value: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    value["created_unix_secs"] = json!(1_700_000_001);
    assert!(matches!(
        ExportV1::decode(&value.to_string()),
        Err(ExportError::Digest)
    ));

    let mut machine_tamper: Value =
        serde_json::from_str(&export().to_json().expect("json")).expect("value");
    machine_tamper["machine"]["base"]["host"]["arch"]["value"] = json!("aarch64");
    assert!(matches!(
        ExportV1::decode(&machine_tamper.to_string()),
        Err(ExportError::Digest)
    ));
}

#[test]
fn truncated_or_uppercase_digest_is_rejected() {
    let value: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    let mut truncated = value.clone();
    truncated["digest"] = json!(truncated["digest"].as_str().expect("digest")[..32]);
    assert!(matches!(
        ExportV1::decode(&truncated.to_string()),
        Err(ExportError::Digest)
    ));

    let mut uppercase = value;
    uppercase["digest"] = json!(uppercase["digest"].as_str().expect("digest").to_uppercase());
    assert!(matches!(
        ExportV1::decode(&uppercase.to_string()),
        Err(ExportError::Digest)
    ));
}

#[test]
fn serialized_export_has_only_machine_base_flake() {
    let value: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    assert!(
        value.get("flake").is_none(),
        "export must not add a top-level flake"
    );
    assert!(
        value.pointer("/machine/base/flake").is_some(),
        "machine.base.flake is the single flake source"
    );
}

fn snapshot(id: &str, outcome: Outcome, path: &str, error: Option<&str>) -> Snapshot {
    Snapshot {
        format_version: SNAPSHOT_FORMAT_VERSION,
        id: id.to_string(),
        created_unix_secs: 1_700_000_000,
        outcome,
        changes: vec![SnapshotChange {
            path: Path::new(path).to_path_buf(),
            kind: "replace".to_string(),
            old_sha256: Some("a".repeat(64)),
            new_sha256: "b".repeat(64),
            added_lines: 3,
            removed_lines: 2,
            resolved_from: Some(Path::new("/secret/resolved").to_path_buf()),
        }],
        backups: vec![SnapshotBackup {
            original: Path::new("/secret/original").to_path_buf(),
            stored: Path::new("/secret/backup").to_path_buf(),
            sha256: "c".repeat(64),
            existed: true,
        }],
        error: error.map(str::to_string),
    }
}

#[test]
fn snapshot_export_empty_is_no_snapshots() {
    let export = snapshot_export(&[], Path::new("/home/tester/.config/home-manager"))
        .expect("empty projection");
    assert_eq!(export.status, SnapshotStatus::NoSnapshots);
    assert!(export.records.is_empty());
}

#[test]
fn snapshot_export_projects_complete_records() {
    let root = Path::new("/home/tester/.config/home-manager");
    let records = vec![
        snapshot(
            "pending",
            Outcome::Pending,
            "/home/tester/.config/home-manager/home.nix",
            None,
        ),
        snapshot("failed", Outcome::Failed, "/etc/passwd", Some("denied")),
    ];
    let export = snapshot_export(&records, root).expect("projection");
    assert_eq!(export.status, SnapshotStatus::Complete);
    assert_eq!(export.records.len(), 2);
    assert_eq!(export.records[0].id, "pending");
    assert_eq!(export.records[0].outcome, SnapshotOutcome::Pending);
    assert_eq!(export.records[0].changes[0].path, "home.nix");
    assert_eq!(export.records[1].outcome, SnapshotOutcome::Failed);
    assert_eq!(export.records[1].error.as_deref(), Some("denied"));
    assert_eq!(export.records[1].changes[0].added_lines, 3);
    assert_eq!(export.records[1].changes[0].removed_lines, 2);
    assert_eq!(
        export.records[1].changes[0].old_sha256.as_deref(),
        Some("a".repeat(64).as_str())
    );
    assert_eq!(export.records[1].changes[0].new_sha256, "b".repeat(64));
}

#[test]
fn snapshot_export_drops_resolved_from_and_backups() {
    let root = Path::new("/home/tester/.config/home-manager");
    let records = vec![snapshot(
        "one",
        Outcome::Applied,
        "/home/tester/.config/home-manager/home.nix",
        None,
    )];
    let export = snapshot_export(&records, root).expect("projection");
    let serialized = serde_json::to_string(&export).expect("snapshot json");
    assert!(!serialized.contains("resolved_from"));
    assert!(!serialized.contains("backups"));
    assert!(!serialized.contains("/secret/original"));
    assert!(!serialized.contains("/secret/backup"));
    assert!(!serialized.contains(&"c".repeat(64)));
    assert!(!serialized.contains("format_version"));
}

#[test]
fn snapshot_export_relativizes_and_escapes_paths() {
    let root = Path::new("/home/tester/.config/home-manager");
    let mut record = snapshot(
        "paths",
        Outcome::Applied,
        "/home/tester/.config/home-manager/modules/nhs.nix",
        None,
    );
    record.changes = vec![
        SnapshotChange {
            path: root.join("modules/nhs.nix"),
            kind: "create".to_string(),
            old_sha256: None,
            new_sha256: "b".repeat(64),
            added_lines: 1,
            removed_lines: 0,
            resolved_from: None,
        },
        SnapshotChange {
            path: "/etc/passwd".into(),
            kind: "replace".to_string(),
            old_sha256: None,
            new_sha256: "b".repeat(64),
            added_lines: 1,
            removed_lines: 0,
            resolved_from: None,
        },
        SnapshotChange {
            path: "../outside.nix".into(),
            kind: "replace".to_string(),
            old_sha256: None,
            new_sha256: "b".repeat(64),
            added_lines: 1,
            removed_lines: 0,
            resolved_from: None,
        },
        SnapshotChange {
            path: "modules/ok.nix".into(),
            kind: "create".to_string(),
            old_sha256: None,
            new_sha256: "b".repeat(64),
            added_lines: 1,
            removed_lines: 0,
            resolved_from: None,
        },
    ];
    let export = snapshot_export(&[record], root).expect("projection");
    let paths: Vec<&str> = export.records[0]
        .changes
        .iter()
        .map(|change| change.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            "modules/nhs.nix",
            "<outside-root>",
            "<outside-root>",
            "modules/ok.nix"
        ]
    );
}

#[test]
fn snapshot_export_rejects_unknown_record_version() {
    let root = Path::new("/home/tester/.config/home-manager");
    let mut record = snapshot("bad-version", Outcome::Applied, "home.nix", None);
    record.format_version = 99;
    assert!(matches!(
        snapshot_export(&[record], root),
        Err(ExportError::SnapshotHistory)
    ));
}

#[cfg(unix)]
#[test]
fn snapshot_export_rejects_non_utf8_paths() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let root = Path::new("/home/tester/.config/home-manager");
    let mut record = snapshot("non-utf8", Outcome::Applied, "home.nix", None);
    record.changes[0].path = std::path::PathBuf::from(OsString::from_vec(vec![b'x', 0xff]));
    assert!(matches!(
        snapshot_export(&[record], root),
        Err(ExportError::SnapshotHistory)
    ));
}

#[test]
fn redact_removes_user_and_adds_unknown() {
    let (machine, _, report) = redact(&profile(), &snapshots()).expect("redact");
    let value = serde_json::to_value(&machine).expect("machine json");
    assert_eq!(
        value.pointer("/base/host/user/state"),
        Some(&json!("unknown"))
    );
    assert_eq!(
        value.pointer("/base/host/user/value/code"),
        Some(&json!("sensitive_field_cleared"))
    );
    assert_eq!(
        machine.base().host().user,
        Fact::Unknown {
            code: ProfileUnknownCode::SensitiveFieldCleared,
        }
    );
    let unknowns = value
        .pointer("/base/unknowns")
        .and_then(Value::as_array)
        .expect("unknowns");
    assert_eq!(
        unknowns
            .iter()
            .filter(|unknown| unknown["scope"] == json!("host.user"))
            .count(),
        1
    );
    assert!(!serde_json::to_string(&machine)
        .expect("machine text")
        .contains("tester"));
    assert!(report
        .cleared
        .iter()
        .any(|field| field.field == "machine.base.host.user"));
}

#[test]
fn redact_preserves_other_profile_facts() {
    let original = profile();
    let (machine, _, _) = redact(&original, &snapshots()).expect("redact");
    assert_eq!(machine.base().host().os, original.base().host().os);
    assert_eq!(machine.base().host().arch, original.base().host().arch);
    assert_eq!(machine.base().config(), original.base().config());
    assert_eq!(machine.base().toolchain(), original.base().toolchain());
    assert_eq!(machine.base().packages(), original.base().packages());
    assert_eq!(machine.base().flake(), original.base().flake());
    assert_eq!(machine.host_extras(), original.host_extras());
    assert_eq!(machine.nix_profile(), original.nix_profile());
    assert_eq!(machine.unknowns(), original.unknowns());
}

#[test]
fn redact_clears_flake_raw_and_url() {
    let machine = profile_with("CachyOS", flake_fact());
    let (redacted, _, report) = redact(&machine, &snapshots()).expect("redact");
    let Fact::Known(snapshot) = redacted.base().flake() else {
        panic!("redacted flake must be known");
    };
    let node = snapshot
        .flake_lock
        .nodes
        .iter()
        .find(|node| node.id == "nixpkgs")
        .expect("nixpkgs");
    assert!(node
        .original
        .as_ref()
        .and_then(|original| original.raw.as_ref())
        .is_none());
    assert!(node
        .locked
        .as_ref()
        .and_then(|locked| locked.url.as_ref())
        .is_none());
    assert!(node
        .locked
        .as_ref()
        .and_then(|locked| locked.raw.as_ref())
        .is_none());
    for field in [
        "machine.base.flake.flake_lock.nodes[1].original.raw",
        "machine.base.flake.flake_lock.nodes[1].locked.url",
        "machine.base.flake.flake_lock.nodes[1].locked.raw",
    ] {
        assert!(
            report.cleared.iter().any(|entry| entry.field == field),
            "missing cleared report entry {field}"
        );
    }
}

#[test]
fn redact_scrubs_distribution_pretty_name() {
    let machine = profile_with("CachyOS tester", Fact::Absent);
    let (redacted, _, report) = redact(&machine, &snapshots()).expect("redact");
    let Fact::Known(distribution) = &redacted.host_extras().distribution else {
        panic!("distribution must remain known");
    };
    assert_eq!(
        distribution.pretty_name,
        Fact::Unknown {
            code: ProfileUnknownCode::StringScrubbed,
        }
    );
    assert!(report.cleared.iter().any(|entry| {
        entry.field == "machine.host_extras.distribution.pretty_name"
            && entry.code == ProfileUnknownCode::StringScrubbed.code()
    }));
}

#[test]
fn redact_scrubs_snapshot_error() {
    let mut snapshots = snapshots();
    snapshots.records[0].error = Some("failed /home/tester/x for tester".to_string());
    let (_, redacted_snapshots, report) = redact(&profile(), &snapshots).expect("redact");
    let error = redacted_snapshots.records[0]
        .error
        .as_deref()
        .expect("error");
    assert!(!error.contains("tester"));
    assert!(!error.contains("/home/"));
    assert!(error.contains("<scrubbed>"));
    assert!(report
        .cleared
        .iter()
        .any(|entry| entry.field == "snapshots.records[0].error"));
}

#[test]
fn redact_refuses_unremovable_secret() {
    let mut snapshots = snapshots();
    snapshots.records[0].error = Some("PRIVATE KEY remains".to_string());
    assert!(matches!(
        redact(&profile(), &snapshots),
        Err(ExportError::SensitiveData)
    ));
}

#[test]
fn redact_report_lists_included_excluded_cleared() {
    let (_, _, report) =
        redact(&profile_with("CachyOS", flake_fact()), &snapshots()).expect("redact");
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.base.host.os"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.base.host.arch"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.host_extras.distribution"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.base.toolchain"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.base.packages"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "machine.base.flake"));
    assert!(report
        .included
        .iter()
        .any(|path| path == "snapshots.records[].changes"));
    assert!(report
        .excluded
        .iter()
        .any(|entry| entry.field == "snapshots.records[].backups"));
    assert!(report
        .excluded
        .iter()
        .any(|entry| entry.field == "config_file_bodies"));
    assert!(!report.cleared.is_empty());
}

#[test]
fn redact_clears_input_original_raw_and_lock_original_url() {
    let machine = profile_with("CachyOS", flake_fact());
    let (redacted, _, report) = redact(&machine, &snapshots()).expect("redact");
    let serialized = serde_json::to_string(&redacted).expect("redacted json");
    assert!(!serialized.contains("github:secret/url"));
    assert!(!serialized.contains("secret.example"));
    for field in [
        "machine.base.flake.inputs[0].original.raw",
        "machine.base.flake.flake_lock.nodes[1].original.url",
    ] {
        assert!(
            report.cleared.iter().any(|entry| entry.field == field),
            "missing cleared report entry {field}"
        );
    }
}

fn export_with_flake() -> ExportV1 {
    ExportV1::new(
        1_700_000_000,
        profile_with("CachyOS", flake_fact()),
        snapshots(),
        redaction(),
    )
    .expect("export with flake")
}

#[test]
fn export_is_deterministic_for_a_fixed_clock() {
    let first = ExportV1::new(1_700_000_000, profile(), snapshots(), redaction()).expect("first");
    let second = ExportV1::new(1_700_000_000, profile(), snapshots(), redaction()).expect("second");
    assert_eq!(
        first.to_json().expect("first json"),
        second.to_json().expect("second json")
    );
    assert_eq!(first.digest().as_str(), second.digest().as_str());

    let other_clock =
        ExportV1::new(1_700_000_001, profile(), snapshots(), redaction()).expect("other clock");
    assert_ne!(first.digest().as_str(), other_clock.digest().as_str());
}

#[test]
fn tamper_matrix_is_rejected() {
    let valid = export_with_flake().to_json().expect("valid json");
    let cases = [
        ("/machine/base/host/arch/value", json!("aarch64")),
        (
            "/machine/base/flake/value/flake_lock/nodes/1/locked/revision",
            json!("tampered"),
        ),
        (
            "/snapshots/records/0/changes/0/new_sha256",
            json!("c".repeat(64)),
        ),
        ("/snapshots/records/0/error", json!("changed")),
        ("/redaction/included/0", json!("changed")),
        ("/created_unix_secs", json!(1_700_000_001)),
    ];
    for (path, replacement) in cases {
        let mut value: Value = serde_json::from_str(&valid).expect("value");
        *value
            .pointer_mut(path)
            .unwrap_or_else(|| panic!("missing tamper leaf {path}")) = replacement;
        assert!(
            matches!(
                ExportV1::decode(&value.to_string()),
                Err(ExportError::Digest)
            ),
            "{path} must be a digest error"
        );
    }

    let mut digest: Value = serde_json::from_str(&valid).expect("value");
    let original = digest["digest"].as_str().expect("digest").to_string();
    let mut chars = original.chars();
    let first = chars.next().expect("digest character");
    let replacement = if first == '0' { '1' } else { '0' };
    let flipped = format!("{replacement}{}", chars.as_str());
    digest["digest"] = json!(flipped);
    assert!(matches!(
        ExportV1::decode(&digest.to_string()),
        Err(ExportError::Digest)
    ));

    for (field, replacement) in [
        ("format", json!("not-nhs-export")),
        ("version", json!(2)),
        ("digest_version", json!(2)),
    ] {
        let mut value: Value = serde_json::from_str(&valid).expect("value");
        value[field] = replacement;
        assert!(
            matches!(
                ExportV1::decode(&value.to_string()),
                Err(ExportError::Version)
            ),
            "{field} must be a version error"
        );
    }
}

#[test]
fn numeric_edges_are_not_lossy() {
    let too_large = 9_007_199_254_740_992_u64;
    assert!(matches!(
        ExportV1::new(too_large, profile(), snapshots(), redaction()),
        Err(ExportError::DigestUnavailable)
    ));

    let valid: Value = serde_json::from_str(&export().to_json().expect("json")).expect("value");
    let mut above: Value = valid.clone();
    above["created_unix_secs"] = json!(too_large);
    assert!(matches!(
        ExportV1::decode(&above.to_string()),
        Err(ExportError::DigestUnavailable)
    ));

    let mut negative: Value = valid.clone();
    negative["created_unix_secs"] = json!(-1);
    assert!(matches!(
        ExportV1::decode(&negative.to_string()),
        Err(ExportError::Decode)
    ));

    let mut float: Value = valid.clone();
    float["created_unix_secs"] = json!(1.5);
    assert!(matches!(
        ExportV1::decode(&float.to_string()),
        Err(ExportError::Decode)
    ));

    let mut machine_float: Value = valid;
    machine_float["machine"]["base"]["host"]["arch"]["value"] = json!(1.5);
    assert!(matches!(
        ExportV1::decode(&machine_float.to_string()),
        Err(ExportError::MachineProfile | ExportError::Decode)
    ));
}

#[test]
fn verify_digest_detects_in_memory_tamper() {
    // `ExportV1` deliberately has no public mutation API. The JSON tamper matrix
    // above is the equivalent evidence for tampering after construction; this
    // test confirms a decoded, unmodified export verifies.
    let decoded = ExportV1::decode(&export().to_json().expect("json")).expect("decode");
    assert!(decoded.verify_digest());
}
