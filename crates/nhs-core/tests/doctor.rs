//! M9 core acceptance tests: read-only inventory, structured parsers and
//! explicit degradation. No real diagnostic tool is needed.

#![allow(
    clippy::pedantic,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nhs_core::discovery::Layout;
use nhs_core::doctor::{
    root_for_layout, run, DoctorLimits, DoctorRoot, DoctorState, FileCheckState, Severity,
    ToolAvailability, ToolId, ToolRunState,
};
use nhs_core::env::EnvView;
use nhs_core::proc::{CancelToken, CommandSpec, Outcome, Program, RealRunner, Runner, Stream};
use nhs_core::{MemFs, RealFs};

struct FakeRunner {
    calls: Mutex<Vec<CommandSpec>>,
    outcomes: Mutex<VecDeque<Outcome>>,
}

impl FakeRunner {
    fn new(outcomes: Vec<Outcome>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outcomes: Mutex::new(outcomes.into()),
        }
    }

    fn calls(&self) -> Vec<CommandSpec> {
        self.calls.lock().expect("calls").clone()
    }
}

impl Runner for FakeRunner {
    fn run(
        &self,
        spec: &CommandSpec,
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(Stream, &str),
    ) -> Result<Outcome, nhs_core::proc::RunError> {
        self.calls.lock().expect("calls").push(spec.clone());
        Ok(self
            .outcomes
            .lock()
            .expect("outcomes")
            .pop_front()
            .expect("scripted outcome"))
    }
}

fn status(code: i32) -> std::process::ExitStatus {
    std::process::ExitStatus::from_raw(code << 8)
}

fn outcome(code: i32, stdout: &str) -> Outcome {
    Outcome {
        status: status(code),
        cancelled: false,
        timed_out: false,
        stdout: stdout.to_string(),
        stderr: String::new(),
        truncated: false,
    }
}

fn env_for(path: &Path) -> EnvView {
    EnvView {
        home: PathBuf::from("/home/tester"),
        user: Some("tester".to_string()),
        path_entries: vec![path.to_path_buf()],
        xdg_config_home: None,
        xdg_state_home: None,
        store_root: PathBuf::from("/nix/store"),
    }
}

fn tool_dir(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tool dir");
    for name in names {
        let path = dir.path().join(name);
        fs::write(&path, "#!/bin/sh\nexit 0\n").expect("write tool");
        let mut permissions = fs::metadata(&path).expect("stat").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
    }
    dir
}

fn tree() -> MemFs {
    MemFs::new()
        .with_file(
            "/home/tester/.config/home-manager/home.nix",
            "{\n  x = 1;\n}\n",
        )
        .with_file(
            "/home/tester/.config/home-manager/modules/a.nix",
            "{ y = 2; }\n",
        )
}

fn limits() -> DoctorLimits {
    DoctorLimits::default()
}

fn one_file() -> MemFs {
    MemFs::new().with_file(
        "/home/tester/.config/home-manager/home.nix",
        "{\n  x = 1;\n}\n",
    )
}

#[test]
fn doctor_root_boundary_is_only_user_configuration_roots() {
    let classic = Layout::ClassicHome {
        main_file: "/home/tester/.config/home-manager/home.nix".into(),
    };
    assert!(
        matches!(root_for_layout(&classic), DoctorRoot::User(path) if path == Path::new("/home/tester/.config/home-manager"))
    );
    let flake = Layout::FlakeHome {
        root: "/home/tester/flake".into(),
        main_file: "/home/tester/flake/flake.nix".into(),
        attr: "tester".into(),
    };
    assert!(
        matches!(root_for_layout(&flake), DoctorRoot::User(path) if path == Path::new("/home/tester/flake"))
    );
    let system = Layout::FlakeNixos {
        root: "/etc/nixos".into(),
        main_file: "/etc/nixos/flake.nix".into(),
        host: "box".into(),
        user: "tester".into(),
    };
    assert_eq!(root_for_layout(&system), DoctorRoot::SystemRootNotSupported);
    assert_eq!(
        root_for_layout(&Layout::ProfileOnly {
            profile_dir: "/home/tester/.local/state/nix/profiles".into(),
            generations: Vec::new()
        }),
        DoctorRoot::NoConfigRoot
    );
}

