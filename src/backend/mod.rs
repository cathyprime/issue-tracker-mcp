//! Repository-bound native CLI operations. Callers serialize whole operations;
//! native locks cover one command only. This module never retries mutations.

mod decode;
mod effects;
mod git;
pub mod process;
mod process_group;

pub use effects::{Effect, PreparedEffect};
pub use git::{BranchName, CommitInput};

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::model::*;
use process::{Cancellation, CommandSpec, GitRouting, ProcessLimits, ProcessRunner};

#[derive(Debug, Clone)]
pub struct Executables {
    git: PathBuf,
    git_bug: PathBuf,
}

impl Executables {
    /// Resolve once at launch, not on each operation. Explicit relative paths are
    /// relative to the launch cwd; bare names are searched on the launch PATH.
    pub fn resolve(git: &Path, git_bug: &Path) -> BackendResult<Self> {
        let git = resolve_executable(git)?;
        // git-bug invokes `git` by name; pinning only a different binary's parent
        // would silently select a sibling rather than the requested executable.
        if git.file_name() != Some(std::ffi::OsStr::new("git")) {
            return Err(BackendFailure::before_start(
                FailureKind::ExecutableUnavailable,
                CommandCategory::Compatibility,
                "the resolved Git executable must be named git for git-bug's child lookup",
            ));
        }
        Ok(Self {
            git,
            git_bug: resolve_executable(git_bug)?,
        })
    }
}

