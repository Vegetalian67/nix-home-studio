//! CLI acceptance test: `nhs discover --json` against a temporary
//! `ProfileOnly` fixture (D5 primary acceptance target).

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use nhs_core::export::{ExportV1, SnapshotStatus};
use nhs_core::profile::{Fact, ProfileUnknownCode};
use tempfile::TempDir;

struct Fixture {
    home: PathBuf,
    config: PathBuf,
    state: PathBuf,
    store: PathBuf,
    /// Kept alive so the fixture tree outlives the test body.
    #[allow(dead_code)]
    dir: TempDir,
}

fn build_profile_only_fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("create fixture dir");
    let home = dir.path().join("home");
    let config = home.join(".config");
    let state = home.join(".local").join("state");
    let profiles = state.join("nix").join("profiles");
    fs::create_dir_all(&profiles).expect("create profiles dir");

    let store = dir.path().join("store");
    fs::create_dir_all(&store).expect("create store dir");
    for index in 1..=3 {
        let generation = store.join(format!("hm-gen{index}-home-manager-generation"));
        // Real generations hold `activate` and a `bin/home-manager-generation`
        // symlink, never the `home-manager` command itself.
        fs::create_dir_all(generation.join("bin")).expect("create generation bin");
        fs::write(generation.join("activate"), "#!/bin/sh\n").expect("write activate");
        symlink(
            generation.join("activate"),
            generation.join("bin").join("home-manager-generation"),
        )
        .expect("link generation activate");
    }
    // The command lives in its own store derivation, as on the audit host.
    let hm_store = store.join("86nwi02p-home-manager-0-unstable-2026-08-06");
    fs::create_dir_all(hm_store.join("bin")).expect("create hm store bin");
    fs::write(hm_store.join("bin").join("home-manager"), "#!/bin/sh\n")
        .expect("write home-manager");

    symlink(
        store.join("hm-gen3-home-manager-generation"),
        profiles.join("home-manager"),
    )
    .expect("link current generation");
    for index in 1..=3 {
        symlink(
            store.join(format!("hm-gen{index}-home-manager-generation")),
            profiles.join(format!("home-manager-{index}-link")),
        )
        .expect("link generation");
    }

    Fixture {
        home,
        config,
        store,
        state,
        dir,
    }
}