#[test]
fn doctor_exact_argv_and_stdin_are_bounded_and_statix_stdin_is_remapped() {
    let tools = tool_dir(&["nixfmt", "statix", "deadnix"]);
    let env = env_for(tools.path());
    let file = "/home/tester/.config/home-manager/home.nix";
    let runner = FakeRunner::new(vec![
        outcome(0, "{\n  x = 1;\n}\n"),
        outcome(1, "<stdin>>2:3:W:W04:use inherit\n"),
        outcome(
            0,
            &format!(
                r#"{{"file":"{file}","results":[{{"message":"unused","line":2,"column":3,"endColumn":8}}]}}"#
            ),
        ),
    ]);
    let report = run(
        &one_file(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let calls = runner.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].program, Program::Nixfmt);
    assert!(calls[0].argv().is_empty());
    assert_eq!(
        calls[0].stdin.as_deref(),
        Some(b"{\n  x = 1;\n}\n".as_slice())
    );
    assert_eq!(calls[1].program, Program::Statix);
    assert_eq!(
        calls[1].argv(),
        vec![
            OsString::from("check"),
            OsString::from("--stdin"),
            OsString::from("--config"),
            OsString::from("/home/tester/.config/home-manager"),
            OsString::from("--format"),
            OsString::from("errfmt"),
        ]
    );
    assert!(calls[1].stdin.is_some());
    assert_eq!(calls[2].program, Program::Deadnix);
    assert_eq!(
        calls[2].argv(),
        vec![
            OsString::from("--output-format"),
            OsString::from("json"),
            OsString::from(file)
        ]
    );
    assert!(calls[2].stdin.is_none());

    assert!(report
        .diagnostics
        .iter()
        .any(|diag| diag.tool == ToolId::Statix
            && diag.file == Path::new(file)
            && diag.line == Some(2)
            && diag.code == "W04"));
    assert!(report
        .diagnostics
        .iter()
        .any(|diag| diag.tool == ToolId::Deadnix
            && diag.file == Path::new(file)
            && diag.end_column == Some(8)));
    assert!(report
        .previews
        .iter()
        .any(|preview| preview.file == Path::new(file)));
    assert!(!report
        .diagnostics
        .iter()
        .any(|diag| diag.file == Path::new("<stdin>")));
    assert_eq!(report.state, DoctorState::Complete);
}

#[test]
fn doctor_all_tools_absent_is_complete_with_no_diagnostics_or_processes() {
    let tools = tool_dir(&[]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(Vec::new());
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert!(report.all_runnable_absent());
    assert_eq!(report.state, DoctorState::Complete);
    assert!(report.diagnostics.is_empty());
    assert!(runner.calls().is_empty());
    assert!(report
        .tools
        .iter()
        .filter(|tool| tool.id.is_runnable())
        .all(|tool| matches!(tool.availability, ToolAvailability::Absent)));
}

#[test]
fn doctor_some_tools_absent_makes_the_run_partial_but_keeps_available_results() {
    let tools = tool_dir(&["statix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![
        outcome(1, "<stdin>>1:1:W:W04:clean this\n"),
        outcome(1, "<stdin>>1:1:W:W04:clean this\n"),
    ]);
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(!report.diagnostics.is_empty());
    assert_eq!(runner.calls().len(), 2);
}

#[test]
fn doctor_deadnix_json_absent_is_an_explicit_tool_error_not_zero_findings() {
    let tools = tool_dir(&["deadnix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![outcome(101, "")]);
    let report = run(
        &one_file(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let deadnix = report
        .tools
        .iter()
        .find(|tool| tool.id == ToolId::Deadnix)
        .expect("deadnix row");
    assert!(matches!(
        deadnix.run,
        ToolRunState::UnsupportedOutput { .. }
    ));
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.state, DoctorState::Partial);
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "unsupported_output"));
}

#[test]
fn doctor_bad_statix_output_is_a_tool_error_not_a_clean_result() {
    let tools = tool_dir(&["statix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![
        outcome(1, "this is not statix output\n"),
        outcome(1, "this is not statix output\n"),
    ]);
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let statix = report
        .tools
        .iter()
        .find(|tool| tool.id == ToolId::Statix)
        .expect("statix row");
    assert!(matches!(statix.run, ToolRunState::ToolError { ref code, .. } if code == "bad_output"));
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.state, DoctorState::Partial);
}

#[test]
fn doctor_deadnix_message_only_result_has_no_invented_location() {
    let tools = tool_dir(&["deadnix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![
        outcome(
            0,
            r#"{"file":"/home/tester/.config/home-manager/home.nix","results":[{"message":"could not read"}]}"#,
        ),
        outcome(
            0,
            r#"{"file":"/home/tester/.config/home-manager/modules/a.nix","results":[]}"#,
        ),
    ]);
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|diag| diag.tool == ToolId::Deadnix)
        .expect("diagnostic");
    assert_eq!(diagnostic.line, None);
    assert_eq!(diagnostic.column, None);
    assert_eq!(diagnostic.code, "deadnix_file_error");
    assert_eq!(diagnostic.severity, Severity::Error);
}

