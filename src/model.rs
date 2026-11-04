//! Native records and execution evidence; no workflow or subprocess dependencies.

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expected a full {kind} hexadecimal identifier ({lengths})")]
pub struct InvalidId {
    pub kind: &'static str,
    pub lengths: &'static str,
}

macro_rules! full_id {
    ($name:ident, $lengths:literal, $($len:literal)|+) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: &str) -> Result<Self, InvalidId> {
                if matches!(value.len(), $($len)|+) && value.bytes().all(|b| b.is_ascii_hexdigit()) {
                    Ok(Self(value.to_ascii_lowercase()))
                } else {
                    Err(InvalidId { kind: stringify!($name), lengths: $lengths })
                }
            }
            pub fn as_str(&self) -> &str { &self.0 }
        }
        impl TryFrom<String> for $name {
            type Error = InvalidId;
            fn try_from(value: String) -> Result<Self, Self::Error> { Self::parse(&value) }
        }
        impl From<$name> for String {
            fn from(value: $name) -> Self { value.0 }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
        }
    };
}

full_id!(IssueId, "64 digits", 64);
full_id!(CommentId, "64 digits", 64);
full_id!(IdentityId, "64 digits", 64);
full_id!(GitRevision, "40 or 64 digits", 40 | 64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeStatus {
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: IdentityId,
    pub name: String,
    #[serde(flatten)]
    pub native_fields: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeTime {
    pub timestamp: i64,
    pub time: String,
    #[serde(flatten)]
    pub native_fields: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawComment {
    pub id: CommentId,
    pub author: Identity,
    /// Includes all carrier metadata, without interpretation or trimming.
    pub message: String,
    pub created: Option<NativeTime>,
    pub edited: Option<bool>,
    pub native_fields: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawIssue {
    pub id: IssueId,
    pub title: String,
    pub status: NativeStatus,
    /// Sorted, deduplicated UTF-8 labels.
    pub labels: Vec<String>,
    pub created: NativeTime,
    pub updated: NativeTime,
    pub author: Identity,
    pub body: RawComment,
    pub comments: Vec<RawComment>,
    pub revision: GitRevision,
    pub native_fields: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefMaps {
    pub issues: BTreeMap<IssueId, GitRevision>,
    pub identities: BTreeMap<IdentityId, GitRevision>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerSnapshot {
    pub issues: BTreeMap<IssueId, RawIssue>,
    pub identities: BTreeMap<IdentityId, Identity>,
    pub selected_identity: Option<Identity>,
    pub refs: RefMaps,
    /// Equal before/after samples, not an atomic snapshot. In 1..=3.
    pub read_attempts: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCategory {
    Compatibility,
    Repository,
    Identity,
    ReadIssues,
    Refs,
    GitFacts,
    Create,
    Title,
    Body,
    AppendComment,
    EditComment,
    AddLabels,
    RemoveLabels,
    Status,
}

impl CommandCategory {
    pub fn is_mutation(self) -> bool {
        matches!(
            self,
            Self::Create
                | Self::Title
                | Self::Body
                | Self::AppendComment
                | Self::EditComment
                | Self::AddLabels
                | Self::RemoveLabels
                | Self::Status
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    NotStarted,
    /// Execution evidence only, even after exit zero. Reconcile before replay.
    MayHaveApplied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationEvidence {
    pub category: CommandCategory,
    pub completion: Completion,
    /// Whether start was observed. False is not proof of no write if the
    /// supervisor failed; `completion` remains authoritative for reconciliation.
    pub spawned: bool,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_limited: bool,
    pub stderr_limited: bool,
    /// True only after EOF, not merely after collecting a plausible diagnostic.
    pub stdout_complete: bool,
    pub stderr_complete: bool,
}

impl InvocationEvidence {
    pub fn not_started(category: CommandCategory) -> Self {
        Self {
            category,
            completion: Completion::NotStarted,
            spawned: false,
            exit_code: None,
            signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_limited: false,
            stderr_limited: false,
            stdout_complete: false,
            stderr_complete: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Locked,
    ExecutableUnavailable,
    RepositoryUnavailable,
    IdentityUnavailable,
    UnsupportedVersion,
    /// Valid requested content that the supported CLI cannot represent.
    UnsupportedInput,
    InvalidInput,
    InvalidOutput,
    CommandFailed,
    UnsupportedPlatform,
    /// Input failed, but the leader exited and both output streams reached EOF.
    StdinFailed,
    Io,
    Timeout,
    Cancelled,
    OutputLimit,
    Conflict,
    MissingObject,
    WrongObjectType,
    NonLinearHistory,
    NotAncestor,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?}: {message}")]
pub struct BackendFailure {
    pub kind: FailureKind,
    pub message: String,
    pub evidence: Box<InvocationEvidence>,
}

impl BackendFailure {
    pub fn before_start(
        kind: FailureKind,
        category: CommandCategory,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            evidence: Box::new(InvocationEvidence::not_started(category)),
        }
    }
}

pub type BackendResult<T> = Result<T, BackendFailure>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution<T> {
    Found(T),
    Missing,
    Ambiguous(Vec<GitRevision>),
    WrongType {
        revision: GitRevision,
        object_type: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionParents {
    pub revision: GitRevision,
    pub parents: Vec<GitRevision>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_ids_reject_prefixes_and_ref_syntax() {
        for value in ["abc1234", "refs/bugs/a", "a^{commit}", "", &"g".repeat(64)] {
            assert!(IssueId::parse(value).is_err(), "{value}");
        }
    }

    #[test]
    fn entity_and_git_lengths_are_independent() {
        assert!(IssueId::parse(&"a".repeat(40)).is_err());
        assert!(GitRevision::parse(&"a".repeat(40)).is_ok());
        assert!(GitRevision::parse(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn deserialization_cannot_bypass_validation() {
        assert!(serde_json::from_str::<CommentId>("\"short\"").is_err());
    }

    #[test]
    fn ids_canonicalize_hex_case() {
        assert_eq!(
            IdentityId::parse(&"A".repeat(64)).unwrap().as_str(),
            "a".repeat(64)
        );
    }
}
