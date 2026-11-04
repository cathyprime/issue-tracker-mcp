use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use super::failure;
use crate::model::*;

pub(super) fn text(output: &InvocationEvidence) -> BackendResult<&str> {
    std::str::from_utf8(&output.stdout).map_err(|error| invalid(output, error.to_string()))
}

pub(super) fn line(output: &InvocationEvidence) -> BackendResult<&str> {
    let value = text(output)?;
    let value = value.strip_suffix('\n').unwrap_or(value);
    if value.is_empty() || value.contains(['\n', '\r', '\0']) {
        return Err(invalid(output, "expected one nonempty output line"));
    }
    Ok(value)
}

pub(super) fn absolute_path(output: &InvocationEvidence) -> BackendResult<PathBuf> {
    let path = PathBuf::from(line(output)?);
    if !path.is_absolute() {
        return Err(invalid(output, "expected an absolute repository path"));
    }
    path.canonicalize()
        .map_err(|error| invalid(output, error.to_string()))
}

pub(super) fn json<T: DeserializeOwned>(output: &InvocationEvidence) -> BackendResult<T> {
    serde_json::from_slice(&output.stdout).map_err(|error| invalid(output, error.to_string()))
}

pub(super) fn invalid(output: &InvocationEvidence, message: impl Into<String>) -> BackendFailure {
    failure(FailureKind::InvalidOutput, message, output.clone())
}

pub(super) fn identities(
    output: &InvocationEvidence,
    refs: &RefMaps,
) -> BackendResult<BTreeMap<IdentityId, Identity>> {
    let records: Vec<Identity> = json(output)?;
    let mut identities = BTreeMap::new();
    for identity in records {
        if identities.insert(identity.id.clone(), identity).is_some() {
            return Err(invalid(output, "duplicate identity ID"));
        }
    }
    if !identities.keys().eq(refs.identities.keys()) {
        return Err(invalid(
            output,
            "identity materialization does not match identity ref set",
        ));
    }
    Ok(identities)
}

#[derive(Deserialize)]
struct Summary {
    id: IssueId,
}

pub(super) fn issue_ids(
    output: &InvocationEvidence,
    refs: &RefMaps,
) -> BackendResult<BTreeSet<IssueId>> {
    let records: Vec<Summary> = json(output)?;
    let mut ids = BTreeSet::new();
    for record in records {
        if !ids.insert(record.id) {
            return Err(invalid(output, "duplicate issue ID"));
        }
    }
    if !ids.iter().eq(refs.issues.keys()) {
        return Err(invalid(
            output,
            "issue materialization does not match complete issue ref set",
        ));
    }
    Ok(ids)
}

#[derive(Deserialize)]
struct Comment {
    id: CommentId,
    author: Identity,
    message: String,
    #[serde(flatten)]
    native_fields: Map<String, Value>,
}

#[derive(Deserialize)]
struct Issue {
    id: IssueId,
    title: String,
    status: NativeStatus,
    // Missing labels is malformed; JSON null is the supported empty set.
    labels: Value,
    create_time: NativeTime,
    edit_time: NativeTime,
    author: Identity,
    comments: Vec<Comment>,
    #[serde(flatten)]
    native_fields: Map<String, Value>,
}

fn author(
    identity: Identity,
    identities: &BTreeMap<IdentityId, Identity>,
    output: &InvocationEvidence,
) -> BackendResult<Identity> {
    let current = identities
        .get(&identity.id)
        .ok_or_else(|| invalid(output, "author missing from identity records"))?;
    if current.name != identity.name {
        return Err(invalid(
            output,
            "author display name disagrees with identity records",
        ));
    }
    Ok(identity)
}

pub(super) fn issue(
    output: &InvocationEvidence,
    id: &IssueId,
    revision: &GitRevision,
    identities: &BTreeMap<IdentityId, Identity>,
) -> BackendResult<RawIssue> {
    let issue: Issue = json(output)?;
    if &issue.id != id {
        return Err(invalid(output, "issue response has the wrong full ID"));
    }
    let mut labels: Vec<String> = if issue.labels.is_null() {
        Vec::new()
    } else {
        serde_json::from_value(issue.labels).map_err(|error| invalid(output, error.to_string()))?
    };
    labels.sort();
    labels.dedup();
    let mut seen = BTreeSet::new();
    let mut comments = Vec::new();
    for comment in issue.comments {
        if !seen.insert(comment.id.clone()) {
            return Err(invalid(output, "duplicate comment ID"));
        }
        comments.push(RawComment {
            id: comment.id,
            author: author(comment.author, identities, output)?,
            message: comment.message,
            created: None,
            edited: None,
            native_fields: comment.native_fields,
        });
    }
    let mut comments = comments.into_iter();
    let body = comments
        .next()
        .ok_or_else(|| invalid(output, "issue is missing its body comment"))?;
    Ok(RawIssue {
        id: issue.id,
        title: issue.title,
        status: issue.status,
        labels,
        created: issue.create_time,
        updated: issue.edit_time,
        author: author(issue.author, identities, output)?,
        body,
        comments: comments.collect(),
        revision: revision.clone(),
        native_fields: issue.native_fields,
    })
}
