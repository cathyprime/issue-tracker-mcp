use std::ffi::OsString;

use super::{
    CliBackend,
    process::{Cancellation, ProcessRunner},
    strings,
};
use crate::model::*;

/// Concrete storage operations, not workflow intent. Body/comment IDs must come
/// from structured reads. The adapter does not inspect or rewrite carrier data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Create {
        title: String,
        body: String,
    },
    Title {
        issue: IssueId,
        title: String,
    },
    Body {
        comment: CommentId,
        body: String,
    },
    AppendComment {
        issue: IssueId,
        text: String,
    },
    EditComment {
        comment: CommentId,
        text: String,
    },
    AddLabels {
        issue: IssueId,
        labels: Vec<String>,
    },
    RemoveLabels {
        issue: IssueId,
        labels: Vec<String>,
    },
    Status {
        issue: IssueId,
        status: NativeStatus,
    },
}

/// Preflight every effect in a logical write before executing its first command.
/// `effect()` exposes normalized expected values for the executor's reconciliation;
/// before-state/revision checks belong to that executor, not an implied CLI CAS.
#[derive(Debug, Clone)]
pub struct PreparedEffect {
    effect: Effect,
    args: Vec<OsString>,
    stdin: Vec<u8>,
    category: CommandCategory,
}

impl PreparedEffect {
    pub fn effect(&self) -> &Effect {
        &self.effect
    }
}

impl<R: ProcessRunner> CliBackend<R> {
    pub fn prepare_effect(&self, effect: Effect) -> BackendResult<PreparedEffect> {
        let effect = normalize(effect)?;
        let (category, args, stdin) = match &effect {
            Effect::Create { title, body } => (
                CommandCategory::Create,
                vec![
                    "bug".into(),
                    "new".into(),
                    "--non-interactive".into(),
                    format!("--title={title}").into(),
                    format!("--message={}", encode_new_message(body)).into(),
                ],
                Vec::new(),
            ),
            Effect::Title { issue, title } => (
                CommandCategory::Title,
                vec![
                    "bug".into(),
                    "title".into(),
                    "edit".into(),
                    issue.as_str().into(),
                    "--non-interactive".into(),
                    format!("--title={title}").into(),
                ],
                Vec::new(),
            ),
            Effect::Body { comment, body } => {
                (CommandCategory::Body, edit(comment, body), Vec::new())
            }
            Effect::EditComment { comment, text } => (
                CommandCategory::EditComment,
                edit(comment, text),
                Vec::new(),
            ),
            Effect::AppendComment { issue, text } => (
                CommandCategory::AppendComment,
                vec![
                    "bug".into(),
                    "comment".into(),
                    "new".into(),
                    issue.as_str().into(),
                    "--non-interactive".into(),
                    format!("--message={}", encode_new_message(text)).into(),
                ],
                Vec::new(),
            ),
            Effect::AddLabels { issue, labels } => (
                CommandCategory::AddLabels,
                labels_command("new", issue, labels),
                Vec::new(),
            ),
            Effect::RemoveLabels { issue, labels } => (
                CommandCategory::RemoveLabels,
                labels_command("rm", issue, labels),
                Vec::new(),
            ),
            Effect::Status { issue, status } => (
                CommandCategory::Status,
                strings(&[
                    "bug",
                    "status",
                    match status {
                        NativeStatus::Open => "open",
                        NativeStatus::Closed => "close",
                    },
                    issue.as_str(),
                ]),
                Vec::new(),
            ),
        };
        self.spec(
            category,
            &self.executables.git_bug,
            args.clone(),
            stdin.clone(),
        )
        .preflight()?;
        Ok(PreparedEffect {
            effect,
            args,
            stdin,
            category,
        })
    }

