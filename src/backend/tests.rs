use std::{collections::VecDeque, sync::Mutex};

use serde_json::json;

use super::*;
use process::ProcessFuture;

const ISSUE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMENT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const IDENTITY: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const REV: &str = "dddddddddddddddddddddddddddddddddddddddd";
const NEXT: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[derive(Default)]
struct FakeRunner {
    results: Mutex<VecDeque<BackendResult<InvocationEvidence>>>,
    calls: Mutex<Vec<CommandSpec>>,
}

impl FakeRunner {
    fn with(outputs: Vec<InvocationEvidence>) -> Self {
        Self {
            results: Mutex::new(outputs.into_iter().map(Ok).collect()),
            ..Self::default()
        }
    }
}

impl ProcessRunner for FakeRunner {
    fn run(&self, command: CommandSpec, _: Cancellation) -> ProcessFuture<'_> {
        self.calls.lock().unwrap().push(command.clone());
        let result = self
            .results
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected fake command")
            .map(|mut output| {
                output.category = command.category;
                if command.category.is_mutation() && output.spawned {
                    output.completion = Completion::MayHaveApplied;
                }
                output
            });
        Box::pin(async move { result })
    }
}

fn output(stdout: &str) -> InvocationEvidence {
    InvocationEvidence {
        spawned: true,
        exit_code: Some(0),
        stdout: stdout.as_bytes().into(),
        stdout_complete: true,
        stderr_complete: true,
        ..InvocationEvidence::not_started(CommandCategory::ReadIssues)
    }
}

fn commit_object(revision: &str, parents: &[&str]) -> InvocationEvidence {
    let mut object = format!("tree {}\n", "f".repeat(40));
    for parent in parents {
        object.push_str(&format!("parent {parent}\n"));
    }
    object.push_str("\ncommit message is not interpreted\n");
    output(&format!("{revision} commit {}\n{object}\n", object.len()))
}

fn failed(stderr: &str) -> InvocationEvidence {
    InvocationEvidence {
        exit_code: Some(1),
        stderr: stderr.as_bytes().into(),
        ..output("")
    }
}

fn backend(outputs: Vec<InvocationEvidence>) -> CliBackend<FakeRunner> {
    let directory = std::env::current_dir().unwrap();
    CliBackend {
        runner: FakeRunner::with(outputs),
        executables: Executables {
            git: directory.join("fake-git"),
            git_bug: directory.join("fake-git-bug"),
        },
        binding: RepositoryBinding {
            common_git_dir: directory.clone(),
            git_dir: directory.clone(),
            worktree: Some(directory.clone()),
            directory,
            object_id_digits: 40,
        },
        limits: ProcessLimits::default(),
    }
}

fn create() -> Effect {
    Effect::Create {
        title: "title".into(),
        body: "body".into(),
    }
}
fn issue_id() -> IssueId {
    IssueId::parse(ISSUE).unwrap()
}
fn comment_id() -> CommentId {
    CommentId::parse(COMMENT).unwrap()
}

fn refs(revision: &str) -> InvocationEvidence {
    output(&format!(
        "refs/bugs/{ISSUE} {revision}\nrefs/identities/{IDENTITY} {REV}\n"
    ))
}

fn identity() -> serde_json::Value {
    json!({"id": IDENTITY, "name": "Author", "login": "author"})
}

fn issue_json() -> serde_json::Value {
    json!({"id":ISSUE, "title":"--raw title", "status":"open", "labels":null,
        "create_time":{"timestamp":1,"time":"1970-01-01T00:00:01Z"},
        "edit_time":{"timestamp":2,"time":"1970-01-01T00:00:02Z"},
        "author":identity(), "metadata":{"retained":"value"},
        "comments":[{"id":COMMENT,"author":identity(),"message":" \tBody\r\n\n<!-- issue-tracker-mcp:v1 7b7d -->\n"},
            {"id":"f".repeat(64),"author":identity(),"message":" second "}]})
}

fn read_attempt(before: &str, after: &str, record: serde_json::Value) -> Vec<InvocationEvidence> {
    vec![
        refs(before),
        output(IDENTITY),
        output(&json!([identity()]).to_string()),
        output(&json!([{"id":ISSUE}]).to_string()),
        output(&record.to_string()),
        output(IDENTITY),
        refs(after),
    ]
}

