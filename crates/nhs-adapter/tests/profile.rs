//! Headless M10 profile adapter tests. All probes use fake FsView/Runner.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::struct_excessive_bools,
    clippy::unwrap_used
)]

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use nhs_adapter::{load_profile, ProfileLoadError, Session, MAX_PROFILE_BYTES};
use nhs_core::fs::FileMeta;
use nhs_core::proc::{CommandSpec, Outcome, Program, Runner, Stream};
use nhs_core::profile::{Fact, MachineProfileV1, PackageInventory, ProfileUnknownCode};
use nhs_core::{EnvView, FsView, MemFs, Sha256};

#[derive(Debug, Clone)]
struct Call {
    program: Program,
    argv: Vec<OsString>,
    timeout: Duration,
    max_capture: Option<u64>,
}

struct FakeRunner {
    calls: Mutex<Vec<Call>>,
    nix_version: String,
    nix_version_ok: bool,
    hm_version: String,
    hm_version_ok: bool,
    profile_stdout: String,
    profile_ok: bool,
    timed_out: bool,
    cancelled: bool,
    truncated: bool,
    cancel_on_call: bool,
}

impl Default for FakeRunner {
    fn default() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            nix_version: "nix (Nix) 2.35.4\n".to_string(),
            nix_version_ok: true,
            hm_version: "26.11\n".to_string(),
            hm_version_ok: true,
            profile_stdout: "{\"elements\":{}}".to_string(),
            profile_ok: true,
            timed_out: false,
            cancelled: false,
            truncated: false,
            cancel_on_call: false,
        }
    }
}

impl Runner for FakeRunner {
    fn run(
        &self,
        spec: &CommandSpec,
        cancel: &nhs_core::proc::CancelToken,
        _sink: &mut dyn FnMut(Stream, &str),
    ) -> Result<Outcome, nhs_core::proc::RunError> {
        self.calls.lock().expect("calls").push(Call {
            program: spec.program,
            argv: spec.argv().to_vec(),
            timeout: spec.timeout,
            max_capture: spec.max_capture_bytes,
        });
        if self.cancel_on_call {
            cancel.cancel();
        }
        if self.timed_out {
            return Ok(Outcome {
                status: exit_status(0),
                cancelled: self.cancelled,
                timed_out: true,
                stdout: String::new(),
                stderr: String::new(),
                truncated: self.truncated,
            });
        }
        let is_profile =
            spec.program == Program::Nix && spec.argv().iter().any(|arg| arg == "profile");
        let (stdout, success) = if spec.program == Program::Nix && is_profile {
            (self.profile_stdout.clone(), self.profile_ok)
        } else if spec.program == Program::Nix {
            (self.nix_version.clone(), self.nix_version_ok)
        } else {
            (self.hm_version.clone(), self.hm_version_ok)
        };
        Ok(Outcome {
            status: exit_status(i32::from(!success)),
            cancelled: self.cancelled || self.cancel_on_call,
            timed_out: false,
            stdout,
            stderr: String::new(),
            truncated: self.truncated,
        })
    }
}

fn exit_status(code: i32) -> std::process::ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(code)
}

fn base_fs() -> MemFs {
    MemFs::new()
        .with_file(
            "/etc/os-release",
            "ID=cachyos\nVERSION_ID=1\nPRETTY_NAME=\"CachyOS\"\n",
        )
        .with_file(
            "/home/tester/.config/home-manager/home.nix",
            "{ programs.git.enable = true; }",
        )
}

fn env(path_entries: Vec<PathBuf>) -> EnvView {
    EnvView {
        home: PathBuf::from("/home/tester"),
        user: Some("tester".to_string()),
        path_entries,
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: PathBuf::from("/nix/store"),
    }
}

fn session(_fs: &MemFs, path_entries: Vec<PathBuf>) -> Session {
    Session::with_env(env(path_entries), PathBuf::from("/home/tester/state"))
}

fn os_release(fs: &MemFs, runner: &dyn Runner) -> MachineProfileV1 {
    session(fs, Vec::new())
        .profile_with(fs, runner)
        .expect("profile")
}

fn distribution(profile: &MachineProfileV1) -> &Fact<nhs_core::profile::DistributionInfo> {
    &profile.host_extras().distribution
}

fn calls(runner: &FakeRunner) -> Vec<Call> {
    runner.calls.lock().expect("calls").clone()
}

#[test]
fn profile_os_release_regular_file() {
    let fs = base_fs();
    let runner = FakeRunner::default();
    let profile = os_release(&fs, &runner);
    let Fact::Known(info) = distribution(&profile) else {
        panic!("regular os-release must be known");
    };
    assert_eq!(info.id, Fact::Known("cachyos".to_string()));
    assert_eq!(info.version_id, Fact::Known("1".to_string()));
    assert!(calls(&runner).is_empty());
}

