//! Bounded, cancellable process execution. A supervisor owns each child so dropping
//! the caller's future still terminates its invocation group and reaps the leader
//! while the Tokio runtime is alive. Ordinary descendants inherit that group;
//! deliberately detached processes are outside this Linux containment boundary.

use std::{
    ffi::OsString, future::Future, path::PathBuf, pin::Pin, process::Stdio, sync::Arc,
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{oneshot, watch},
};

use crate::model::{
    BackendFailure, BackendResult, CommandCategory, Completion, FailureKind, InvocationEvidence,
};

use super::process_group::{self, InvocationGroup};

pub const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
pub const MAX_ARGUMENT_VECTOR_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct ProcessLimits {
    pub timeout: Duration,
    pub stdout_bytes: usize,
    pub stderr_bytes: usize,
    pub stdin_bytes: usize,
}

impl Default for ProcessLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            stdout_bytes: 16 * 1024 * 1024,
            stderr_bytes: 64 * 1024,
            stdin_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Authoritative routing discovered at launch, including a linked worktree's own
/// Git directory. Git honors this environment; the adapter additionally runs
/// git-bug from the fixed common directory because its own discovery ignores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRouting {
    pub git_dir: PathBuf,
    pub common_git_dir: PathBuf,
    pub worktree: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub cwd: PathBuf,
    pub args: Vec<OsString>,
    pub stdin: Vec<u8>,
    pub category: CommandCategory,
    pub limits: ProcessLimits,
    /// Pin git-bug's child Git lookup to the launch-resolved executable directory.
    pub git_directory: PathBuf,
    /// None only during initial discovery or for non-repository process fixtures.
    pub repository: Option<GitRouting>,
}