fn run_discover(fixture: &Fixture) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nhs"))
        .args(["discover", "--json", "--home"])
        .arg(&fixture.home)
        .arg("--config-home")
        .arg(&fixture.config)
        .env("HOME", &fixture.home)
        .env("XDG_CONFIG_HOME", &fixture.config)
        .env("XDG_STATE_HOME", &fixture.state)
        .env("PATH", "/usr/bin")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .expect("run nhs");

    assert!(
        output.status.success(),
        "nhs discover failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

#[test]
fn discover_json_reports_profile_only_and_why_no_config_was_found() {
    let fixture = build_profile_only_fixture();
    let value = run_discover(&fixture);

    assert_eq!(value["schema"].as_u64(), Some(1));
    assert_eq!(value["layout"]["kind"], "profile-only");
    assert_eq!(value["main_file"], serde_json::Value::Null);
    assert_eq!(
        value["layout"]["profile_dir"].as_str(),
        Some(
            Path::new(&fixture.state)
                .join("nix")
                .join("profiles")
                .to_str()
                .unwrap()
        )
    );

    let generations = value["generations"].as_array().expect("generations array");
    assert_eq!(generations.len(), 3);

    let attempts = value["discovery_attempts"]
        .as_array()
        .expect("attempts array");
    let flake_attempt = attempts
        .iter()
        .find(|attempt| attempt["step"] == "config_home_flake")
        .expect("flake attempt recorded");
    assert_eq!(flake_attempt["accepted"], false);
    assert_eq!(flake_attempt["outcome"], "not present");

    assert_eq!(value["toolchain"]["home_manager"]["kind"], "from-store");
    let strategies: Vec<&str> = value["toolchain"]["attempts"]
        .as_array()
        .expect("toolchain attempts")
        .iter()
        .filter_map(|attempt| attempt["strategy"].as_str())
        .collect();
    for expected in [
        "path_binary",
        "generation_or_store",
        "profile_element",
        "nix_run",
        "absent",
    ] {
        assert!(
            strategies.contains(&expected),
            "toolchain attempts must name {expected}: {strategies:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// `--home` / `--config-home` precedence (documented in the module doc).
// ---------------------------------------------------------------------------

/// `--home` alone moves the derived config and state dirs.
#[test]
fn home_flag_moves_derived_config_and_state_dirs() {
    let fixture = build_profile_only_fixture();
    // No XDG_* exported: config and state are derived from the requested home.
    let value = Command::new(env!("CARGO_BIN_EXE_nhs"))
        .args(["discover", "--json", "--home"])
        .arg(&fixture.home)
        .env_clear()
        .env("HOME", "/nonexistent/should/be/overridden")
        .env("PATH", "/usr/bin")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .map(|output| {
            assert!(
                output.status.success(),
                "nhs discover failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("valid JSON")
        })
        .expect("run nhs");

    assert_eq!(value["layout"]["kind"], "profile-only");
    assert_eq!(
        value["layout"]["profile_dir"].as_str(),
        Some(
            Path::new(&fixture.state)
                .join("nix")
                .join("profiles")
                .to_str()
                .expect("utf-8 path")
        ),
        "--home must drive the derived state directory"
    );
}

/// An exported `XDG_CONFIG_HOME` outranks `--home` for config discovery.
#[test]
fn xdg_config_home_outranks_the_home_flag() {
    let fixture = build_profile_only_fixture();
    let elsewhere = fixture.dir.path().join("elsewhere");

    let value = Command::new(env!("CARGO_BIN_EXE_nhs"))
        .args(["discover", "--json", "--home"])
        .arg(&fixture.home)
        .env_clear()
        .env("HOME", &fixture.home)
        .env("XDG_CONFIG_HOME", &elsewhere)
        .env("PATH", "/usr/bin")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .map(|output| {
            assert!(output.status.success());
            serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("valid JSON")
        })
        .expect("run nhs");

    let attempts = value["discovery_attempts"]
        .as_array()
        .expect("attempts array");
    let flake = attempts
        .iter()
        .find(|attempt| attempt["step"] == "config_home_flake")
        .expect("flake attempt recorded");
    assert_eq!(
        flake["path"].as_str(),
        Some(
            elsewhere
                .join("home-manager")
                .join("flake.nix")
                .to_str()
                .expect("utf-8 path")
        ),
        "XDG_CONFIG_HOME must win over --home"
    );
}

/// `--config-home` overrides both `XDG_CONFIG_HOME` and `--home`.
#[test]
fn config_home_flag_outranks_xdg_and_home() {
    let fixture = build_profile_only_fixture();
    let explicit = fixture.dir.path().join("explicit-config");

    let value = Command::new(env!("CARGO_BIN_EXE_nhs"))
        .args(["discover", "--json", "--home"])
        .arg(&fixture.home)
        .arg("--config-home")
        .arg(&explicit)
        .env_clear()
        .env("HOME", &fixture.home)
        .env("XDG_CONFIG_HOME", fixture.dir.path().join("ignored"))
        .env("PATH", "/usr/bin")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .map(|output| {
            assert!(output.status.success());
            serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("valid JSON")
        })
        .expect("run nhs");

    let attempts = value["discovery_attempts"]
        .as_array()
        .expect("attempts array");
    let flake = attempts
        .iter()
        .find(|attempt| attempt["step"] == "config_home_flake")
        .expect("flake attempt recorded");
    assert_eq!(
        flake["path"].as_str(),
        Some(
            explicit
                .join("home-manager")
                .join("flake.nix")
                .to_str()
                .expect("utf-8 path")
        ),
        "--config-home must win over both"
    );
}

// ---------------------------------------------------------------------------
// `nhs profile` (M11-P3A)
// ---------------------------------------------------------------------------

fn run_profile(fixture: &Fixture, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_nhs"))
        .arg("profile")
        .args(args)
        .arg("--home")
        .arg(&fixture.home)
        .arg("--config-home")
        .arg(&fixture.config)
        .env("HOME", &fixture.home)
        .env("XDG_CONFIG_HOME", &fixture.config)
        .env("XDG_STATE_HOME", &fixture.state)
        .env("PATH", "/nonexistent")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .expect("run nhs profile")
}

fn fixture_contents(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(path: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if let Ok(bytes) = fs::read(&path) {
                out.push((path, bytes));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort_by(|left, right| left.0.cmp(&right.0));
    out
}

fn fixture_tree(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    fn walk(path: &Path, out: &mut Vec<(PathBuf, Vec<u8>, SystemTime)>) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if let Ok(bytes) = fs::read(&path) {
                let modified = fs::metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .expect("fixture mtime");
                out.push((path, bytes, modified));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort_by(|left, right| left.0.cmp(&right.0));
    out
}

fn run_export(fixture: &Fixture, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_nhs"))
        .arg("export")
        .args(args)
        .arg("--home")
        .arg(&fixture.home)
        .arg("--config-home")
        .arg(&fixture.config)
        .env("HOME", &fixture.home)
        .env("XDG_CONFIG_HOME", &fixture.config)
        .env("XDG_STATE_HOME", &fixture.state)
        .env("PATH", "/nonexistent")
        .env("USER", "tester")
        .env("NHS_STORE_ROOT", &fixture.store)
        .output()
        .expect("run nhs export")
}

fn snapshot_dir(fixture: &Fixture) -> PathBuf {
    fixture.state.join("nix-home-studio").join("snapshots")
}

fn write_snapshot(fixture: &Fixture, id: &str, body: &str) {
    let dir = snapshot_dir(fixture);
    fs::create_dir_all(&dir).expect("create snapshot dir");
    fs::write(dir.join(format!("{id}.json")), body).expect("write snapshot");
}

#[test]
fn export_json_decodes_and_verifies_without_writing() {
    let fixture = build_profile_only_fixture();
    let before = fixture_tree(fixture.dir.path());
    let output = run_export(&fixture, &["--json"]);
    assert!(
        output.status.success(),
        "nhs export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let export =
        ExportV1::decode(std::str::from_utf8(&output.stdout).expect("UTF-8 export stdout"))
            .expect("strict export decode");
    assert!(export.verify_digest());
    assert_eq!(
        export.machine().base().host().user,
        Fact::Unknown {
            code: ProfileUnknownCode::SensitiveFieldCleared,
        }
    );
    assert_eq!(export.snapshots().status, SnapshotStatus::NoSnapshots);
    let after = fixture_tree(fixture.dir.path());
    assert_eq!(before, after, "export must not write or touch the fixture");
}

#[test]
fn export_collects_snapshots_and_drops_backups() {
    let fixture = build_profile_only_fixture();
    write_snapshot(
        &fixture,
        "snap-1",
        &format!(
            r#"{{
              "format_version": 1,
              "id": "snap-1",
              "created_unix_secs": 1700000000,
              "outcome": "applied",
              "changes": [{{
                "path": {},
                "kind": "create",
                "old_sha256": null,
                "new_sha256": "{}",
                "added_lines": 1,
                "removed_lines": 0
              }}],
              "backups": [{{
                "original": "/secret/original",
                "stored": "/secret/backup",
                "sha256": "{}",
                "existed": true
              }}]
            }}"#,
            serde_json::to_string(&fixture.config.join("home-manager/home.nix"))
                .expect("path json"),
            "b".repeat(64),
            "c".repeat(64)
        ),
    );
    let output = run_export(&fixture, &["--json"]);
    assert!(
        output.status.success(),
        "nhs export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::str::from_utf8(&output.stdout).expect("UTF-8 export stdout");
    let export = ExportV1::decode(text).expect("strict export decode");
    assert_eq!(export.snapshots().status, SnapshotStatus::Complete);
    assert_eq!(export.snapshots().records.len(), 1);
    let snapshots = serde_json::to_value(export.snapshots()).expect("snapshots json");
    assert!(snapshots.pointer("/records/0/backups").is_none());
    assert!(snapshots
        .pointer("/records/0/changes/0/resolved_from")
        .is_none());
    assert!(!text.contains("/secret/original"));
    assert!(!text.contains("/secret/backup"));
}

#[test]
fn export_damaged_snapshot_fails_without_partial_output() {
    let fixture = build_profile_only_fixture();
    write_snapshot(&fixture, "bad", "{ not json");
    let output = run_export(&fixture, &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "no partial JSON may be printed");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("snapshot"),
        "stderr must name the snapshot failure"
    );
}

#[test]
fn export_restore_is_refused_and_reads_nothing() {
    let output = Command::new(env!("CARGO_BIN_EXE_nhs"))
        .args([
            "export",
            "--restore",
            "--home",
            "/nonexistent/nhs-m12-e-home",
            "--config-home",
            "/nonexistent/nhs-m12-e-config",
        ])
        .env("HOME", "/nonexistent/nhs-m12-e-home")
        .env("XDG_CONFIG_HOME", "/nonexistent/nhs-m12-e-config")
        .env("XDG_STATE_HOME", "/nonexistent/nhs-m12-e-state")
        .env("PATH", "/nonexistent")
        .output()
        .expect("run nhs export --restore");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("separate safety review"),
        "restore refusal must name the safety review"
    );
}

#[test]
fn export_unknown_argument_is_usage_failure() {
    let fixture = build_profile_only_fixture();
    let output = run_export(&fixture, &["--not-an-export-option"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn profile_json_is_a_valid_machine_profile_and_does_not_write_fixture() {
    let fixture = build_profile_only_fixture();
    let before = fixture_contents(fixture.dir.path());
    let output = run_profile(&fixture, &["--json"]);
    assert!(
        output.status.success(),
        "nhs profile failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let profile = nhs_core::profile::MachineProfileV1::decode(
        std::str::from_utf8(&output.stdout).expect("UTF-8 stdout"),
    )
    .expect("strict profile decode");
    assert_eq!(
        profile.format(),
        nhs_core::profile::MachineProfileFormat::NhsMachineProfile
    );
    assert_eq!(profile.version(), 1);
    let after = fixture_contents(fixture.dir.path());
    assert_eq!(before, after, "profile must not write the fixture");
}

#[test]
fn profile_human_output_is_a_summary_not_raw_json() {
    let fixture = build_profile_only_fixture();
    let output = run_profile(&fixture, &[]);
    assert!(
        output.status.success(),
        "nhs profile failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("format: nhs-machine-profile"));
    assert!(stdout.contains("arch:"));
    assert!(stdout.contains("digest:"));
    assert!(!stdout.contains("\"format\":\"nhs-machine-profile\""));
}

#[test]
fn profile_unknown_argument_is_usage_failure() {
    let fixture = build_profile_only_fixture();
    let output = run_profile(&fixture, &["--bogus"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected argument"));
}