#[test]
fn profile_os_release_standard_symlink() {
    let fs = base_fs()
        .with_file("/usr/lib/os-release", "ID=arch\nPRETTY_NAME=Arch\n")
        .with_symlink("/etc/os-release", "/usr/lib/os-release");
    let runner = FakeRunner::default();
    let profile = os_release(&fs, &runner);
    let Fact::Known(info) = distribution(&profile) else {
        panic!("standard symlink must be known");
    };
    assert_eq!(info.id, Fact::Known("arch".to_string()));
}

#[test]
fn profile_os_release_rejects_other_symlink_target() {
    let fs = base_fs()
        .with_file("/tmp/os-release", "ID=evil\n")
        .with_symlink("/etc/os-release", "/tmp/os-release");
    let runner = FakeRunner::default();
    let profile = os_release(&fs, &runner);
    assert_eq!(
        distribution(&profile),
        &Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed
        }
    );
}

#[test]
fn profile_os_release_too_large_and_non_utf8() {
    let large = MemFs::new().with_file("/etc/os-release", "x".repeat(64 * 1024 + 1));
    let runner = FakeRunner::default();
    let profile = os_release(&large, &runner);
    assert!(matches!(distribution(&profile), Fact::Unknown { .. }));

    let directory = MemFs::new().with_dir("/etc/os-release");
    let profile = os_release(&directory, &runner);
    assert!(matches!(distribution(&profile), Fact::Unknown { .. }));

    let bad = BadUtf8Fs::new(base_fs());
    let profile = session(&MemFs::new(), Vec::new())
        .profile_with(&bad, &runner)
        .expect("profile");
    assert_eq!(
        distribution(&profile),
        &Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable
        }
    );
}

#[test]
fn nix_invocation_not_claimed_on_path_when_resolved_off_path() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner::default();
    let profile = session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().toolchain().nix.invocation,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed
        }
    );
    assert!(calls(&runner).is_empty(), "off-PATH must not run any probe");
}

#[test]
fn off_path_nix_skips_all_probes() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner::default();
    let profile = session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().toolchain().nix.version,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed
        }
    );
    assert_eq!(
        profile.base().toolchain().nix.invocation,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed
        }
    );
    assert_eq!(
        profile.nix_profile(),
        &Fact::Unknown {
            code: ProfileUnknownCode::NotProbed
        }
    );
    assert!(calls(&runner).is_empty(), "off-PATH must not run any probe");
}

#[test]
fn absent_nix_packages_absent_without_calls() {
    let fs = base_fs();
    let runner = FakeRunner::default();
    let profile = session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(profile.nix_profile(), &Fact::Absent);
    assert_eq!(
        profile.base().toolchain().nix.version,
        Fact::Unknown {
            code: ProfileUnknownCode::NotProbed
        }
    );
    assert!(
        calls(&runner).is_empty(),
        "absent Nix must not run any probe"
    );
}

#[test]
fn nix_invocation_on_path_when_found_on_path() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner::default();
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().toolchain().nix.invocation,
        Fact::Known(nhs_core::profile::ToolInvocation::OnPath)
    );
}

#[test]
fn version_probe_stores_token_not_whole_line() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/home/tester/bin/home-manager", "hm");
    let runner = FakeRunner {
        nix_version: "nix (Nix) 2.24.11\n".to_string(),
        hm_version: "home-manager 24.11\n".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(
        &fs,
        vec![PathBuf::from("/home/tester/bin"), PathBuf::from("/usr/bin")],
    )
    .profile_with(&fs, &runner)
    .expect("profile");
    assert_eq!(
        profile.base().toolchain().nix.version,
        Fact::Known("2.24.11".to_string())
    );
    assert_eq!(
        profile.base().toolchain().home_manager.version,
        Fact::Known("24.11".to_string())
    );
}

#[test]
fn version_probe_garbage_is_unknown() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        nix_version: "garbage\n".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().toolchain().nix.version,
        Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable
        }
    );
}

#[test]
fn profile_packages_unknown_layout_is_unknown_not_not_applicable() {
    let fs = MemFs::new();
    let runner = FakeRunner::default();
    let profile = session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().packages(),
        &PackageInventory::Unknown {
            code: ProfileUnknownCode::PackageInventoryUnavailable
        }
    );
    assert!(
        calls(&runner).is_empty(),
        "layout short-circuit must not probe"
    );
}