fn resolve_executable(path: &Path) -> BackendResult<PathBuf> {
    let candidates: Vec<_> = if path.components().count() > 1 || path.is_absolute() {
        vec![path.to_owned()]
    } else {
        std::env::var_os("PATH")
            .map(|value| {
                std::env::split_paths(&value)
                    .map(|p| p.join(path))
                    .collect()
            })
            .unwrap_or_default()
    };
    for candidate in candidates {
        if let Ok(metadata) = candidate.metadata() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    continue;
                }
            }
            if metadata.is_file() {
                return candidate.canonicalize().map_err(|e| {
                    BackendFailure::before_start(
                        FailureKind::ExecutableUnavailable,
                        CommandCategory::Compatibility,
                        e.to_string(),
                    )
                });
            }
        }
    }
    Err(BackendFailure::before_start(
        FailureKind::ExecutableUnavailable,
        CommandCategory::Compatibility,
        format!("executable unavailable: {}", path.display()),
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryBinding {
    pub directory: PathBuf,
    pub worktree: Option<PathBuf>,
    pub common_git_dir: PathBuf,
    /// Per-worktree directory, not the shared common directory.
    pub git_dir: PathBuf,
    pub object_id_digits: usize,
}

pub struct CliBackend<R> {
    runner: R,
    executables: Executables,
    binding: RepositoryBinding,
    limits: ProcessLimits,
}

impl<R: ProcessRunner> CliBackend<R> {
    /// Verifies the supported CLI and resolves repository facts without managing
    /// identities. Missing selection is allowed; writable callers must require it.
    pub async fn bind(
        repository: &Path,
        executables: Executables,
        runner: R,
        limits: ProcessLimits,
        cancel: &Cancellation,
    ) -> BackendResult<Self> {
        let directory = repository.canonicalize().map_err(|e| {
            BackendFailure::before_start(
                FailureKind::RepositoryUnavailable,
                CommandCategory::Repository,
                e.to_string(),
            )
        })?;
        let mut backend = Self {
            runner,
            executables,
            limits,
            binding: RepositoryBinding {
                directory,
                worktree: None,
                common_git_dir: PathBuf::new(),
                git_dir: PathBuf::new(),
                object_id_digits: 40,
            },
        };
        let version = backend
            .bug(
                CommandCategory::Compatibility,
                vec!["version".into()],
                Vec::new(),
                cancel,
            )
            .await?;
        let text = decode::text(&version)?;
        if text.split_whitespace().take(2).collect::<Vec<_>>() != ["git-bug", "v0.11.0"] {
            return Err(failure(
                FailureKind::UnsupportedVersion,
                "supported CLI is git-bug v0.11.0; verify another version before use",
                version,
            ));
        }
        let git_dir = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--absolute-git-dir"],
                cancel,
            )
            .await?;
        let git_dir = decode::absolute_path(&git_dir)?;
        let common = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                cancel,
            )
            .await?;
        backend.binding.common_git_dir = decode::absolute_path(&common)?;
        let bare = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--is-bare-repository"],
                cancel,
            )
            .await?;
        match decode::line(&bare)? {
            "true" => (),
            "false" => {
                let root = backend
                    .git(
                        CommandCategory::Repository,
                        &["rev-parse", "--path-format=absolute", "--show-toplevel"],
                        cancel,
                    )
                    .await?;
                let root = decode::absolute_path(&root)?;
                backend.binding.directory = root.clone();
                backend.binding.worktree = Some(root);
            }
            _ => {
                return Err(failure(
                    FailureKind::InvalidOutput,
                    "invalid bare-repository result",
                    bare,
                ));
            }
        }
        // core.worktree may name an unrelated repository. Before adopting the
        // discovered cwd, require that unpinned discovery still selects the same
        // per-worktree Git directory and common directory as the launch path.
        let discovered = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--absolute-git-dir"],
                cancel,
            )
            .await?;
        let discovered_common = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                cancel,
            )
            .await?;
        if decode::absolute_path(&discovered)? != git_dir
            || decode::absolute_path(&discovered_common)? != backend.binding.common_git_dir
        {
            return Err(failure(
                FailureKind::RepositoryUnavailable,
                "repository discovery changed Git routing; refusing an inconsistent core.worktree/worktree binding",
                discovered,
            ));
        }
        // Every subsequent Git and git-bug invocation uses these authoritative
        // paths, including after external edits to core.worktree or .git routing.
        backend.binding.git_dir = git_dir;
        let format = backend
            .git(
                CommandCategory::Repository,
                &["rev-parse", "--show-object-format"],
                cancel,
            )
            .await?;
        backend.binding.object_id_digits = match decode::line(&format)? {
            "sha1" => 40,
            "sha256" => 64,
            _ => {
                return Err(failure(
                    FailureKind::UnsupportedVersion,
                    "unsupported Git object format",
                    format,
                ));
            }
        };
        // Discovery is read-only and never falls back to user new/adopt.
        backend.selected_identity_id(cancel).await?;
        Ok(backend)
    }

    pub fn binding(&self) -> &RepositoryBinding {
        &self.binding
    }

    pub(super) fn spec(
        &self,
        category: CommandCategory,
        program: &Path,
        args: Vec<OsString>,
        stdin: Vec<u8>,
    ) -> CommandSpec {
        CommandSpec {
            program: program.to_owned(),
            // git-bug's own discovery ignores Git's routing environment. Start
            // it inside the authoritative common directory, not through a mutable
            // worktree .git indirection. Git facts still use per-worktree routing.
            cwd: if program == self.executables.git_bug
                && !self.binding.git_dir.as_os_str().is_empty()
            {
                self.binding.common_git_dir.clone()
            } else {
                self.binding.directory.clone()
            },
            args,
            stdin,
            category,
            limits: self.limits,
            repository: (!self.binding.git_dir.as_os_str().is_empty()).then(|| GitRouting {
                git_dir: self.binding.git_dir.clone(),
                common_git_dir: self.binding.common_git_dir.clone(),
                worktree: self.binding.worktree.clone(),
            }),
            git_directory: self
                .executables
                .git
                .parent()
                .expect("resolved absolute executable")
                .to_owned(),
        }
    }

    async fn execute(
        &self,
        spec: CommandSpec,
        cancel: &Cancellation,
    ) -> BackendResult<InvocationEvidence> {
        spec.preflight()?;
        if cancel.is_cancelled() {
            return Err(BackendFailure::before_start(
                FailureKind::Cancelled,
                spec.category,
                "cancelled before spawn",
            ));
        }
        let is_git_bug = spec.program == self.executables.git_bug;
        let (result, input_failure) = match self.runner.run(spec, cancel.clone()).await {
            Ok(result) => (result, None),
            Err(error) if error.kind == FailureKind::StdinFailed => {
                ((*error.evidence).clone(), Some(error))
            }
            Err(error) => return Err(error),
        };
        let stderr = std::str::from_utf8(&result.stderr).unwrap_or("");
        let stderr = stderr
            .strip_prefix("Building cache... \n")
            .unwrap_or(stderr);
        if is_git_bug
            && result.exit_code == Some(1)
            && result.stdout.is_empty()
            && result.stdout_complete
            && result.stderr_complete
            && !result.stdout_limited
            && !result.stderr_limited
        {
            if native_lock_error(stderr) {
                let mut error = failure(
                    FailureKind::Locked,
                    "git-bug native lock is held by another process",
                    result,
                );
                error.evidence.completion = Completion::NotStarted;
                return Err(error);
            }
            if result.category == CommandCategory::Identity && stderr == NO_IDENTITY {
                return Err(failure(
                    FailureKind::IdentityUnavailable,
                    "no existing identity is selected",
                    result,
                ));
            }
        }
        if let Some(error) = input_failure {
            return Err(error);
        }
        if result.exit_code == Some(0) {
            return Ok(result);
        }
        let kind = if result.category == CommandCategory::Repository {
            FailureKind::RepositoryUnavailable
        } else {
            FailureKind::CommandFailed
        };
        Err(failure(
            kind,
            "command failed; inspect captured exit/stdout/stderr",
            result,
        ))
    }

    pub(super) async fn bug(
        &self,
        category: CommandCategory,
        args: Vec<OsString>,
        stdin: Vec<u8>,
        cancel: &Cancellation,
    ) -> BackendResult<InvocationEvidence> {
        self.execute(
            self.spec(category, &self.executables.git_bug, args, stdin),
            cancel,
        )
        .await
    }

    pub(super) async fn git(
        &self,
        category: CommandCategory,
        args: &[&str],
        cancel: &Cancellation,
    ) -> BackendResult<InvocationEvidence> {
        let args = ["--no-pager", "--no-optional-locks"]
            .into_iter()
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        self.execute(
            self.spec(category, &self.executables.git, args, Vec::new()),
            cancel,
        )
        .await
    }

    pub async fn selected_identity_id(
        &self,
        cancel: &Cancellation,
    ) -> BackendResult<Option<IdentityId>> {
        let result = self
            .bug(
                CommandCategory::Identity,
                strings(&["user", "show", "--field", "id"]),
                Vec::new(),
                cancel,
            )
            .await;
        match result {
            Err(error) if error.kind == FailureKind::IdentityUnavailable => Ok(None),
            Err(error) => Err(error),
            Ok(output) => IdentityId::parse(decode::line(&output)?)
                .map(Some)
                .map_err(|e| failure(FailureKind::InvalidOutput, e.to_string(), output)),
        }
    }

    /// Complete materialization bracketed by issue/identity ref maps and selected
    /// identity samples. At most two retries on observed changes; no atomicity claim.
    pub async fn read_snapshot(&self, cancel: &Cancellation) -> BackendResult<TrackerSnapshot> {
        for attempt in 1..=3 {
            let before = self.read_refs(cancel).await?;
            let selected_before = self.selected_identity_id(cancel).await?;
            let materialized = self
                .materialize(&before, selected_before.as_ref(), cancel)
                .await;
            // Lock/transport failures are not hidden by read retries.
            if let Err(error) = &materialized
                && !matches!(
                    error.kind,
                    FailureKind::InvalidOutput | FailureKind::CommandFailed
                )
            {
                return materialized;
            }
            let selected_after = self.selected_identity_id(cancel).await?;
            let after = self.read_refs(cancel).await?;
            if before == after && selected_before == selected_after {
                let mut snapshot = materialized?;
                snapshot.read_attempts = attempt;
                return Ok(snapshot);
            }
        }
        Err(BackendFailure::before_start(
            FailureKind::Conflict,
            CommandCategory::ReadIssues,
            "tracker changed during all three read attempts; retry the operation",
        ))
    }

    /// Missing is established from a checked complete ref set, never CLI prose.
    pub async fn read_issue(
        &self,
        id: &IssueId,
        cancel: &Cancellation,
    ) -> BackendResult<Option<RawIssue>> {
        Ok(self.read_snapshot(cancel).await?.issues.remove(id))
    }

    async fn materialize(
        &self,
        refs: &RefMaps,
        selected: Option<&IdentityId>,
        cancel: &Cancellation,
    ) -> BackendResult<TrackerSnapshot> {
        let output = self
            .bug(
                CommandCategory::Identity,
                strings(&["user", "--format", "json"]),
                Vec::new(),
                cancel,
            )
            .await?;
        let identities = decode::identities(&output, refs)?;
        let selected_identity = selected
            .map(|id| {
                identities.get(id).cloned().ok_or_else(|| {
                    failure(
                        FailureKind::InvalidOutput,
                        "selected identity is absent from identity records",
                        output.clone(),
                    )
                })
            })
            .transpose()?;
        let output = self
            .bug(
                CommandCategory::ReadIssues,
                strings(&["bug", "--format", "json"]),
                Vec::new(),
                cancel,
            )
            .await?;
        let ids = decode::issue_ids(&output, refs)?;
        let mut issues = std::collections::BTreeMap::new();
        for id in ids {
            let output = self
                .bug(
                    CommandCategory::ReadIssues,
                    strings(&["bug", "show", id.as_str(), "--format", "json"]),
                    Vec::new(),
                    cancel,
                )
                .await?;
            let issue = decode::issue(&output, &id, &refs.issues[&id], &identities)?;
            issues.insert(id, issue);
        }
        Ok(TrackerSnapshot {
            issues,
            identities,
            selected_identity,
            refs: refs.clone(),
            read_attempts: 1,
        })
    }
}

pub(super) fn strings(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

pub(super) fn failure(
    kind: FailureKind,
    message: impl Into<String>,
    evidence: InvocationEvidence,
) -> BackendFailure {
    BackendFailure {
        kind,
        message: message.into(),
        evidence: Box::new(evidence),
    }
}

const NO_IDENTITY: &str = "Error: No identity is set.\nTo interact with bugs, an identity first needs to be created using \"git bug user new\" or adopted with \"git bug user adopt\"\n";

fn native_lock_error(stderr: &str) -> bool {
    stderr
        .strip_prefix(
            "Error: the repository you want to access is already locked by the process pid ",
        )
        .and_then(|s| s.strip_suffix('\n'))
        .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests;