#[test]
fn unsupported_empty_edits_fail_before_spawn_instead_of_succeeding_without_writing() {
    let backend = backend(vec![]);
    for effect in [
        Effect::Body {
            comment: comment_id(),
            body: String::new(),
        },
        Effect::EditComment {
            comment: comment_id(),
            text: String::new(),
        },
    ] {
        let error = backend.prepare_effect(effect).unwrap_err();
        assert_eq!(
            (error.kind, error.evidence.completion),
            (FailureKind::UnsupportedInput, Completion::NotStarted)
        );
    }
}

#[tokio::test]
async fn new_message_encoding_is_distinct_from_preserving_edit_encoding() {
    let backend = backend(vec![output(""), output(""), output("")]);
    let text = "a\r\nb\r\r\nc\rd\ne";
    for effect in [
        Effect::Create {
            title: "title".into(),
            body: text.into(),
        },
        Effect::AppendComment {
            issue: issue_id(),
            text: text.into(),
        },
        Effect::EditComment {
            comment: comment_id(),
            text: text.into(),
        },
    ] {
        let prepared = backend.prepare_effect(effect).unwrap();
        backend
            .apply_effect(&prepared, &Cancellation::default())
            .await
            .unwrap();
    }
    let calls = backend.runner.calls.lock().unwrap();
    assert_eq!(
        calls[0].args.last().unwrap(),
        "--message=a\r\r\nb\r\r\r\nc\rd\ne"
    );
    assert_eq!(
        calls[1].args.last().unwrap(),
        "--message=a\r\r\nb\r\r\r\nc\rd\ne"
    );
    assert!(calls[1].stdin.is_empty());
    assert_eq!(
        calls[2].args.last().unwrap(),
        "--message=a\r\nb\r\r\nc\rd\ne"
    );
}

#[test]
fn append_preflights_encoded_argument_size_without_stdin_fallback() {
    let backend = backend(vec![]);
    for text in [
        "x".repeat(64 * 1024),
        format!("a{}b", "\r\n".repeat(22_000)),
    ] {
        let error = backend
            .prepare_effect(Effect::AppendComment {
                issue: issue_id(),
                text,
            })
            .unwrap_err();
        assert_eq!(
            (error.kind, error.evidence.completion),
            (FailureKind::InvalidInput, Completion::NotStarted)
        );
    }
}

#[tokio::test]
async fn only_complete_definitive_lock_rejection_overrides_stdin_failure() {
    let lock =
        "Error: the repository you want to access is already locked by the process pid 123\n";
    for case in [
        "complete",
        "incomplete_stdout",
        "incomplete_stderr",
        "limited",
        "unknown",
        "timeout",
        "io",
    ] {
        let backend = backend(vec![]);
        let mut evidence = failed(if case == "unknown" {
            "unknown failure\n"
        } else {
            lock
        });
        evidence.category = CommandCategory::AppendComment;
        evidence.completion = Completion::MayHaveApplied;
        if case == "incomplete_stdout" {
            evidence.stdout_complete = false;
        }
        if case == "incomplete_stderr" {
            evidence.stderr_complete = false;
        }
        if case == "limited" {
            evidence.stderr_limited = true;
        }
        let kind = match case {
            "timeout" => FailureKind::Timeout,
            "io" => FailureKind::Io,
            _ => FailureKind::StdinFailed,
        };
        backend
            .runner
            .results
            .lock()
            .unwrap()
            .push_back(Err(failure(kind, "input failed", evidence)));
        let prepared = backend
            .prepare_effect(Effect::AppendComment {
                issue: issue_id(),
                text: "comment".into(),
            })
            .unwrap();
        let error = backend
            .apply_effect(&prepared, &Cancellation::default())
            .await
            .unwrap_err();
        let expected = if case == "complete" {
            (FailureKind::Locked, Completion::NotStarted)
        } else {
            (kind, Completion::MayHaveApplied)
        };
        assert_eq!((error.kind, error.evidence.completion), expected, "{case}");
    }
}

#[test]
fn preflight_accounts_for_new_message_encoding_expansion() {
    let backend = backend(vec![]);
    let body = format!("a{}b", "\r\n".repeat(22_000));
    assert_eq!(
        backend
            .prepare_effect(Effect::Create {
                title: "title".into(),
                body
            })
            .unwrap_err()
            .kind,
        FailureKind::InvalidInput
    );
}