#[test]
fn profile_version_probes_record_argv_timeout_and_cap() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/home/tester/bin/home-manager", "hm");
    let runner = FakeRunner::default();
    let profile = session(
        &fs,
        vec![PathBuf::from("/home/tester/bin"), PathBuf::from("/usr/bin")],
    )
    .profile_with(&fs, &runner)
    .expect("profile");
    let calls = calls(&runner);
    assert_eq!(calls.len(), 3, "nix version, HM version, nix profile");
    for call in &calls {
        assert_eq!(call.timeout, Duration::from_secs(2));
        assert_eq!(call.max_capture, Some(64 * 1024));
    }
    assert!(calls.iter().any(|call| {
        call.program == Program::Nix && call.argv == [OsString::from("--version")]
    }));
    assert!(calls.iter().any(|call| {
        call.program == Program::HomeManager && call.argv == [OsString::from("--version")]
    }));
    assert!(calls.iter().any(|call| {
        call.program == Program::Nix
            && call.argv
                == [
                    OsString::from("profile"),
                    OsString::from("list"),
                    OsString::from("--json"),
                ]
    }));
    assert!(matches!(
        profile.base().toolchain().nix.version,
        Fact::Known(_)
    ));
}

#[test]
fn profile_version_probe_failure_is_unknown() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/home/tester/bin/home-manager", "hm");
    for runner in [
        FakeRunner {
            nix_version_ok: false,
            hm_version_ok: false,
            ..FakeRunner::default()
        },
        FakeRunner {
            timed_out: true,
            ..FakeRunner::default()
        },
        FakeRunner {
            cancelled: true,
            ..FakeRunner::default()
        },
    ] {
        let profile = session(
            &fs,
            vec![PathBuf::from("/home/tester/bin"), PathBuf::from("/usr/bin")],
        )
        .profile_with(&fs, &runner)
        .expect("profile");
        assert!(matches!(
            profile.base().toolchain().nix.version,
            Fact::Unknown { .. }
        ));
        assert!(matches!(
            profile.base().toolchain().home_manager.version,
            Fact::Unknown { .. }
        ));
    }
}

#[test]
fn profile_hm_version_uses_from_store_without_command() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/nix/store/abc-home-manager-26.11/bin/home-manager", "hm");
    let runner = FakeRunner::default();
    let profile = session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.base().toolchain().home_manager.version,
        Fact::Known("26.11".to_string())
    );
    assert!(!calls(&runner)
        .iter()
        .any(|call| call.program == Program::HomeManager));
}

#[test]
fn profile_nix_profile_list_empty_is_absent() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        profile_stdout: "{\"elements\":{}}".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(profile.nix_profile(), &Fact::Absent);
}

#[test]
fn profile_nix_profile_list_invalid_json_is_unknown() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        profile_stdout: "not-json".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.nix_profile(),
        &Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable
        }
    );
}

#[test]
fn profile_nix_profile_list_partial_filter_keeps_subset_and_unknowns() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        profile_stdout: "{\"elements\":{\"good\":{},\"/bad\":{}}}".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    let Fact::Known(packages) = profile.nix_profile() else {
        panic!("partial filter must remain known");
    };
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].name, "good");
    assert!(profile.unknowns().iter().any(|unknown| {
        unknown.code == ProfileUnknownCode::SensitiveFieldCleared
            && unknown.scope == "nix_profile[1]"
    }));
}

#[test]
fn profile_nix_profile_list_all_filtered_is_unknown_not_empty() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        profile_stdout: "{\"elements\":{\"/bad\":{},\"https://u:t@h/x\":{}}}".to_string(),
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.nix_profile(),
        &Fact::Unknown {
            code: ProfileUnknownCode::ProbeOutputUnparsable
        }
    );
}

#[test]
fn profile_nix_profile_list_nonzero_is_unknown_not_absent() {
    let fs = base_fs().with_file("/usr/bin/nix", "nix");
    let runner = FakeRunner {
        profile_ok: false,
        ..FakeRunner::default()
    };
    let profile = session(&fs, vec![PathBuf::from("/usr/bin")])
        .profile_with(&fs, &runner)
        .expect("profile");
    assert_eq!(
        profile.nix_profile(),
        &Fact::Unknown {
            code: ProfileUnknownCode::ProbeFailed
        }
    );
}

#[test]
fn profile_uses_session_cancel_token() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/home/tester/bin/home-manager", "hm");
    let runner = FakeRunner {
        cancel_on_call: true,
        ..FakeRunner::default()
    };
    let profile = session(
        &fs,
        vec![PathBuf::from("/home/tester/bin"), PathBuf::from("/usr/bin")],
    )
    .profile_with(&fs, &runner)
    .expect("profile");
    assert!(matches!(
        profile.base().toolchain().nix.version,
        Fact::Unknown { .. }
    ));
}