impl CommandSpec {
    pub fn preflight(&self) -> BackendResult<()> {
        let invalid = |message| {
            BackendFailure::before_start(FailureKind::InvalidInput, self.category, message)
        };
        let mut total = 0usize;
        for arg in
            std::iter::once(self.program.as_os_str()).chain(self.args.iter().map(|a| a.as_os_str()))
        {
            let bytes = arg.as_encoded_bytes();
            if bytes.contains(&0) {
                return Err(invalid("command arguments cannot contain NUL"));
            }
            // Include the terminating NUL, conservatively, in both limits.
            let size = bytes.len().saturating_add(1);
            if size > MAX_ARGUMENT_BYTES {
                return Err(invalid(
                    "encoded argument exceeds 64 KiB; shorten the text (no whitespace-changing stdin fallback)",
                ));
            }
            total = total.saturating_add(size);
        }
        if total > MAX_ARGUMENT_VECTOR_BYTES {
            return Err(invalid(
                "encoded argument vector exceeds 128 KiB; reduce the request size",
            ));
        }
        if self.stdin.contains(&0) {
            return Err(invalid("command input cannot contain NUL"));
        }
        if self.stdin.len() > self.limits.stdin_bytes {
            return Err(invalid("stdin exceeds the configured input byte limit"));
        }
        if self.limits.timeout.is_zero() {
            return Err(invalid("process timeout must be nonzero"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Cancellation(watch::Sender<bool>);

impl Default for Cancellation {
    fn default() -> Self {
        Self(watch::channel(false).0)
    }
}

impl Cancellation {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }
    async fn cancelled(&self) {
        let mut receiver = self.0.subscribe();
        let _ = receiver.wait_for(|value| *value).await;
    }
}

pub type ProcessFuture<'a> =
    Pin<Box<dyn Future<Output = BackendResult<InvocationEvidence>> + Send + 'a>>;

/// Fakes return exit/output/failure evidence without starting a subprocess.
/// A completed process (including a nonzero exit) is Ok; transport failures are Err.
pub trait ProcessRunner: Send + Sync {
    fn run(&self, command: CommandSpec, cancellation: Cancellation) -> ProcessFuture<'_>;
}

#[derive(Debug, Clone)]
pub struct TokioProcessRunner {
    environment: Arc<Vec<(OsString, OsString)>>,
}

impl Default for TokioProcessRunner {
    fn default() -> Self {
        // Do not allow inherited Git routing/config injection to defeat repo binding.
        let mut environment: Vec<_> = std::env::vars_os()
            .filter(|(key, _)| !key.to_string_lossy().starts_with("GIT_"))
            .collect();
        for (key, value) in [
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_EDITOR", "true"),
            ("GIT_SEQUENCE_EDITOR", "true"),
            ("GIT_PAGER", "cat"),
            ("PAGER", "cat"),
            ("EDITOR", "true"),
            ("VISUAL", "true"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("LC_ALL", "C"),
        ] {
            environment.retain(|(old, _)| old != key);
            environment.push((key.into(), value.into()));
        }
        Self {
            environment: Arc::new(environment),
        }
    }
}

impl ProcessRunner for TokioProcessRunner {
    fn run(&self, spec: CommandSpec, cancellation: Cancellation) -> ProcessFuture<'_> {
        let environment = self.environment.clone();
        Box::pin(async move {
            spec.preflight()?;
            if cancellation.is_cancelled() {
                return Err(BackendFailure::before_start(
                    FailureKind::Cancelled,
                    spec.category,
                    "cancelled before spawn",
                ));
            }
            let (sender, receiver) = oneshot::channel();
            let category = spec.category;
            tokio::spawn(supervise(spec, cancellation, environment, sender));
            receiver.await.unwrap_or_else(|_| {
                let mut error = BackendFailure::before_start(
                    FailureKind::Io,
                    category,
                    "process supervisor stopped unexpectedly; spawn/completion could not be established",
                );
                if category.is_mutation() {
                    error.evidence.completion = Completion::MayHaveApplied;
                }
                Err(error)
            })
        })
    }
}

async fn capture(
    stream: &mut (impl AsyncRead + Unpin),
    bytes: &mut Vec<u8>,
    limit: usize,
    limited: &mut bool,
    complete: &mut bool,
) -> Result<(), (FailureKind, String)> {
    let mut buffer = [0; 8192];
    loop {
        let count = stream
            .read(&mut buffer)
            .await
            .map_err(|e| (FailureKind::Io, e.to_string()))?;
        if count == 0 {
            *complete = true;
            return Ok(());
        }
        let remaining = limit.saturating_sub(bytes.len());
        bytes.extend_from_slice(&buffer[..count.min(remaining)]);
        if count > remaining {
            *limited = true;
            return Err((
                FailureKind::OutputLimit,
                "subprocess output exceeded its byte limit".into(),
            ));
        }
    }
}

async fn supervise(
    spec: CommandSpec,
    cancellation: Cancellation,
    environment: Arc<Vec<(OsString, OsString)>>,
    mut sender: oneshot::Sender<BackendResult<InvocationEvidence>>,
) {
    let mut evidence = InvocationEvidence::not_started(spec.category);
    if sender.is_closed() || cancellation.is_cancelled() {
        let _ = sender.send(Err(BackendFailure {
            kind: FailureKind::Cancelled,
            message: "cancelled before spawn".into(),
            evidence: Box::new(evidence),
        }));
        return;
    }
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(environment.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let old_path = environment
        .iter()
        .find(|(key, _)| key == "PATH")
        .map(|(_, value)| value);
    let paths = std::iter::once(spec.git_directory.clone())
        .chain(old_path.into_iter().flat_map(std::env::split_paths));
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
    if let Some(repository) = &spec.repository {
        command
            .env("GIT_DIR", &repository.git_dir)
            .env("GIT_COMMON_DIR", &repository.common_git_dir);
        if let Some(worktree) = &repository.worktree {
            command.env("GIT_WORK_TREE", worktree);
        }
    }
    if let Err(error) = process_group::configure(&mut command) {
        let _ = sender.send(Err(BackendFailure {
            kind: FailureKind::UnsupportedPlatform,
            message: error.to_string(),
            evidence: Box::new(evidence),
        }));
        return;
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let kind = if !spec.cwd.is_dir() {
                FailureKind::RepositoryUnavailable
            } else if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) {
                FailureKind::ExecutableUnavailable
            } else {
                FailureKind::Io
            };
            let _ = sender.send(Err(BackendFailure {
                kind,
                message: error.to_string(),
                evidence: Box::new(evidence),
            }));
            return;
        }
    };
    let mut group = InvocationGroup::new(&child);
    evidence.spawned = true;
    if spec.category.is_mutation() {
        evidence.completion = Completion::MayHaveApplied;
    }
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let mut status = None;
    let mut stdin_failure = None;
    let mut result = {
        let io = async {
            tokio::try_join!(
                async {
                    let result = async {
                        stdin.write_all(&spec.stdin).await?;
                        stdin.shutdown().await
                    }
                    .await;
                    drop(stdin);
                    // A rejecting child may close stdin before writing its error.
                    // Keep draining and waiting within the original deadline.
                    stdin_failure = result.err();
                    Ok(())
                },
                capture(
                    &mut stdout,
                    &mut evidence.stdout,
                    spec.limits.stdout_bytes,
                    &mut evidence.stdout_limited,
                    &mut evidence.stdout_complete
                ),
                capture(
                    &mut stderr,
                    &mut evidence.stderr,
                    spec.limits.stderr_bytes,
                    &mut evidence.stderr_limited,
                    &mut evidence.stderr_complete
                ),
                async {
                    status = Some(
                        child
                            .wait()
                            .await
                            .map_err(|e| (FailureKind::Io, e.to_string()))?,
                    );
                    // The leader may exit before descendants close inherited pipes.
                    // Signal now, even on a normal exit, rather than awaiting EOF.
                    group.terminate().map_err(|error| {
                        (
                            FailureKind::Io,
                            format!("failed to terminate invocation group: {error}"),
                        )
                    })?;
                    Ok(())
                }
            )
            .map(|_| ())
        };
        tokio::select! {
            biased;
            _ = sender.closed() => Err((FailureKind::Cancelled, "caller dropped the operation".into())),
            _ = cancellation.cancelled() => Err((FailureKind::Cancelled, "operation cancelled".into())),
            _ = tokio::time::sleep(spec.limits.timeout) => Err((FailureKind::Timeout, "subprocess deadline exceeded".into())),
            result = io => result,
        }
    };
    if let Err(error) = group.terminate() {
        result = Err((
            FailureKind::Io,
            format!("failed to terminate invocation group: {error}; original result: {result:?}"),
        ));
    }
    if status.is_none() {
        let _ = child.start_kill();
        match child.wait().await {
            Ok(exit) => status = Some(exit),
            Err(error) => {
                let _ = sender.send(Err(BackendFailure {
                    kind: FailureKind::Io,
                    message: format!("failed to reap child: {error}; original result: {result:?}"),
                    evidence: Box::new(evidence),
                }));
                return;
            }
        }
    }
    if let Some(status) = status {
        evidence.exit_code = status.code();
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            evidence.signal = status.signal();
        }
    }
    let _ = sender.send(match result {
        Ok(()) if stdin_failure.is_some() => Err(BackendFailure {
            kind: FailureKind::StdinFailed,
            message: format!(
                "subprocess rejected input: {}",
                stdin_failure.expect("checked input failure")
            ),
            evidence: Box::new(evidence),
        }),
        Ok(()) => Ok(evidence),
        Err((kind, message)) => Err(BackendFailure {
            kind,
            message,
            evidence: Box::new(evidence),
        }),
    });
}