#[tokio::test]
async fn identity_ref_changes_invalidate_an_otherwise_equal_read() {
    let mut first = read_attempt(REV, REV, issue_json());
    first[6] = output(&format!(
        "refs/bugs/{ISSUE} {REV}\nrefs/identities/{IDENTITY} {NEXT}\n"
    ));
    first.extend(read_attempt(REV, REV, issue_json()));
    let backend = backend(first);
    assert_eq!(
        backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap()
            .read_attempts,
        2
    );
}

#[tokio::test]
async fn selected_identity_changes_are_checked_separately_from_ref_maps() {
    let mut first = read_attempt(REV, REV, issue_json());
    first[5] = failed(NO_IDENTITY);
    first.extend(read_attempt(REV, REV, issue_json()));
    let backend = backend(first);
    assert_eq!(
        backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap()
            .read_attempts,
        2
    );
}

#[tokio::test]
async fn a_disappearing_issue_can_retry_a_failed_materialization() {
    let mut first = read_attempt(REV, REV, issue_json());
    first[4] = failed("Error: unknown entity\n");
    first[6] = output(&format!("refs/identities/{IDENTITY} {REV}\n"));
    let identity_refs = format!("refs/identities/{IDENTITY} {REV}\n");
    first.extend([
        output(&identity_refs),
        output(IDENTITY),
        output(&json!([identity()]).to_string()),
        output("[]"),
        output(IDENTITY),
        output(&identity_refs),
    ]);
    let backend = backend(first);
    assert!(
        backend
            .read_issue(&issue_id(), &Cancellation::default())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn snapshot_reads_do_not_retry_native_lock_failures() {
    let mut first = read_attempt(REV, REV, issue_json());
    first[4] = failed(
        "Error: the repository you want to access is already locked by the process pid 123\n",
    );
    let backend = backend(first);
    assert_eq!(
        backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Locked
    );
    assert_eq!(backend.runner.calls.lock().unwrap().len(), 5);
}

#[tokio::test]
async fn binding_keeps_worktree_and_common_git_directory_distinct() {
    let directory = std::env::current_dir().unwrap().canonicalize().unwrap();
    let worktree = directory.join("src").canonicalize().unwrap();
    let backend = backend(vec![
        output("git-bug v0.11.0 build\n"),
        output(&format!("{}\n", worktree.display())),
        output(&format!("{}\n", directory.display())),
        output("false\n"),
        output(&format!("{}\n", worktree.display())),
        output(&format!("{}\n", worktree.display())),
        output(&format!("{}\n", directory.display())),
        output("sha1\n"),
        failed(NO_IDENTITY),
    ]);
    let bound = CliBackend::bind(
        &directory,
        backend.executables,
        backend.runner,
        backend.limits,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            bound.binding.directory.clone(),
            bound.binding.worktree.clone(),
            bound.binding.common_git_dir.clone()
        ),
        (worktree.clone(), Some(worktree.clone()), directory.clone())
    );
    assert_eq!(
        bound.runner.calls.lock().unwrap().last().unwrap().cwd,
        directory
    );
}

#[tokio::test]
async fn malformed_or_unsupported_version_fails_before_repository_commands() {
    for version in ["git-bug v0.12.0 build", "", "git-bug v0.11.00 build"] {
        let backend = backend(vec![output(version)]);
        let result = CliBackend::bind(
            &backend.binding.directory,
            backend.executables,
            backend.runner,
            backend.limits,
            &Cancellation::default(),
        )
        .await;
        assert_eq!(result.err().unwrap().kind, FailureKind::UnsupportedVersion);
    }
}

#[tokio::test]
async fn branch_lookup_checks_exact_name_not_for_each_ref_prefix() {
    let backend = backend(vec![output(&format!("refs/heads/main/child {REV}\n"))]);
    assert_eq!(
        backend
            .resolve_branch(
                &BranchName::parse("refs/heads/main").unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap(),
        Resolution::Missing
    );
}

#[tokio::test]
async fn full_branch_lookup_returns_a_typed_commit() {
    let backend = backend(vec![
        output(&format!("refs/heads/main {REV}\n")),
        output(&format!("{REV} commit\n")),
    ]);
    assert_eq!(
        backend
            .resolve_branch(
                &BranchName::parse("refs/heads/main").unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap(),
        Resolution::Found(GitRevision::parse(REV).unwrap())
    );
}

#[tokio::test]
async fn revision_chain_orders_children_oldest_first_excluding_base() {
    let backend = backend(vec![
        output(&format!("{NEXT} commit\n")),
        output(&format!("{REV} commit\n")),
        commit_object(NEXT, &[REV]),
    ]);
    assert_eq!(
        backend
            .revision_chain(
                Some(&GitRevision::parse(REV).unwrap()),
                &GitRevision::parse(NEXT).unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap(),
        vec![RevisionParents {
            revision: GitRevision::parse(NEXT).unwrap(),
            parents: vec![GitRevision::parse(REV).unwrap()]
        }]
    );
}

#[tokio::test]
async fn ancestry_command_failure_is_not_false() {
    let backend = backend(vec![
        output(&format!("{REV} commit\n")),
        output(&format!("{NEXT} commit\n")),
        failed("fatal: object database unreadable\n"),
    ]);
    assert_eq!(
        backend
            .is_ancestor(
                &GitRevision::parse(REV).unwrap(),
                &GitRevision::parse(NEXT).unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::CommandFailed
    );
}

#[tokio::test]
async fn git_errors_are_not_classified_as_native_git_bug_locks() {
    let backend = backend(vec![failed(
        "Error: the repository you want to access is already locked by the process pid 123\n",
    )]);
    assert_eq!(
        backend
            .read_refs(&Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::CommandFailed
    );
}

#[tokio::test]
async fn sha256_object_revisions_do_not_change_entity_id_rules() {
    let revision = "d".repeat(64);
    let mut backend = backend(vec![output(&format!("refs/bugs/{ISSUE} {revision}\n"))]);
    backend.binding.object_id_digits = 64;
    assert_eq!(
        backend
            .read_refs(&Cancellation::default())
            .await
            .unwrap()
            .issues[&issue_id()]
            .as_str(),
        revision
    );
}

#[test]
fn create_arguments_protect_leading_options_without_stdin_fallback() {
    let backend = backend(vec![]);
    let effect = backend
        .prepare_effect(Effect::Create {
            title: " --title=other ".into(),
            body: " \u{2003}--body\r\n ".into(),
        })
        .unwrap();
    assert_eq!(
        effect.effect(),
        &Effect::Create {
            title: "--title=other".into(),
            body: "--body".into()
        }
    );
}

#[tokio::test]
async fn invocation_uses_bound_cwd_array_arguments_and_closed_input_contract() {
    let backend = backend(vec![output("ignored created output")]);
    let effect = backend
        .prepare_effect(Effect::Create {
            title: "--help".into(),
            body: "--body".into(),
        })
        .unwrap();
    backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap();
    let calls = backend.runner.calls.lock().unwrap();
    assert_eq!(
        calls[0].args,
        strings(&[
            "bug",
            "new",
            "--non-interactive",
            "--title=--help",
            "--message=--body"
        ])
    );
    assert_eq!(calls[0].cwd, backend.binding.directory);
    assert!(calls[0].stdin.is_empty());
}

#[tokio::test]
async fn append_uses_normalized_message_argument_not_stripping_stdin_path() {
    let backend = backend(vec![output("")]);
    let effect = backend
        .prepare_effect(Effect::AppendComment {
            issue: issue_id(),
            text: " \n--message=literal\r\n ".into(),
        })
        .unwrap();
    backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap();
    let calls = backend.runner.calls.lock().unwrap();
    assert_eq!(
        (&calls[0].args, &calls[0].stdin),
        (
            &strings(&[
                "bug",
                "comment",
                "new",
                ISSUE,
                "--non-interactive",
                "--message=--message=literal"
            ]),
            &Vec::new()
        )
    );
}

#[tokio::test]
async fn body_edit_uses_actual_comment_id_and_preserves_whitespace() {
    let backend = backend(vec![output("")]);
    let effect = backend
        .prepare_effect(Effect::Body {
            comment: comment_id(),
            body: " \tbody\r\n ".into(),
        })
        .unwrap();
    backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        backend.runner.calls.lock().unwrap()[0].args,
        strings(&[
            "bug",
            "comment",
            "edit",
            COMMENT,
            "--non-interactive",
            "--message= \tbody\r\n "
        ])
    );
}

#[tokio::test]
async fn label_set_is_one_command_with_option_delimiter() {
    let backend = backend(vec![output("")]);
    let effect = backend
        .prepare_effect(Effect::AddLabels {
            issue: issue_id(),
            labels: vec!["z".into(), "--help".into(), "z".into()],
        })
        .unwrap();
    backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        backend.runner.calls.lock().unwrap()[0].args,
        strings(&["bug", "label", "new", ISSUE, "--", "--help", "z"])
    );
}

#[tokio::test]
async fn reopening_uses_native_open_command() {
    let backend = backend(vec![output("")]);
    let effect = backend
        .prepare_effect(Effect::Status {
            issue: issue_id(),
            status: NativeStatus::Open,
        })
        .unwrap();
    backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        backend.runner.calls.lock().unwrap()[0].args,
        strings(&["bug", "status", "open", ISSUE])
    );
}

#[test]
fn size_rejection_happens_before_any_spawn() {
    let backend = backend(vec![]);
    let error = backend
        .prepare_effect(Effect::Body {
            comment: comment_id(),
            body: "x".repeat(process::MAX_ARGUMENT_BYTES),
        })
        .unwrap_err();
    assert_eq!(
        (
            error.kind,
            error.evidence.completion,
            backend.runner.calls.lock().unwrap().len()
        ),
        (FailureKind::InvalidInput, Completion::NotStarted, 0)
    );
}

#[test]
fn per_argument_limit_includes_prefix_and_terminator() {
    let backend = backend(vec![]);
    let limit = process::MAX_ARGUMENT_BYTES - "--message=".len() - 1;
    assert!(
        backend
            .prepare_effect(Effect::Body {
                comment: comment_id(),
                body: "x".repeat(limit)
            })
            .is_ok()
    );
    assert!(
        backend
            .prepare_effect(Effect::Body {
                comment: comment_id(),
                body: "x".repeat(limit + 1)
            })
            .is_err()
    );
}

#[test]
fn vector_limit_is_independent_of_individual_arguments() {
    let backend = backend(vec![]);
    let labels = (0..3)
        .map(|i| format!("{i}{}", "x".repeat(50_000)))
        .collect();
    assert_eq!(
        backend
            .prepare_effect(Effect::AddLabels {
                issue: issue_id(),
                labels
            })
            .unwrap_err()
            .kind,
        FailureKind::InvalidInput
    );
}

#[test]
fn nul_is_rejected_in_all_input_channels() {
    let backend = backend(vec![]);
    for effect in [
        Effect::Create {
            title: "x".into(),
            body: "\0".into(),
        },
        Effect::AppendComment {
            issue: issue_id(),
            text: "\0".into(),
        },
        Effect::EditComment {
            comment: comment_id(),
            text: "\0".into(),
        },
        Effect::AddLabels {
            issue: issue_id(),
            labels: vec!["\0".into()],
        },
    ] {
        assert_eq!(
            backend.prepare_effect(effect).unwrap_err().kind,
            FailureKind::InvalidInput
        );
    }
}

#[test]
fn empty_body_is_not_an_empty_title_or_append() {
    let backend = backend(vec![]);
    assert!(
        backend
            .prepare_effect(Effect::Create {
                title: "title".into(),
                body: "".into()
            })
            .is_ok()
    );
    assert!(
        backend
            .prepare_effect(Effect::Create {
                title: "\n".into(),
                body: "".into()
            })
            .is_err()
    );
    assert!(
        backend
            .prepare_effect(Effect::AppendComment {
                issue: issue_id(),
                text: "\n".into()
            })
            .is_err()
    );
}

#[tokio::test]
async fn known_native_lock_is_not_started() {
    let backend = backend(vec![failed(
        "Error: the repository you want to access is already locked by the process pid 123\n",
    )]);
    let effect = backend.prepare_effect(create()).unwrap();
    let error = backend
        .apply_effect(&effect, &Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Locked, Completion::NotStarted)
    );
}

#[tokio::test]
async fn arbitrary_errors_are_not_classified_by_substrings_or_retried() {
    for text in [
        "not found",
        "locked",
        "Error: the repository you want to access is already locked by the process pid invalid\n",
        "other error: No identity is set.\n",
    ] {
        let backend = backend(vec![failed(text)]);
        let effect = backend.prepare_effect(create()).unwrap();
        let error = backend
            .apply_effect(&effect, &Cancellation::default())
            .await
            .unwrap_err();
        assert_eq!(
            (
                error.kind,
                error.evidence.completion,
                backend.runner.calls.lock().unwrap().len()
            ),
            (FailureKind::CommandFailed, Completion::MayHaveApplied, 1)
        );
        assert_eq!(error.evidence.stderr, text.as_bytes());
    }
}

#[tokio::test]
async fn successful_mutation_is_only_execution_evidence() {
    let backend = backend(vec![output("1234567 created\n")]);
    let effect = backend.prepare_effect(create()).unwrap();
    assert_eq!(
        backend
            .apply_effect(&effect, &Cancellation::default())
            .await
            .unwrap()
            .completion,
        Completion::MayHaveApplied
    );
}

#[tokio::test]
async fn no_selected_identity_is_explicit_absence_without_adoption() {
    let backend = backend(vec![failed(&format!("Building cache... \n{NO_IDENTITY}"))]);
    assert_eq!(
        backend
            .selected_identity_id(&Cancellation::default())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn checked_read_preserves_full_ids_raw_body_and_order_with_unknown_metadata() {
    let backend = backend(read_attempt(REV, REV, issue_json()));
    let snapshot = backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    let issue = &snapshot.issues[&issue_id()];
    assert_eq!(
        issue.body.message,
        " \tBody\r\n\n<!-- issue-tracker-mcp:v1 7b7d -->\n"
    );
    assert_eq!(issue.body.id, comment_id());
    assert_eq!(issue.comments[0].message, " second ");
    assert_eq!(
        (issue.comments[0].created.clone(), issue.comments[0].edited),
        (None, None)
    );
    assert_eq!(issue.revision.as_str(), REV);
    assert_eq!(issue.native_fields["metadata"], json!({"retained":"value"}));
}

#[tokio::test]
async fn changed_ref_retries_then_returns_the_new_revision() {
    let mut outputs = read_attempt(REV, NEXT, issue_json());
    outputs.extend(read_attempt(NEXT, NEXT, issue_json()));
    let backend = backend(outputs);
    let snapshot = backend
        .read_snapshot(&Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        (
            snapshot.read_attempts,
            snapshot.issues[&issue_id()].revision.as_str()
        ),
        (2, NEXT)
    );
}

#[tokio::test]
async fn continual_churn_stops_after_two_retries() {
    let outputs = (0..3)
        .flat_map(|_| read_attempt(REV, NEXT, issue_json()))
        .collect();
    let backend = backend(outputs);
    assert_eq!(
        backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Conflict
    );
    assert_eq!(backend.runner.calls.lock().unwrap().len(), 21);
}

#[tokio::test]
async fn invalid_materialization_is_not_silently_truncated_or_retried_when_refs_match() {
    let mut malformed = issue_json();
    malformed["comments"] = json!([]);
    let backend = backend(read_attempt(REV, REV, malformed));
    assert_eq!(
        backend
            .read_snapshot(&Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidOutput
    );
}

#[test]
fn malformed_json_utf8_ids_status_and_duplicate_comments_are_rejected() {
    let identities = [(
        IdentityId::parse(IDENTITY).unwrap(),
        serde_json::from_value(identity()).unwrap(),
    )]
    .into_iter()
    .collect();
    for field in ["id", "status", "comments"] {
        let mut record = issue_json();
        record[field] = match field {
            "id" => json!("abc1234"),
            "status" => json!("unknown"),
            _ => json!([record["comments"][0].clone(), record["comments"][0].clone()]),
        };
        assert!(
            decode::issue(
                &output(&record.to_string()),
                &issue_id(),
                &GitRevision::parse(REV).unwrap(),
                &identities
            )
            .is_err()
        );
    }
    assert!(decode::json::<serde_json::Value>(&output("{\"partial\":")).is_err());
    let mut bad = output("");
    bad.stdout = vec![255];
    assert!(decode::text(&bad).is_err());
}

#[tokio::test]
async fn refs_reject_non_full_entity_names_before_building_further_commands() {
    let backend = backend(vec![output(&format!("refs/bugs/abc1234 {REV}\n"))]);
    assert_eq!(
        backend
            .read_refs(&Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidOutput
    );
}

#[tokio::test]
async fn commit_resolution_preserves_ambiguity() {
    let backend = backend(vec![output(&format!("{REV}\n{NEXT}\n"))]);
    assert_eq!(
        backend
            .resolve_commit(
                &CommitInput::parse("ddddddd").unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap(),
        Resolution::Ambiguous(vec![
            GitRevision::parse(REV).unwrap(),
            GitRevision::parse(NEXT).unwrap()
        ])
    );
}

#[tokio::test]
async fn commit_resolution_does_not_peel_a_wrong_type() {
    let backend = backend(vec![
        output(&format!("{REV}\n")),
        output(&format!("{REV} tag\n")),
    ]);
    assert_eq!(
        backend
            .resolve_commit(&CommitInput::parse(REV).unwrap(), &Cancellation::default())
            .await
            .unwrap(),
        Resolution::WrongType {
            revision: GitRevision::parse(REV).unwrap(),
            object_type: "tag".into()
        }
    );
}

#[test]
fn git_inputs_reject_revision_syntax_options_and_invalid_branch_names() {
    for value in ["main~1", "HEAD", "--help", "abc123", "aaaaaaa^{commit}"] {
        assert!(CommitInput::parse(value).is_err());
    }
    for value in [
        "main",
        "refs/heads/",
        "refs/heads/../x",
        "refs/heads/x.lock",
        "refs/heads/x@{1}",
        "refs/heads/a b",
        "refs/heads/a\\b",
    ] {
        assert!(BranchName::parse(value).is_err());
    }
}

#[tokio::test]
async fn missing_objects_are_not_false_ancestry() {
    let backend = backend(vec![output(&format!("{REV} missing\n"))]);
    let revision = GitRevision::parse(REV).unwrap();
    assert_eq!(
        backend
            .is_ancestor(&revision, &revision, &Cancellation::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::MissingObject
    );
}

#[tokio::test]
async fn revision_chain_distinguishes_a_missing_intermediate_parent() {
    let backend = backend(vec![
        output(&format!("{NEXT} commit\n")),
        commit_object(NEXT, &[REV]),
        output(&format!("{REV} missing\n")),
    ]);
    assert_eq!(
        backend
            .revision_chain(
                None,
                &GitRevision::parse(NEXT).unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::MissingObject
    );
}

#[tokio::test]
async fn revision_chain_rejects_truncated_batch_objects() {
    let backend = backend(vec![
        output(&format!("{NEXT} commit\n")),
        output(&format!("{NEXT} commit 100\nshort\n")),
    ]);
    assert_eq!(
        backend
            .revision_chain(
                None,
                &GitRevision::parse(NEXT).unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidOutput
    );
}

#[tokio::test]
async fn revision_chain_bounds_aggregate_output() {
    let mut backend = backend(vec![
        output(&format!("{NEXT} commit\n")),
        commit_object(NEXT, &[REV]),
    ]);
    backend.limits.stdout_bytes = 10;
    assert_eq!(
        backend
            .revision_chain(
                None,
                &GitRevision::parse(NEXT).unwrap(),
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::OutputLimit
    );
}

#[tokio::test]
async fn revision_chain_distinguishes_merge_and_non_ancestor() {
    let base = GitRevision::parse(REV).unwrap();
    let tip = GitRevision::parse(NEXT).unwrap();
    for (parents, kind) in [
        (
            vec![REV, "ffffffffffffffffffffffffffffffffffffffff"],
            FailureKind::NonLinearHistory,
        ),
        (vec![], FailureKind::NotAncestor),
    ] {
        let backend = backend(vec![
            output(&format!("{NEXT} commit\n")),
            output(&format!("{REV} commit\n")),
            commit_object(NEXT, &parents),
        ]);
        assert_eq!(
            backend
                .revision_chain(Some(&base), &tip, &Cancellation::default())
                .await
                .unwrap_err()
                .kind,
            kind
        );
    }
}