    /// One invocation, no retries, rollback, output-ID guessing, or business-success
    /// claim. Exit-zero evidence still needs durable before/after reconciliation.
    pub async fn apply_effect(
        &self,
        effect: &PreparedEffect,
        cancel: &Cancellation,
    ) -> BackendResult<InvocationEvidence> {
        self.bug(
            effect.category,
            effect.args.clone(),
            effect.stdin.clone(),
            cancel,
        )
        .await
    }
}

// v0.11.0 creation/append removes one CR before each LF. Escape that CR so
// stored text retains its line endings. Preserving edits do NOT use this codec.
fn encode_new_message(text: &str) -> String {
    text.replace("\r\n", "\r\r\n")
}

fn edit(comment: &CommentId, text: &str) -> Vec<OsString> {
    vec![
        "bug".into(),
        "comment".into(),
        "edit".into(),
        comment.as_str().into(),
        "--non-interactive".into(),
        format!("--message={text}").into(),
    ]
}

fn labels_command(operation: &str, issue: &IssueId, labels: &[String]) -> Vec<OsString> {
    let mut args = strings(&["bug", "label", operation, issue.as_str(), "--"]);
    args.extend(labels.iter().map(OsString::from));
    args
}

fn normalize(effect: Effect) -> BackendResult<Effect> {
    let invalid = |message| {
        BackendFailure::before_start(FailureKind::InvalidInput, category(&effect), message)
    };
    let title = |value: &str| -> BackendResult<String> {
        if value.contains('\0') {
            return Err(invalid("title cannot contain NUL"));
        }
        let value = value.trim();
        if value.is_empty() || value.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
            return Err(invalid(
                "title must be nonempty and single-line after trimming",
            ));
        }
        Ok(value.to_owned())
    };
    let normalized = match &effect {
        Effect::Body { body: text, .. } | Effect::EditComment { text, .. } if text.is_empty() => {
            // v0.11.0 --message= exits zero without writing; --file=- rejects
            // empty text. Do not present an unrepresentable edit as prepared.
            return Err(BackendFailure::before_start(
                FailureKind::UnsupportedInput,
                category(&effect),
                "git-bug v0.11.0 cannot replace a body/comment with exactly empty raw text; a contract/backend decision is required",
            ));
        }
        Effect::Create { title: value, body } => Effect::Create {
            title: title(value)?,
            body: body.trim().into(),
        },
        Effect::Title {
            issue,
            title: value,
        } => Effect::Title {
            issue: issue.clone(),
            title: title(value)?,
        },
        Effect::AppendComment { issue, text } => {
            let text = text.trim();
            if text.is_empty() {
                return Err(invalid("new comment must be nonempty after trimming"));
            }
            Effect::AppendComment {
                issue: issue.clone(),
                text: text.into(),
            }
        }
        Effect::AddLabels { issue, labels } | Effect::RemoveLabels { issue, labels } => {
            if labels.is_empty() || labels.iter().any(|label| label.is_empty()) {
                return Err(invalid(
                    "label primitive requires at least one nonempty label",
                ));
            }
            let mut labels = labels.clone();
            labels.sort();
            labels.dedup();
            if matches!(effect, Effect::AddLabels { .. }) {
                Effect::AddLabels {
                    issue: issue.clone(),
                    labels,
                }
            } else {
                Effect::RemoveLabels {
                    issue: issue.clone(),
                    labels,
                }
            }
        }
        _ => effect,
    };
    Ok(normalized)
}

fn category(effect: &Effect) -> CommandCategory {
    match effect {
        Effect::Create { .. } => CommandCategory::Create,
        Effect::Title { .. } => CommandCategory::Title,
        Effect::Body { .. } => CommandCategory::Body,
        Effect::AppendComment { .. } => CommandCategory::AppendComment,
        Effect::EditComment { .. } => CommandCategory::EditComment,
        Effect::AddLabels { .. } => CommandCategory::AddLabels,
        Effect::RemoveLabels { .. } => CommandCategory::RemoveLabels,
        Effect::Status { .. } => CommandCategory::Status,
    }
}