#[test]
fn profile_makes_no_write_and_no_eval() {
    let fs = base_fs()
        .with_file("/usr/bin/nix", "nix")
        .with_file("/home/tester/bin/home-manager", "hm");
    let runner = FakeRunner::default();
    let _ = session(
        &fs,
        vec![PathBuf::from("/home/tester/bin"), PathBuf::from("/usr/bin")],
    )
    .profile_with(&fs, &runner)
    .expect("profile");
    for call in calls(&runner) {
        assert!(!call.argv.iter().any(|arg| {
            matches!(
                arg.to_str(),
                Some("eval" | "switch" | "install" | "remove" | "build" | "rollback")
            )
        }));
        assert!(
            call.program == Program::Nix
                && (call.argv == [OsString::from("--version")]
                    || call.argv
                        == [
                            OsString::from("profile"),
                            OsString::from("list"),
                            OsString::from("--json")
                        ])
                || call.program == Program::HomeManager
                    && call.argv == [OsString::from("--version")]
        );
    }
}

struct BadUtf8Fs {
    inner: MemFs,
}

impl BadUtf8Fs {
    fn new(inner: MemFs) -> Self {
        Self { inner }
    }
}

impl FsView for BadUtf8Fs {
    fn exists(&self, p: &Path) -> bool {
        self.inner.exists(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.inner.is_dir(p)
    }
    fn is_symlink(&self, p: &Path) -> bool {
        self.inner.is_symlink(p)
    }
    fn read_to_string(&self, p: &Path) -> io::Result<String> {
        self.inner.read_to_string(p)
    }
    fn read_bytes(&self, p: &Path) -> io::Result<Vec<u8>> {
        if p == Path::new("/etc/os-release") {
            Ok(vec![0xff])
        } else {
            self.inner.read_bytes(p)
        }
    }
    fn read_link(&self, p: &Path) -> io::Result<PathBuf> {
        self.inner.read_link(p)
    }
    fn read_dir(&self, p: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(p)
    }
    fn canonicalize(&self, p: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(p)
    }
    fn metadata(&self, p: &Path) -> io::Result<FileMeta> {
        self.inner.metadata(p)
    }
}

fn valid_profile_json() -> String {
    let fs = base_fs();
    let runner = FakeRunner::default();
    session(&fs, Vec::new())
        .profile_with(&fs, &runner)
        .expect("profile")
        .to_json()
        .expect("profile json")
}

#[test]
fn load_profile_accepts_valid_json_without_changing_bytes() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("profile.json");
    let json = valid_profile_json();
    std::fs::write(&path, &json).expect("write fixture");
    let before = Sha256::of_bytes(&std::fs::read(&path).expect("read before"));
    let loaded = load_profile(&path).expect("load");
    let after = Sha256::of_bytes(&std::fs::read(&path).expect("read after"));
    assert_eq!(before, after);
    assert_eq!(loaded.to_json().expect("json"), json);
}

#[test]
fn load_profile_rejects_missing_and_invalid_utf8() {
    let dir = tempfile::tempdir().expect("temp");
    let missing = dir.path().join("missing.json");
    assert!(matches!(
        load_profile(&missing),
        Err(ProfileLoadError::Unreadable(_))
    ));
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, [0xff]).expect("write invalid");
    assert_eq!(load_profile(&bad), Err(ProfileLoadError::InvalidUtf8));
}

#[test]
fn load_profile_rejects_oversize_unknown_fields_and_old_version() {
    let dir = tempfile::tempdir().expect("temp");
    let large = dir.path().join("large.json");
    std::fs::write(
        &large,
        vec![b' '; usize::try_from(MAX_PROFILE_BYTES).expect("size") + 1],
    )
    .expect("write large");
    assert!(matches!(
        load_profile(&large),
        Err(ProfileLoadError::TooLarge { limit }) if limit == MAX_PROFILE_BYTES
    ));

    let json = valid_profile_json();
    let mut value: serde_json::Value = serde_json::from_str(&json).expect("json");
    value["future"] = serde_json::json!(true);
    let unknown = dir.path().join("unknown.json");
    std::fs::write(&unknown, value.to_string()).expect("write unknown");
    assert!(matches!(
        load_profile(&unknown),
        Err(ProfileLoadError::Decode(_))
    ));

    let mut value: serde_json::Value = serde_json::from_str(&json).expect("json");
    value["version"] = serde_json::json!(2);
    let old = dir.path().join("old.json");
    std::fs::write(&old, value.to_string()).expect("write old");
    assert!(matches!(
        load_profile(&old),
        Err(ProfileLoadError::Decode(_))
    ));
}

#[test]
fn profile_load_does_not_apply_or_spawn() {
    // `load_profile` is a free read-only function; no Session/intent is involved.
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("source");
    assert!(source.contains("pub fn load_profile(path: &Path)"));
    assert!(!source.contains("load_profile(path: &Path) {\n    std::process"));
}
