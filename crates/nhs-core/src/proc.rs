//! Running the two programs this application is allowed to run.
//!
//! This is the **only** module in the crate that creates a child process, and the
//! set of programs is a closed enum rather than a string: a caller cannot name a
//! system rebuild tool, a privilege-escalation helper or a shell, because no
//! value of [`Program`] describes them. That is the primary guard; the source
//! scan in `tests/safety.rs` is a backstop.
//!
//! Two properties matter more than features here:
//!
//! * **nothing is interpreted.** Arguments are passed as separate `OsString`s,
//!   never joined into a shell string, so a package name cannot become a command.
//! * **a run can always be stopped.** The child is placed in its own process
//!   group, and cancellation or a timeout signals the whole group — a `nix`
//!   build spawns builders, and killing only the direct child would leave them
//!   running and holding the output pipes open.
//!
//! `RealRunner` is the only implementation that touches the operating system.
//! `Runner` exists so tests (and later the GUI) can substitute a scripted one.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

use crate::env::EnvView;

/// How often the run loop checks for cancellation, timeout and exit.
const POLL: Duration = Duration::from_millis(20);

/// Extra bytes allowed before a batch tail trim; keeps per-line pushes from
/// moving the whole buffer on every line.
const CAPTURE_TRIM_SLACK: usize = 64 * 1024;

/// Default retained bytes per stream.
///
/// The sink always receives every line; this only bounds the copy returned in
/// [`Outcome`]. One MiB is deliberately larger than the diagnostic window and
/// small enough that two chatty streams cannot pin an unbounded amount of
/// memory in the GUI process.
pub const DEFAULT_CAPTURE_BYTES: u64 = 1024 * 1024;

/// A program this application may run.
///
/// Deliberately an enum: the allowlist is enforced by the type system, not by a
/// string comparison that a future caller could forget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Program {
    /// The Nix CLI, used for `build --dry-run`.
    Nix,
    /// The `home-manager` CLI, used for classic (non-flake) builds.
    HomeManager,
    /// The Nix formatter, read-only stdin/stdout use only.
    Nixfmt,
    /// The Nix linter, `check` mode only.
    Statix,
    /// The dead-code scanner, read-only JSON mode only.
    Deadnix,
}

impl Program {
    /// Every program the allowlist contains.
    pub const ALL: [Self; 5] = [
        Self::Nix,
        Self::HomeManager,
        Self::Nixfmt,
        Self::Statix,
        Self::Deadnix,
    ];

    /// The file name to resolve on `PATH`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nix => "nix",
            Self::HomeManager => "home-manager",
            Self::Nixfmt => "nixfmt",
            Self::Statix => "statix",
            Self::Deadnix => "deadnix",
        }
    }

    /// The only way a name becomes a [`Program`].
    ///
    /// Used when a command is reconstructed from persisted data, and by the
    /// tests that prove the allowlist is closed. Anything not listed is `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|program| program.name() == name)
    }
}

impl std::fmt::Display for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Which pipe a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// Everything needed to run one command.
///
/// There is no field for a program name, a shell string or an environment
/// override: arguments are structured, and the environment is inherited as-is
/// (the CLI never injects `NIX_*`).
#[derive(Debug, Clone)]
pub struct CommandSpec {
    /// Which allowlisted program to run.
    pub program: Program,
    /// Arguments, passed one by one — never joined into a shell command.
    ///
    /// Private: an argv is only ever put together by this crate. Other crates read it with
    /// [`CommandSpec::argv`], so they cannot graft `switch` onto a spec the allowlist did not
    /// produce.
    args: Vec<OsString>,
    /// Working directory. Validating always runs in a scratch copy.
    pub cwd: PathBuf,
    /// Wall-clock limit for the whole run.
    pub timeout: Duration,
    /// Grace period between `SIGTERM` and `SIGKILL` when stopping the group.
    pub kill_grace: Duration,
    /// Bytes written to the child's stdin before it is closed.
    ///
    /// `None` keeps today's null stdin. Only Doctor's stdin-based tools set
    /// this; the bytes are never interpreted as a shell command.
    pub stdin: Option<Vec<u8>>,
    /// Retain at most this many bytes of each stream in [`Outcome`].
    ///
    /// The default is [`DEFAULT_CAPTURE_BYTES`] per stream; `None` also means
    /// that default, never an unbounded buffer. A caller that streams a large
    /// catalogue may choose a smaller bound.
    ///
    /// The retained copy keeps the **tail** so a failed build's last error
    /// survives. The limit applies to retention only: every line still reaches
    /// the sink, and the child is never blocked by it.
    pub max_capture_bytes: Option<u64>,
    /// True only for a spec built by [`crate::switch::switch_command`].
    ///
    /// Not a setting: it records that a [`crate::switch::Confirmation`] was present when the
    /// command was built, and [`check_activation`] refuses an activation command without it.
    activation_confirmed: bool,
}

