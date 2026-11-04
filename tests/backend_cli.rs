//! Explicit live tests: cargo test --offline --locked --test backend_cli -- --ignored
//! Only fresh repositories under target/ are mutated. No project tracker or network.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use issue_tracker_mcp::{
    backend::{
        BranchName, CliBackend, CommitInput, Effect, Executables,
        process::{Cancellation, CommandSpec, ProcessLimits, ProcessRunner, TokioProcessRunner},
    },
    model::*,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn tool(name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").expect("PATH is required for live fixtures"))
        .map(|path| path.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!("missing installed prerequisite: {name}; do not install implicitly")
        })
        .canonicalize()
        .unwrap()
}

struct Fixture {
    directory: PathBuf,
    git: PathBuf,
    git_bug: PathBuf,
}

impl Fixture {
    async fn new(bare: bool) -> Self {
        let directory = loop {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!(
                    "backend-cli-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
            match std::fs::create_dir(&path) {
                Ok(()) => break path,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create fresh fixture: {error}"),
            }
        };
        let fixture = Self {
            directory,
            git: tool("git"),
            git_bug: tool("git-bug"),
        };
        let args = if bare {
            vec!["init", "--quiet", "--bare"]
        } else {
            vec!["init", "--quiet"]
        };
        fixture.run(&fixture.git, &args).await;
        fixture
    }

    async fn run(&self, program: &Path, args: &[&str]) -> InvocationEvidence {
        let spec = CommandSpec {
            program: program.to_owned(),
            cwd: self.directory.clone(),
            args: args.iter().map(Into::into).collect(),
            stdin: Vec::new(),
            category: CommandCategory::Repository,
            limits: ProcessLimits {
                timeout: Duration::from_secs(5),
                ..ProcessLimits::default()
            },
            git_directory: self.git.parent().unwrap().to_owned(),
            repository: None,
        };
        let result = TokioProcessRunner::default()
            .run(spec, Cancellation::default())
            .await
            .unwrap();
        assert_eq!(
            result.exit_code,
            Some(0),
            "fixture command {args:?}: {result:?}"
        );
        result
    }

    async fn identity(&self) {
        self.run(
            &self.git_bug,
            &[
                "user",
                "new",
                "--non-interactive",
                "--name=Adapter Fixture",
                "--email=adapter@example.invalid",
            ],
        )
        .await;
    }

    async fn backend(&self) -> CliBackend<TokioProcessRunner> {
        self.backend_with_limits(ProcessLimits {
            timeout: Duration::from_secs(5),
            ..ProcessLimits::default()
        })
        .await
    }

    async fn backend_with_limits(&self, limits: ProcessLimits) -> CliBackend<TokioProcessRunner> {
        CliBackend::bind(
            &self.directory,
            Executables::resolve(&self.git, &self.git_bug).unwrap(),
            TokioProcessRunner::default(),
            limits,
            &Cancellation::default(),
        )
        .await
        .unwrap()
    }
}

async fn apply(backend: &CliBackend<TokioProcessRunner>, effect: Effect) {
    let prepared = backend.prepare_effect(effect).unwrap();
    let result = backend
        .apply_effect(&prepared, &Cancellation::default())
        .await
        .unwrap_or_else(|error| panic!("effect {:?}: {error:?}", prepared.effect()));
    assert_eq!(
        (result.exit_code, result.completion),
        (Some(0), Completion::MayHaveApplied)
    );
}

async fn only_issue(backend: &CliBackend<TokioProcessRunner>) -> RawIssue {
    let snapshot = backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    assert_eq!(snapshot.issues.len(), 1);
    snapshot.issues.into_values().next().unwrap()
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn append_preserves_column_zero_markdown_and_heading_only_comments() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    apply(
        &backend,
        Effect::Create {
            title: "Markdown".into(),
            body: "body".into(),
        },
    )
    .await;
    let id = only_issue(&backend).await.id;
    for text in [
        "before\n# Heading\nafter",
        "# Heading",
        "#",
        "# Heading\r\nnext",
        "before\r\r\n## Heading\r\nafter",
    ] {
        apply(
            &backend,
            Effect::AppendComment {
                issue: id.clone(),
                text: text.into(),
            },
        )
        .await;
        assert_eq!(
            only_issue(&backend).await.comments.last().unwrap().message,
            text
        );
    }
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn retained_envelope_only_body_is_not_an_empty_raw_replacement() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    // Opaque fixture carrier: this adapter neither generates nor validates metadata.
    let carrier = "<!-- issue-tracker-mcp:v1 7b7d -->";
    apply(
        &backend,
        Effect::Create {
            title: "Carrier".into(),
            body: format!("visible\n\n{carrier}"),
        },
    )
    .await;
    let before = only_issue(&backend).await;
    apply(
        &backend,
        Effect::Body {
            comment: before.body.id.clone(),
            body: carrier.into(),
        },
    )
    .await;
    let after = only_issue(&backend).await;
    assert_eq!(
        (after.body.id, after.body.message),
        (before.body.id, carrier.into())
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn binding_rejects_core_worktree_routing_into_another_repository() {
    let selected = Fixture::new(false).await;
    let other = Fixture::new(false).await;
    selected.identity().await;
    other.identity().await;
    let other_backend = other.backend().await;
    let before = other_backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    selected
        .run(
            &selected.git,
            &["config", "core.worktree", other.directory.to_str().unwrap()],
        )
        .await;
    let error = CliBackend::bind(
        &selected.directory,
        Executables::resolve(&selected.git, &selected.git_bug).unwrap(),
        TokioProcessRunner::default(),
        ProcessLimits::default(),
        &Cancellation::default(),
    )
    .await
    .err()
    .expect("inconsistent discovery must not produce a backend");
    assert_eq!(error.kind, FailureKind::RepositoryUnavailable);
    assert_eq!(
        other_backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap(),
        before
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn bound_operations_ignore_later_core_worktree_redirects() {
    let selected = Fixture::new(false).await;
    let other = Fixture::new(false).await;
    selected.identity().await;
    other.identity().await;
    let backend = selected.backend().await;
    let other_backend = other.backend().await;
    let identity = backend
        .selected_identity_id(&Cancellation::default())
        .await
        .unwrap();
    selected
        .run(
            &selected.git,
            &["config", "core.worktree", other.directory.to_str().unwrap()],
        )
        .await;
    apply(
        &backend,
        Effect::Create {
            title: "Selected repository only".into(),
            body: "body".into(),
        },
    )
    .await;
    assert_eq!(
        backend
            .selected_identity_id(&Cancellation::default())
            .await
            .unwrap(),
        identity
    );
    assert_eq!(only_issue(&backend).await.title, "Selected repository only");
    assert!(
        other_backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap()
            .issues
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable linked-worktree metadata writes"]
async fn linked_worktree_shares_tracker_but_pins_its_own_git_routing() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let main = fixture.backend().await;
    apply(
        &main,
        Effect::Create {
            title: "Linked fixture".into(),
            body: "body".into(),
        },
    )
    .await;
    let before = only_issue(&main).await;
    let linked_path = fixture.directory.join("linked");
    fixture
        .run(
            &fixture.git,
            &[
                "worktree",
                "add",
                "--detach",
                linked_path.to_str().unwrap(),
                before.revision.as_str(),
            ],
        )
        .await;
    let linked = CliBackend::bind(
        &linked_path,
        Executables::resolve(&fixture.git, &fixture.git_bug).unwrap(),
        TokioProcessRunner::default(),
        ProcessLimits::default(),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        linked.binding().common_git_dir,
        main.binding().common_git_dir
    );
    assert_ne!(linked.binding().git_dir, main.binding().git_dir);
    assert_eq!(
        linked
            .selected_identity_id(&Cancellation::default())
            .await
            .unwrap(),
        main.selected_identity_id(&Cancellation::default())
            .await
            .unwrap()
    );
    apply(
        &linked,
        Effect::Title {
            issue: before.id.clone(),
            title: "Changed through linked worktree".into(),
        },
    )
    .await;
    assert_eq!(
        only_issue(&main).await.title,
        "Changed through linked worktree"
    );

    let other = Fixture::new(false).await;
    other.identity().await;
    let other_backend = other.backend().await;
    // Fresh fixture only: a changed .git indirection must not redirect an already
    // bound backend, even to another valid repository.
    std::fs::write(
        linked_path.join(".git"),
        format!("gitdir: {}\n", other.directory.join(".git").display()),
    )
    .unwrap();
    apply(
        &linked,
        Effect::Title {
            issue: before.id,
            title: "Still the original tracker".into(),
        },
    )
    .await;
    assert_eq!(only_issue(&main).await.title, "Still the original tracker");
    assert!(
        other_backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap()
            .issues
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn new_messages_preserve_mixed_line_endings_through_the_verified_codec() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    for (index, text) in ["a\r\nb", "a\r\r\nb\rc\nd", "a\r\n\r\nb", "a\r\r\r\nb"]
        .into_iter()
        .enumerate()
    {
        let title = format!("Encoding {index}");
        apply(
            &backend,
            Effect::Create {
                title: title.clone(),
                body: text.into(),
            },
        )
        .await;
        let snapshot = backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap();
        let issue = snapshot
            .issues
            .values()
            .find(|issue| issue.title == title)
            .unwrap();
        assert_eq!(issue.body.message, text);
        apply(
            &backend,
            Effect::AppendComment {
                issue: issue.id.clone(),
                text: text.into(),
            },
        )
        .await;
        let after = backend
            .read_issue(&issue.id, &Cancellation::default())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after.comments[0].message, text);
    }
}

struct LargeRejectedInput(TokioProcessRunner);

impl ProcessRunner for LargeRejectedInput {
    fn run(
        &self,
        mut command: CommandSpec,
        cancel: Cancellation,
    ) -> issue_tracker_mcp::backend::process::ProcessFuture<'_> {
        // Exercise the runner/classifier boundary independently of append's new
        // argument encoding: a native preflight rejection must retain its evidence.
        if command.category == CommandCategory::AppendComment {
            command.stdin = vec![b'x'; 1024 * 1024];
        }
        self.0.run(command, cancel)
    }
}

struct LimitMutationOutput(TokioProcessRunner);

impl ProcessRunner for LimitMutationOutput {
    fn run(
        &self,
        mut command: CommandSpec,
        cancel: Cancellation,
    ) -> issue_tracker_mcp::backend::process::ProcessFuture<'_> {
        if command.category == CommandCategory::Create {
            command.limits.stdout_bytes = 1;
        }
        self.0.run(command, cancel)
    }
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn lost_creation_output_preserves_uncertainty_without_replaying() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = CliBackend::bind(
        &fixture.directory,
        Executables::resolve(&fixture.git, &fixture.git_bug).unwrap(),
        LimitMutationOutput(TokioProcessRunner::default()),
        ProcessLimits::default(),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let prepared = backend
        .prepare_effect(Effect::Create {
            title: "Lost output".into(),
            body: "body".into(),
        })
        .unwrap();
    let error = backend
        .apply_effect(&prepared, &Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::OutputLimit, Completion::MayHaveApplied)
    );
    let snapshot = backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    assert_eq!(snapshot.issues.len(), 1);
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn missing_identity_and_empty_tracker_do_not_trigger_initialization_or_adoption() {
    let fixture = Fixture::new(false).await;
    let backend = fixture.backend().await;
    let snapshot = backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    assert!(snapshot.issues.is_empty());
    assert!(snapshot.identities.is_empty());
    assert!(snapshot.selected_identity.is_none());
    assert_eq!(
        backend.binding().common_git_dir,
        fixture.directory.join(".git")
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn bare_repository_binding_has_no_worktree() {
    let fixture = Fixture::new(true).await;
    let backend = fixture.backend().await;
    assert_eq!(
        (
            &backend.binding().worktree,
            &backend.binding().common_git_dir
        ),
        (&None, &fixture.directory)
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn primitive_round_trips_preserve_raw_records_and_single_parent_revisions() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    let cancel = Cancellation::default();
    let marker = "<!-- issue-tracker-mcp:v1 7b7d -->";
    apply(
        &backend,
        Effect::Create {
            title: " \u{2003}--title=literal \n".into(),
            body: format!(" \n--body\r\n\n{marker}\n "),
        },
    )
    .await;
    let mut before = only_issue(&backend).await;
    assert_eq!(before.title, "--title=literal");
    assert_eq!(before.body.message, format!("--body\r\n\n{marker}"));
    assert_ne!(before.id.as_str(), before.body.id.as_str());
    assert_eq!(
        backend
            .revision_chain(None, &before.revision, &cancel)
            .await
            .unwrap(),
        vec![RevisionParents {
            revision: before.revision.clone(),
            parents: Vec::new()
        }]
    );
    let first_revision = before.revision.clone();
    let issue_id = before.id.clone();
    let body_id = before.body.id.clone();
    let effects = vec![
        Effect::Title {
            issue: issue_id.clone(),
            title: " \t--edited title \n".into(),
        },
        Effect::Body {
            comment: body_id.clone(),
            body: format!(" \tupdated\r\n\n{marker}\n "),
        },
        Effect::AppendComment {
            issue: issue_id.clone(),
            text: " \n--first comment\r\n ".into(),
        },
        Effect::AddLabels {
            issue: issue_id.clone(),
            labels: vec!["--leading".into(), "ordinary".into()],
        },
        Effect::RemoveLabels {
            issue: issue_id.clone(),
            labels: vec!["ordinary".into()],
        },
        Effect::Status {
            issue: issue_id.clone(),
            status: NativeStatus::Closed,
        },
        Effect::Status {
            issue: issue_id.clone(),
            status: NativeStatus::Open,
        },
    ];
    for effect in effects {
        let prepared = backend.prepare_effect(effect).unwrap();
        backend.apply_effect(&prepared, &cancel).await.unwrap();
        let after = only_issue(&backend).await;
        assert_eq!(
            backend
                .revision_chain(Some(&before.revision), &after.revision, &cancel)
                .await
                .unwrap(),
            vec![RevisionParents {
                revision: after.revision.clone(),
                parents: vec![before.revision.clone()]
            }]
        );
        match prepared.effect() {
            Effect::Title { title, .. } => assert_eq!(&after.title, title),
            Effect::Body { body, .. } => assert_eq!(&after.body.message, body),
            Effect::AppendComment { text, .. } => {
                assert_eq!(&after.comments.last().unwrap().message, text)
            }
            Effect::AddLabels { labels, .. } => assert_eq!(&after.labels, labels),
            Effect::RemoveLabels { .. } => assert_eq!(after.labels, vec!["--leading"]),
            Effect::Status { status, .. } => assert_eq!(&after.status, status),
            _ => unreachable!(),
        }
        assert_eq!(&after.body.id, &body_id);
        before = after;
    }
    let comment_id = before.comments[0].id.clone();
    let replacement = format!(" \t edited comment \r\n\n{marker}\n ");
    apply(
        &backend,
        Effect::EditComment {
            comment: comment_id.clone(),
            text: replacement.clone(),
        },
    )
    .await;
    let after = only_issue(&backend).await;
    assert_eq!(
        (&after.comments[0].id, &after.comments[0].message),
        (&comment_id, &replacement)
    );
    assert_eq!(
        (after.comments[0].created.clone(), after.comments[0].edited),
        (None, None)
    );
    assert_eq!(
        backend
            .revision_chain(Some(&before.revision), &after.revision, &cancel)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        backend
            .is_ancestor(&first_revision, &after.revision, &cancel)
            .await
            .unwrap()
    );
    assert!(
        !backend
            .is_ancestor(&after.revision, &first_revision, &cancel)
            .await
            .unwrap()
    );
    let resolved = backend
        .resolve_commit(
            &CommitInput::parse(&after.revision.as_str()[..7]).unwrap(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(resolved, Resolution::Found(after.revision.clone()));
    let missing = backend
        .resolve_branch(
            &BranchName::parse("refs/heads/nonexistent").unwrap(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(missing, Resolution::Missing);
    let tree = fixture
        .run(
            &fixture.git,
            &[
                "--no-pager",
                "rev-parse",
                &format!("{}^{{tree}}", after.revision),
            ],
        )
        .await;
    let tree = String::from_utf8(tree.stdout).unwrap();
    assert!(
        matches!(backend.resolve_commit(&CommitInput::parse(tree.trim()).unwrap(), &cancel).await.unwrap(), Resolution::WrongType { object_type, .. } if object_type == "tree")
    );
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn empty_creation_is_supported_but_empty_raw_edit_is_explicitly_unrepresentable() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    apply(
        &backend,
        Effect::Create {
            title: "Empty body".into(),
            body: " \n ".into(),
        },
    )
    .await;
    let before = only_issue(&backend).await;
    assert_eq!(before.body.message, "");
    apply(
        &backend,
        Effect::Body {
            comment: before.body.id.clone(),
            body: " \n ".into(),
        },
    )
    .await;
    assert_eq!(only_issue(&backend).await.body.message, " \n ");
    let unchanged = only_issue(&backend).await;
    let native = fixture
        .run(
            &fixture.git_bug,
            &[
                "bug",
                "comment",
                "edit",
                before.body.id.as_str(),
                "--non-interactive",
                "--message=",
            ],
        )
        .await;
    assert_eq!(
        native.stderr,
        b"No message given. Use -m or -F option to specify a message. Aborting.\n"
    );
    assert_eq!(only_issue(&backend).await.revision, unchanged.revision);
    let error = backend
        .prepare_effect(Effect::Body {
            comment: before.body.id,
            body: String::new(),
        })
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::UnsupportedInput, Completion::NotStarted)
    );
    assert_eq!(only_issue(&backend).await.body.message, " \n ");
}

#[tokio::test]
#[ignore = "requires installed git-bug v0.11.0 and disposable Git metadata writes"]
async fn native_lock_contention_is_specific_and_not_retried() {
    let fixture = Fixture::new(false).await;
    fixture.identity().await;
    let backend = fixture.backend().await;
    apply(
        &backend,
        Effect::Create {
            title: "Lock fixture".into(),
            body: "body".into(),
        },
    )
    .await;
    let before = only_issue(&backend).await;
    let large_input = CliBackend::bind(
        &fixture.directory,
        Executables::resolve(&fixture.git, &fixture.git_bug).unwrap(),
        LargeRejectedInput(TokioProcessRunner::default()),
        ProcessLimits {
            timeout: Duration::from_secs(5),
            ..ProcessLimits::default()
        },
        &Cancellation::default(),
    )
    .await
    .unwrap();
    // The native command holds its lock while waiting for stdin. kill_on_drop and
    // bounded waits ensure the fixture never leaves an indefinitely running helper.
    let mut holder = tokio::process::Command::new(&fixture.git_bug)
        .args([
            "bug",
            "comment",
            "new",
            before.id.as_str(),
            "--non-interactive",
            "--file=-",
        ])
        .current_dir(&fixture.directory)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let cancel = Cancellation::default();
    let holder_pid = holder.id().unwrap().to_string();
    let lock_path = fixture.directory.join(".git/git-bug/lock");
    // Do not race a CLI polling read against the holder's initial lock attempt.
    let lock_result = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if std::fs::read_to_string(&lock_path).is_ok_and(|pid| pid == holder_pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    let mutation_error = if lock_result.is_ok() {
        let effect = backend
            .prepare_effect(Effect::Title {
                issue: before.id.clone(),
                title: "not written".into(),
            })
            .unwrap();
        Some(backend.apply_effect(&effect, &cancel).await.unwrap_err())
    } else {
        None
    };
    let large_error = if lock_result.is_ok() {
        let effect = large_input
            .prepare_effect(Effect::AppendComment {
                issue: before.id.clone(),
                text: "not written".into(),
            })
            .unwrap();
        Some(
            large_input
                .apply_effect(&effect, &cancel)
                .await
                .unwrap_err(),
        )
    } else {
        None
    };
    holder.start_kill().unwrap();
    tokio::time::timeout(Duration::from_secs(3), holder.wait())
        .await
        .unwrap()
        .unwrap();
    lock_result.expect("native lock was not acquired");
    let error = mutation_error.unwrap();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Locked, Completion::NotStarted)
    );
    let large_error = large_error.unwrap();
    assert_eq!(
        (large_error.kind, large_error.evidence.completion),
        (FailureKind::Locked, Completion::NotStarted)
    );
    assert_eq!(large_error.evidence.exit_code, Some(1));
    assert!(large_error.evidence.stdout_complete && large_error.evidence.stderr_complete);
    let after = only_issue(&backend).await;
    assert_eq!(after.revision, before.revision);
}