#[test]
fn doctor_timeout_and_truncation_are_explicit_partial_states() {
    let tools = tool_dir(&["nixfmt"]);
    let env = env_for(tools.path());
    let mut timed_out = outcome(0, "");
    timed_out.timed_out = true;
    let report = run(
        &one_file(),
        &env,
        &FakeRunner::new(vec![timed_out]),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(report
        .tools
        .iter()
        .any(|tool| tool.id == ToolId::Nixfmt && matches!(tool.run, ToolRunState::TimedOut)));

    let mut truncated = outcome(0, "partial");
    truncated.truncated = true;
    let report = run(
        &one_file(),
        &env,
        &FakeRunner::new(vec![truncated]),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "output_truncated"));
}

#[test]
fn doctor_cancel_before_a_tool_runs_no_process_and_marks_files_skipped() {
    let tools = tool_dir(&["nixfmt", "statix", "deadnix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(Vec::new());
    let cancel = CancelToken::new();
    cancel.cancel();
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &cancel,
    );
    assert_eq!(report.state, DoctorState::Cancelled);
    assert!(runner.calls().is_empty());
    assert!(report.files.iter().all(
        |file| matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "cancelled")
    ));
}

#[test]
fn doctor_budget_exhaustion_marks_remaining_files_skipped_and_partial() {
    let tools = tool_dir(&["nixfmt", "statix", "deadnix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(Vec::new());
    let mut limits = limits();
    limits.total_budget_ms = 0;
    let report = run(
        &tree(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits,
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(runner.calls().is_empty());
    assert!(report.files.iter().all(|file| matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "budget_exhausted")));
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "budget_exhausted"));
}

#[test]
fn doctor_file_and_total_limits_skip_with_stable_reasons() {
    let tools = tool_dir(&[]);
    let env = env_for(tools.path());
    let mut limits = limits();
    limits.max_files = 1;
    let report = run(
        &tree(),
        &env,
        &FakeRunner::new(Vec::new()),
        Path::new("/home/tester/.config/home-manager"),
        &limits,
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(
        report.files.len() <= 1,
        "the report must be bounded by max_files"
    );
    assert_eq!(
        report
            .unknowns
            .iter()
            .filter(|unknown| unknown.code == "file_limit")
            .count(),
        1,
        "the unscanned tail is one aggregate fact, not one entry per file"
    );
}

#[test]
fn doctor_inventory_is_bounded_at_max_files_plus_five_candidates() {
    let mut fs = MemFs::new();
    for index in 0..133 {
        fs = fs.with_file(
            format!("/home/tester/.config/home-manager/file-{index:03}.nix"),
            "{ }",
        );
    }
    let tools = tool_dir(&[]);
    let env = env_for(tools.path());
    let report = run(
        &fs,
        &env,
        &FakeRunner::new(Vec::new()),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Partial);
    assert!(
        report.files.len() <= 128,
        "133 candidates must not produce 133+ reports (got {})",
        report.files.len()
    );
    assert_eq!(
        report
            .unknowns
            .iter()
            .filter(|unknown| unknown.code == "file_limit")
            .count(),
        1
    );
}

#[test]
fn doctor_symlink_outside_the_root_is_skipped_without_reading_it() {
    let fs = MemFs::new()
        .with_file("/home/tester/.config/home-manager/home.nix", "{ }")
        .with_file("/etc/passwd.nix", "secret")
        .with_symlink(
            "/home/tester/.config/home-manager/outside.nix",
            "/etc/passwd.nix",
        );
    let tools = tool_dir(&["nixfmt"]);
    let env = env_for(tools.path());
    let report = run(
        &fs,
        &env,
        &FakeRunner::new(vec![outcome(0, "{ }")]),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert!(report.files.iter().any(|file| file.path.ends_with("outside.nix")
        && matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "symlink_outside")));
    assert_eq!(report.state, DoctorState::Partial);
}

#[test]
fn doctor_symlink_directories_are_reported_not_silently_dropped() {
    let outside = MemFs::new()
        .with_file("/home/tester/.config/home-manager/home.nix", "{ }")
        .with_file("/outside/target/only.nix", "{ }")
        .with_symlink(
            "/home/tester/.config/home-manager/outside-dir",
            "/outside/target",
        );
    let tools = tool_dir(&[]);
    let env = env_for(tools.path());
    let report = run(
        &outside,
        &env,
        &FakeRunner::new(Vec::new()),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert!(report.files.iter().any(|file| file.path.ends_with("outside-dir")
        && matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "symlink_outside")));
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "symlink_outside"));
    assert!(!report
        .files
        .iter()
        .any(|file| file.path.ends_with("only.nix")));

    let inside = MemFs::new()
        .with_file("/home/tester/.config/home-manager/home.nix", "{ }")
        .with_file("/home/tester/.config/home-manager/real/only.nix", "{ }")
        .with_symlink(
            "/home/tester/.config/home-manager/inside-dir",
            "/home/tester/.config/home-manager/real",
        );
    let report = run(
        &inside,
        &env,
        &FakeRunner::new(Vec::new()),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert!(report.files.iter().any(|file| file.path.ends_with("inside-dir")
        && matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "symlink_dir_skipped")));
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "symlink_dir_skipped"));
    assert!(
        report
            .files
            .iter()
            .any(|file| file.path.ends_with("real/only.nix")),
        "the target is reachable by its real path, but not via the skipped link"
    );
    assert!(!report
        .files
        .iter()
        .any(|file| file.path.ends_with("inside-dir/only.nix")));
}