impl CommandSpec {
    /// A command with a five-minute timeout and a two-second kill grace.
    #[must_use]
    pub fn new(program: Program, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program,
            args: Vec::new(),
            cwd: cwd.into(),
            timeout: Duration::from_secs(300),
            kill_grace: Duration::from_secs(2),
            stdin: None,
            max_capture_bytes: Some(DEFAULT_CAPTURE_BYTES),
            activation_confirmed: false,
        }
    }

    /// Append one argument.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Append several arguments.
    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// The argv.
    ///
    /// Read-only for every other crate: building an argv happens through the constructors in
    /// this module and in [`crate::switch`] / [`crate::validation`]. Named `argv` because
    /// [`CommandSpec::args`] is the builder.
    #[must_use]
    pub fn argv(&self) -> &[OsString] {
        &self.args
    }

    /// Mark this spec as the activation command a confirmation was shown for.
    ///
    /// Crate-private on purpose: [`crate::switch::switch_command`] is the only caller, and it
    /// only gets here by holding a [`crate::switch::Confirmation`].
    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn into_confirmed_activation(mut self) -> Self {
        self.activation_confirmed = true;
        self
    }

    /// Replace the timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Replace the kill grace.
    #[must_use]
    pub fn with_kill_grace(mut self, grace: Duration) -> Self {
        self.kill_grace = grace;
        self
    }

    /// Bound the retained copy of each stream. Streaming is unaffected.
    #[must_use]
    pub fn with_max_capture(mut self, bytes: u64) -> Self {
        self.max_capture_bytes = Some(bytes);
        self
    }

    /// Supply bytes for stdin. The pipe is closed after the write.
    #[must_use]
    pub fn with_stdin(mut self, bytes: Vec<u8>) -> Self {
        self.stdin = Some(bytes);
        self
    }

    /// The command line as it would be printed to the user.
    ///
    /// Only for display and for "would run" messages; execution never goes
    /// through a string.
    #[must_use]
    pub fn display(&self) -> String {
        let mut out = self.program.name().to_string();
        for arg in &self.args {
            out.push(' ');
            out.push_str(&arg.to_string_lossy());
        }
        out
    }
}

/// A flag one thread can set to stop a run.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the run to stop. Idempotent, and safe from any thread.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Clear the flag so the same session can run again.
    ///
    /// A cancelled run must not poison the next one: the front end reuses one
    /// session for the whole session, and the worker resets the token before it
    /// starts a job. Safe from any thread.
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// How a finished run ended.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub status: ExitStatus,
    /// True when a [`CancelToken`] stopped it.
    pub cancelled: bool,
    /// True when the timeout stopped it.
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    /// True when either retained stream exceeded its capture limit and only its
    /// tail remains. The sink saw every line regardless.
    pub truncated: bool,
}

impl Outcome {
    /// True when the program exited successfully and nothing stopped it early.
    #[must_use]
    pub fn success(&self) -> bool {
        self.status.success() && !self.cancelled && !self.timed_out
    }
}

/// Why a run could not be started or could not be observed.
#[derive(Debug)]
pub enum RunError {
    /// The program is not on the configured `PATH`.
    NotFound { program: Program },
    /// The resolved file name does not match the allowlisted program.
    NotAllowlisted { program: Program, resolved: PathBuf },
    /// Creating the process failed.
    Spawn { program: Program, source: io::Error },
    /// Waiting for the process failed.
    Wait { program: Program, source: io::Error },
    /// Writing the requested stdin failed.
    Stdin { program: Program, source: io::Error },
    /// An activation command that was built without a [`crate::switch::Confirmation`].
    UnconfirmedActivation { program: Program },
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound { program } => write!(
                f,
                "`{program}` was not found on PATH; install it or point this application at it"
            ),
            Self::NotAllowlisted { program, resolved } => write!(
                f,
                "`{program}` resolved to {}, which is not the allowlisted executable",
                resolved.display()
            ),
            Self::Spawn { program, source } => write!(f, "could not start `{program}`: {source}"),
            Self::Wait { program, source } => {
                write!(f, "could not wait for `{program}` to finish: {source}")
            }
            Self::Stdin { program, source } => {
                write!(f, "could not write stdin for `{program}`: {source}")
            }
            Self::UnconfirmedActivation { program } => write!(
                f,
                "refusing to run `{program} switch`: activation needs a confirmation token \
                 (see switch::switch_command)"
            ),
        }
    }
}

/// Refuse an activation command that no confirmation produced.
///
/// The token in [`crate::switch`] protects the callers that go through `switch_command`. A
/// hand-built spec could still name `home-manager switch`, so execution is the last place to
/// catch it: [`RealRunner`] calls this before it resolves a program or spawns anything.
pub fn check_activation(spec: &CommandSpec) -> Result<(), RunError> {
    let is_activation = spec.program == Program::HomeManager
        && spec.args.first().and_then(|a| a.to_str()) == Some("switch");
    if is_activation && !spec.activation_confirmed {
        return Err(RunError::UnconfirmedActivation {
            program: spec.program,
        });
    }
    Ok(())
}

impl std::error::Error for RunError {}

/// Something that can run a [`CommandSpec`].
///
/// The CLI and the validator depend on this trait, never on `RealRunner`, so a
/// test can record argv and script outcomes without starting a process.
pub trait Runner {
    /// Run `spec`, forwarding every output line to `sink` as it arrives.
    fn run(
        &self,
        spec: &CommandSpec,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(Stream, &str),
    ) -> Result<Outcome, RunError>;
}

/// The real implementation: resolves the program from [`EnvView`] and spawns it.
pub struct RealRunner<'a> {
    env: &'a EnvView,
}

impl<'a> RealRunner<'a> {
    #[must_use]
    pub fn new(env: &'a EnvView) -> Self {
        Self { env }
    }

    /// Resolve the allowlisted program to an absolute path.
    ///
    /// The resolved file name must still be the allowlisted name: a `PATH` entry
    /// that somehow yields a different file is refused rather than executed.
    fn resolve(&self, program: Program) -> Result<PathBuf, RunError> {
        let resolved = self
            .env
            .find_on_path(program.name())
            .ok_or(RunError::NotFound { program })?;
        let file_name = resolved.file_name().and_then(|name| name.to_str());
        if file_name != Some(program.name()) {
            return Err(RunError::NotAllowlisted { program, resolved });
        }
        Ok(resolved)
    }
}