#[test]
fn doctor_canonicalizes_the_user_root_for_cwd_and_statix_config() {
    let fs = MemFs::new()
        .with_file("/home/tester/real/home.nix", "{ }")
        .with_symlink("/home/tester/link", "/home/tester/real");
    let tools = tool_dir(&["statix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![outcome(1, "<stdin>>1:1:W:W04:x\n")]);
    let report = run(
        &fs,
        &env,
        &runner,
        Path::new("/home/tester/link"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.root, Path::new("/home/tester/real"));
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].cwd, Path::new("/home/tester/real"));
    assert_eq!(
        calls[0].argv(),
        vec![
            OsString::from("check"),
            OsString::from("--stdin"),
            OsString::from("--config"),
            OsString::from("/home/tester/real"),
            OsString::from("--format"),
            OsString::from("errfmt"),
        ]
    );
}

#[test]
fn doctor_statix_severity_is_mapped_and_unknown_severity_is_bad_output() {
    let tools = tool_dir(&["statix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(vec![
        outcome(1, "<stdin>>1:1:X:W04:nope\n"),
        outcome(1, "<stdin>>1:1:W:W04:nope\n"),
    ]);
    let report = run(
        &one_file(),
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let statix = report
        .tools
        .iter()
        .find(|tool| tool.id == ToolId::Statix)
        .expect("statix");
    assert!(matches!(statix.run, ToolRunState::ToolError { ref code, .. } if code == "bad_output"));
    assert!(report.diagnostics.is_empty());

    let tools2 = tool_dir(&["statix"]);
    let env2 = env_for(tools2.path());
    let runner2 = FakeRunner::new(vec![
        outcome(1, "<stdin>>1:1:E:E01:error\n"),
        outcome(1, "<stdin>>1:1:E:E01:error\n"),
    ]);
    let report2 = run(
        &tree(),
        &env2,
        &runner2,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert!(report2
        .diagnostics
        .iter()
        .any(|diag| diag.severity == Severity::Error));
}

#[test]
fn doctor_unreadable_root_is_failed_and_never_a_clean_result() {
    let tools = tool_dir(&["nixfmt"]);
    let env = env_for(tools.path());
    let report = run(
        &MemFs::new(),
        &env,
        &FakeRunner::new(Vec::new()),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    assert_eq!(report.state, DoctorState::Failed);
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "file_unreadable"));
}

#[test]
fn doctor_nixfmt_failure_is_format_error_without_a_preview() {
    let tools = tool_dir(&["nixfmt"]);
    let env = env_for(tools.path());
    let report = run(
        &one_file(),
        &env,
        &FakeRunner::new(vec![outcome(1, "not formatted")]),
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &CancelToken::new(),
    );
    let nixfmt = report
        .tools
        .iter()
        .find(|tool| tool.id == ToolId::Nixfmt)
        .expect("nixfmt row");
    assert!(matches!(
        nixfmt.run,
        ToolRunState::ToolError { ref code, .. } if code == "format_error"
    ));
    assert!(report.previews.is_empty());
    assert_eq!(report.state, DoctorState::Partial);
}

#[test]
fn doctor_never_asks_a_tool_to_write_or_format_a_path() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("config");
    fs::create_dir_all(&root).expect("root");
    let home = root.join("home.nix");
    let original = "{\n  x = 1;\n}\n";
    fs::write(&home, original).expect("home.nix");
    let sentinel = dir.path().join("WRITTEN");
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let write_script = |name: &str, body: &str| {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -u\n{body}\n")).expect("script");
        let mut permissions = fs::metadata(&path).expect("stat").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
    };
    write_script(
        "nixfmt",
        &format!(
            "if [ \"$#\" -ne 0 ]; then touch '{}'; exit 99; fi\ncat",
            sentinel.display()
        ),
    );
    write_script(
        "statix",
        &format!(
            "for arg in \"$@\"; do case \"$arg\" in fix|--edit|-e) touch '{}'; exit 99;; esac; done\ncat >/dev/null\nprintf '<stdin>>1:1:W:W04:test\\n'\nexit 1",
            sentinel.display()
        ),
    );
    write_script(
        "deadnix",
        &format!(
            "for arg in \"$@\"; do case \"$arg\" in fix|--edit|-e) touch '{}'; exit 99;; esac; done\nexit 0",
            sentinel.display()
        ),
    );
    let env = env_for(&bin);
    let runner = RealRunner::new(&env);
    let report = run(
        &RealFs,
        &env,
        &runner,
        &root,
        &limits(),
        &CancelToken::new(),
    );
    assert!(!sentinel.exists(), "a tool was asked to write");
    assert_eq!(
        fs::read_to_string(&home).expect("home.nix intact"),
        original
    );
    assert!(report.diagnostics.iter().any(|diag| diag.code == "W04"));
}

#[test]
fn doctor_cancel_wins_over_inventory_limit_skip() {
    let mut fs = MemFs::new();
    for index in 0..133 {
        fs = fs.with_file(
            format!("/home/tester/.config/home-manager/file-{index:03}.nix"),
            "{ }",
        );
    }
    let tools = tool_dir(&["nixfmt", "statix", "deadnix"]);
    let env = env_for(tools.path());
    let runner = FakeRunner::new(Vec::new());
    let cancel = CancelToken::new();
    cancel.cancel();
    let report = run(
        &fs,
        &env,
        &runner,
        Path::new("/home/tester/.config/home-manager"),
        &limits(),
        &cancel,
    );
    assert_eq!(report.state, DoctorState::Cancelled);
    assert!(
        runner.calls().is_empty(),
        "a cancelled run must not spawn a tool"
    );
    assert!(report
        .unknowns
        .iter()
        .any(|unknown| unknown.code == "file_limit"));
    assert!(
        report.files.iter().all(|file| matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "cancelled")),
        "unrun files must be marked cancelled, not budget_exhausted"
    );
    assert!(!report.files.iter().any(|file| matches!(file.state, FileCheckState::Skipped { ref code, .. } if code == "budget_exhausted")));
}