impl Runner for RealRunner<'_> {
    fn run(
        &self,
        spec: &CommandSpec,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(Stream, &str),
    ) -> Result<Outcome, RunError> {
        check_activation(spec)?;
        let executable = self.resolve(spec.program)?;
        let has_stdin = spec.stdin.is_some();
        let mut command = Command::new(&executable);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(if has_stdin {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own process group, so cancelling reaches the builders `nix` starts.
        #[cfg(unix)]
        command.process_group(0);

        let mut child = command.spawn().map_err(|source| RunError::Spawn {
            program: spec.program,
            source,
        })?;
        let pid = child.id();
        let stdin_writer = spec.stdin.as_ref().and_then(|bytes| {
            child.stdin.take().map(|mut pipe| {
                let bytes = bytes.clone();
                thread::spawn(move || pipe.write_all(&bytes))
            })
        });
        let (sender, receiver) = mpsc::channel::<(Stream, String)>();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        if let Some(pipe) = stdout {
            forward_lines(pipe, Stream::Stdout, sender.clone());
        }
        if let Some(pipe) = stderr {
            forward_lines(pipe, Stream::Stderr, sender.clone());
        }
        drop(sender);

        let started = Instant::now();
        let mut out = Collected::with_limit(spec.max_capture_bytes);
        let mut stopped_at: Option<Instant> = None;
        let mut cancelled = false;
        let mut timed_out = false;

        loop {
            match receiver.recv_timeout(POLL) {
                Ok((stream, line)) => {
                    sink(stream, &line);
                    out.push(stream, &line);
                    continue;
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }

            if let Some(status) = child.try_wait().map_err(|source| RunError::Wait {
                program: spec.program,
                source,
            })? {
                // Drain anything the reader threads buffered before exiting.
                while let Ok((stream, line)) = receiver.try_recv() {
                    sink(stream, &line);
                    out.push(stream, &line);
                }
                let stdin_error = stdin_writer.and_then(|handle| match handle.join() {
                    Ok(Ok(())) | Err(_) => None,
                    Ok(Err(source)) => Some(source),
                });
                if let Some(source) = stdin_error {
                    if !cancelled && !timed_out {
                        return Err(RunError::Stdin {
                            program: spec.program,
                            source,
                        });
                    }
                }
                let (stdout, stderr, truncated) = out.finish();
                return Ok(Outcome {
                    status,
                    cancelled,
                    timed_out,
                    stdout,
                    stderr,
                    truncated,
                });
            }

            if stopped_at.is_none() {
                if cancel.is_cancelled() {
                    cancelled = true;
                    stopped_at = Some(Instant::now());
                    signal_group(pid, libc::SIGTERM);
                } else if started.elapsed() >= spec.timeout {
                    timed_out = true;
                    stopped_at = Some(Instant::now());
                    signal_group(pid, libc::SIGTERM);
                }
            } else if stopped_at.is_some_and(|at| at.elapsed() >= spec.kill_grace) {
                // It ignored SIGTERM; take the whole group down.
                signal_group(pid, libc::SIGKILL);
            }
        }
    }
}

/// Forward a pipe's lines to the run loop as they arrive.
///
/// A separate thread per pipe is what makes output streaming rather than a
/// capture of everything at exit; it also stops a chatty child from filling a
/// full pipe buffer while we are still waiting for it to exit.
fn forward_lines<R>(pipe: R, stream: Stream, sender: mpsc::Sender<(Stream, String)>)
where
    R: io::Read + Send + 'static,
{
    thread::spawn(move || {
        for line in BufReader::new(pipe).lines() {
            let Ok(line) = line else { break };
            if sender.send((stream, line)).is_err() {
                break;
            }
        }
    });
}

/// Collected output, kept as bytes with a bounded tail.
///
/// The sink is the unbounded data path; this buffer is only the copy returned in
/// `Outcome`. Keeping bytes rather than `String` lets the tail start at an
/// arbitrary byte offset, which is then advanced to a valid UTF-8 boundary
/// before decoding. stdout and stderr have independent buffers and limits.
#[derive(Default)]
struct Collected {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
    limit: u64,
}

impl Collected {
    fn with_limit(limit: Option<u64>) -> Self {
        Self {
            limit: limit.unwrap_or(DEFAULT_CAPTURE_BYTES),
            ..Self::default()
        }
    }

    fn push(&mut self, stream: Stream, line: &str) {
        let target = match stream {
            Stream::Stdout => &mut self.stdout,
            Stream::Stderr => &mut self.stderr,
        };
        if !target.is_empty() {
            target.push(b'\n');
        }
        target.extend_from_slice(line.as_bytes());
        let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
        if target.len() > limit {
            self.truncated = true;
        }
        if target.len() > limit.saturating_add(CAPTURE_TRIM_SLACK) {
            trim_tail(target, limit);
        }
    }

    fn finish(mut self) -> (String, String, bool) {
        let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
        if self.stdout.len() > limit || self.stderr.len() > limit {
            self.truncated = true;
        }
        trim_tail(&mut self.stdout, limit);
        trim_tail(&mut self.stderr, limit);
        (
            decode_tail(self.stdout),
            decode_tail(self.stderr),
            self.truncated,
        )
    }
}

/// Keep only the final `limit` bytes. The caller has already marked truncation.
fn trim_tail(target: &mut Vec<u8>, limit: usize) {
    if target.len() > limit {
        target.drain(..target.len().saturating_sub(limit));
    }
}

/// Decode a byte tail, dropping only a leading partial UTF-8 character.
///
/// A cut at the tail can start in the middle of a multi-byte character, so at
/// most three leading continuation bytes are skipped. Invalid bytes elsewhere
/// are left to `from_utf8_lossy` (rendered as U+FFFD), preserving the rest of
/// the tail instead of discarding it.
fn decode_tail(mut bytes: Vec<u8>) -> String {
    let mut start = 0;
    while start < 3 && bytes.get(start).is_some_and(|byte| byte & 0xC0 == 0x80) {
        start = start.saturating_add(1);
    }
    if start > 0 {
        bytes.drain(..start);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Signal the process group led by `pid`.
///
/// The child was spawned with `process_group(0)`, so its group id equals its pid
/// and `-pid` addresses the whole group: the program plus every builder it
/// started. Signalling a group that has already exited is a harmless `ESRCH`.
fn signal_group(pid: u32, signal: i32) {
    let Ok(group) = i32::try_from(pid) else {
        return;
    };
    // SAFETY: `kill(2)` is called with a negative pid, which addresses the
    // process group whose id is that absolute value. The group was created by
    // this process via `process_group(0)`, so it does not belong to another
    // user's session, and `signal` is one of the two constants passed by this
    // module (`SIGTERM`/`SIGKILL`). The return value is ignored on purpose: a
    // group that has already exited yields `ESRCH`, which needs no handling.
    unsafe {
        libc::kill(-group, signal);
    }
}

/// True when the process is still alive (used by tests and diagnostics).
#[must_use]
pub fn is_running(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowlist_is_closed() {
        assert_eq!(Program::ALL.len(), 5);
        assert_eq!(Program::from_name("nix"), Some(Program::Nix));
        assert_eq!(Program::from_name("nixfmt"), Some(Program::Nixfmt));
        assert_eq!(Program::from_name("statix"), Some(Program::Statix));
        assert_eq!(Program::from_name("deadnix"), Some(Program::Deadnix));
        assert_eq!(Program::from_name("nixd"), None);
        assert_eq!(Program::from_name("nil"), None);
        assert_eq!(
            Program::from_name("home-manager"),
            Some(Program::HomeManager)
        );
        // The privilege-escalating and shell names are asserted in
        // `tests/proc.rs`: this file is scanned by gate G3, and the names this
        // application must never run have no business appearing in `src/`.
        for forbidden in ["", "nix ", "NIX", "./nix", "home-manager "] {
            assert_eq!(
                Program::from_name(forbidden),
                None,
                "`{forbidden}` must not be expressible as a Program"
            );
        }
    }

    #[test]
    fn the_displayed_command_is_one_line_and_unquoted_by_a_shell() {
        let spec = CommandSpec::new(Program::Nix, "/tmp").args([
            "build",
            "--dry-run",
            ".#homeConfigurations.me.activationPackage",
        ]);
        assert_eq!(
            spec.display(),
            "nix build --dry-run .#homeConfigurations.me.activationPackage"
        );
    }
    #[test]
    fn collected_keeps_a_tail_not_a_head() {
        let mut out = Collected::with_limit(Some(14));
        out.push(Stream::Stdout, "aaaa");
        out.push(Stream::Stdout, "bbbb");
        out.push(Stream::Stdout, "cccc");
        out.push(Stream::Stdout, "dddd");
        let (stdout, stderr, truncated) = out.finish();
        assert!(truncated);
        assert_eq!(stdout, "bbbb\ncccc\ndddd");
        assert!(stderr.is_empty());
    }

    #[test]
    fn collected_single_write_and_zero_limit_are_bounded() {
        let mut out = Collected::with_limit(Some(8));
        out.push(Stream::Stdout, "0123456789");
        let (stdout, _, truncated) = out.finish();
        assert!(truncated);
        assert_eq!(stdout, "23456789");

        let empty = Collected::with_limit(Some(8));
        let (stdout, stderr, truncated) = empty.finish();
        assert!(!truncated);
        assert!(stdout.is_empty() && stderr.is_empty());

        let mut zero = Collected::with_limit(Some(0));
        zero.push(Stream::Stderr, "x");
        let (_, stderr, truncated) = zero.finish();
        assert!(truncated);
        assert!(stderr.is_empty());
    }

    #[test]
    fn collected_utf8_boundary_is_safe() {
        let mut out = Collected::with_limit(Some(5));
        out.push(Stream::Stdout, "éééé");
        let (stdout, _, truncated) = out.finish();
        assert!(truncated);
        assert_eq!(stdout, "éé");
        assert!(std::str::from_utf8(stdout.as_bytes()).is_ok());
    }

    #[test]
    fn collected_stdout_and_stderr_are_independent() {
        let mut out = Collected::with_limit(Some(5));
        out.push(Stream::Stdout, "abc");
        out.push(Stream::Stdout, "def");
        out.push(Stream::Stderr, "123");
        out.push(Stream::Stderr, "456");
        let (stdout, stderr, truncated) = out.finish();
        assert!(truncated);
        assert_eq!(stdout, "c\ndef");
        assert_eq!(stderr, "3\n456");
    }
    #[test]
    fn collected_invalid_bytes_do_not_erase_the_tail() {
        assert_eq!(decode_tail(b"abc\xffdef".to_vec()), "abc\u{fffd}def");
        assert_eq!(decode_tail(b"abc\xff".to_vec()), "abc\u{fffd}");
        assert!(!decode_tail(b"abc\xffdef".to_vec()).is_empty());
    }

    #[test]
    fn collected_batch_trim_keeps_the_final_limit() {
        let mut out = Collected::with_limit(Some(8));
        for index in 0..10_000 {
            out.push(Stream::Stdout, &format!("line-{index:05}"));
        }
        assert!(
            out.stdout.len() <= 8 + CAPTURE_TRIM_SLACK,
            "the batch buffer grew past the slack"
        );
        let (stdout, _, truncated) = out.finish();
        assert!(truncated);
        assert!(stdout.len() <= 8, "tail length was {}", stdout.len());
        assert!(stdout.ends_with("09999"), "{stdout}");
    }
}
