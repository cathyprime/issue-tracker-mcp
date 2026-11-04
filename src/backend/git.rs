use std::collections::BTreeSet;

use super::{
    CliBackend, decode, failure,
    process::{Cancellation, ProcessRunner},
};
use crate::model::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInput(String);

impl CommitInput {
    /// Object ID/prefix only, never revision syntax or implicit tag peeling.
    pub fn parse(value: &str) -> BackendResult<Self> {
        if !(7..=64).contains(&value.len()) || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid(
                "commit input must be 7..=64 hexadecimal digits, not a revision expression",
            ));
        }
        Ok(Self(value.to_ascii_lowercase()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchName(String);

impl BranchName {
    pub fn parse(value: &str) -> BackendResult<Self> {
        if !value.starts_with("refs/heads/")
            || value.ends_with(['/', '.'])
            || value.contains(['~', '^', ':', '?', '*', '[', '\\'])
            || value.bytes().any(|b| b <= b' ' || b == 127)
            || value.contains("..")
            || value.contains("@{")
            || value
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
        {
            return Err(invalid(
                "branch must be a valid fully qualified refs/heads/... name",
            ));
        }
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn invalid(message: &str) -> BackendFailure {
    BackendFailure::before_start(
        FailureKind::InvalidInput,
        CommandCategory::GitFacts,
        message,
    )
}

impl<R: ProcessRunner> CliBackend<R> {
    pub async fn read_refs(&self, cancel: &Cancellation) -> BackendResult<RefMaps> {
        let output = self
            .git(
                CommandCategory::Refs,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    "refs/bugs/",
                    "refs/identities/",
                ],
                cancel,
            )
            .await?;
        let mut refs = RefMaps::default();
        for (name, revision) in self.parse_refs(&output)? {
            let duplicate = if let Some(id) = name.strip_prefix("refs/bugs/") {
                let id = IssueId::parse(id)
                    .map_err(|error| decode::invalid(&output, error.to_string()))?;
                refs.issues.insert(id, revision).is_some()
            } else if let Some(id) = name.strip_prefix("refs/identities/") {
                let id = IdentityId::parse(id)
                    .map_err(|error| decode::invalid(&output, error.to_string()))?;
                refs.identities.insert(id, revision).is_some()
            } else {
                return Err(decode::invalid(&output, "unexpected tracker ref namespace"));
            };
            if duplicate {
                return Err(decode::invalid(&output, "duplicate tracker ref"));
            }
        }
        Ok(refs)
    }

    fn revision(&self, value: &str, output: &InvocationEvidence) -> BackendResult<GitRevision> {
        if value.len() != self.binding.object_id_digits {
            return Err(decode::invalid(
                output,
                "object ID length does not match repository format",
            ));
        }
        GitRevision::parse(value).map_err(|error| decode::invalid(output, error.to_string()))
    }

    fn parse_refs(&self, output: &InvocationEvidence) -> BackendResult<Vec<(String, GitRevision)>> {
        decode::text(output)?
            .lines()
            .map(|line| {
                let (name, revision) = line
                    .split_once(' ')
                    .ok_or_else(|| decode::invalid(output, "malformed ref map"))?;
                Ok((name.into(), self.revision(revision, output)?))
            })
            .collect()
    }

    pub async fn resolve_commit(
        &self,
        input: &CommitInput,
        cancel: &Cancellation,
    ) -> BackendResult<Resolution<GitRevision>> {
        if input.0.len() > self.binding.object_id_digits {
            return Ok(Resolution::Missing);
        }
        let output = self
            .git(
                CommandCategory::GitFacts,
                &["rev-parse", &format!("--disambiguate={}", input.0)],
                cancel,
            )
            .await?;
        let candidates: BTreeSet<_> = decode::text(&output)?
            .lines()
            .map(|line| self.revision(line, &output))
            .collect::<BackendResult<_>>()?;
        match candidates.len() {
            0 => Ok(Resolution::Missing),
            1 => {
                self.object_type(candidates.first().expect("one candidate"), cancel)
                    .await
            }
            _ => Ok(Resolution::Ambiguous(candidates.into_iter().collect())),
        }
    }

    pub async fn resolve_branch(
        &self,
        branch: &BranchName,
        cancel: &Cancellation,
    ) -> BackendResult<Resolution<GitRevision>> {
        let output = self
            .git(
                CommandCategory::GitFacts,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    branch.as_str(),
                ],
                cancel,
            )
            .await?;
        let mut exact = self
            .parse_refs(&output)?
            .into_iter()
            .filter(|(name, _)| name == branch.as_str());
        match exact.next() {
            None => Ok(Resolution::Missing),
            Some((_, revision)) => {
                if exact.next().is_some() {
                    return Err(decode::invalid(&output, "duplicate branch ref"));
                }
                self.object_type(&revision, cancel).await
            }
        }
    }

    async fn object_type(
        &self,
        revision: &GitRevision,
        cancel: &Cancellation,
    ) -> BackendResult<Resolution<GitRevision>> {
        if revision.as_str().len() != self.binding.object_id_digits {
            return Ok(Resolution::Missing);
        }
        let args = super::strings(&[
            "--no-pager",
            "--no-optional-locks",
            "cat-file",
            "--batch-check=%(objectname) %(objecttype)",
        ]);
        let spec = self.spec(
            CommandCategory::GitFacts,
            &self.executables.git,
            args,
            format!("{revision}\n").into_bytes(),
        );
        let output = self.execute(spec, cancel).await?;
        let line = decode::line(&output)?;
        let (id, object_type) = line
            .split_once(' ')
            .ok_or_else(|| decode::invalid(&output, "malformed object type response"))?;
        if id != revision.as_str() {
            return Err(decode::invalid(
                &output,
                "object type response has wrong ID",
            ));
        }
        match object_type {
            "missing" => Ok(Resolution::Missing),
            "commit" => Ok(Resolution::Found(revision.clone())),
            "blob" | "tree" | "tag" => Ok(Resolution::WrongType {
                revision: revision.clone(),
                object_type: object_type.into(),
            }),
            _ => Err(decode::invalid(&output, "unrecognized Git object type")),
        }
    }

    async fn require_commit(
        &self,
        revision: &GitRevision,
        cancel: &Cancellation,
    ) -> BackendResult<()> {
        match self.object_type(revision, cancel).await? {
            Resolution::Found(_) => Ok(()),
            Resolution::Missing => Err(BackendFailure::before_start(
                FailureKind::MissingObject,
                CommandCategory::GitFacts,
                format!("missing commit {revision}"),
            )),
            Resolution::WrongType { object_type, .. } => Err(BackendFailure::before_start(
                FailureKind::WrongObjectType,
                CommandCategory::GitFacts,
                format!("{revision} is {object_type}, not commit"),
            )),
            Resolution::Ambiguous(_) => unreachable!("a validated full object ID is exact"),
        }
    }

    pub async fn is_ancestor(
        &self,
        ancestor: &GitRevision,
        descendant: &GitRevision,
        cancel: &Cancellation,
    ) -> BackendResult<bool> {
        self.require_commit(ancestor, cancel).await?;
        self.require_commit(descendant, cancel).await?;
        match self
            .git(
                CommandCategory::GitFacts,
                &[
                    "merge-base",
                    "--is-ancestor",
                    ancestor.as_str(),
                    descendant.as_str(),
                ],
                cancel,
            )
            .await
        {
            Ok(output) if output.stdout.is_empty() && output.stderr.is_empty() => Ok(true),
            Ok(output) => Err(decode::invalid(&output, "unexpected ancestry output")),
            Err(error)
                if error.kind == FailureKind::CommandFailed
                    && error.evidence.exit_code == Some(1)
                    && error.evidence.stdout.is_empty()
                    && error.evidence.stderr.is_empty() =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Oldest-first revisions strictly after `base`, through `tip`. None means
    /// include the creation root. Missing objects, a merge, and a non-ancestor base
    /// are distinct failures. No git-bug operation blobs are decoded.
    pub async fn revision_chain(
        &self,
        base: Option<&GitRevision>,
        tip: &GitRevision,
        cancel: &Cancellation,
    ) -> BackendResult<Vec<RevisionParents>> {
        self.require_commit(tip, cancel).await?;
        if let Some(base) = base {
            self.require_commit(base, cancel).await?;
        }
        if base == Some(tip) {
            return Ok(Vec::new());
        }
        let mut current = tip.clone();
        let mut chain = Vec::new();
        let mut output_bytes = 0usize;
        loop {
            if base == Some(&current) {
                break;
            }
            let (parents, output) = self.commit_parents(&current, cancel).await?;
            output_bytes = output_bytes.saturating_add(output.stdout.len());
            if output_bytes > self.limits.stdout_bytes {
                return Err(failure(
                    FailureKind::OutputLimit,
                    "revision chain exceeds the configured output byte budget",
                    output,
                ));
            }
            if parents.len() > 1 {
                return Err(failure(
                    FailureKind::NonLinearHistory,
                    "revision chain contains a merge",
                    output,
                ));
            }
            chain.push(RevisionParents {
                revision: current,
                parents: parents.clone(),
            });
            match parents.into_iter().next() {
                Some(parent) => current = parent,
                None if base.is_none() => break,
                None => {
                    return Err(failure(
                        FailureKind::NotAncestor,
                        "base is not an ancestor of tip",
                        output,
                    ));
                }
            }
        }
        chain.reverse();
        Ok(chain)
    }

    async fn commit_parents(
        &self,
        revision: &GitRevision,
        cancel: &Cancellation,
    ) -> BackendResult<(Vec<GitRevision>, InvocationEvidence)> {
        // Read ordinary Git commit headers: rev-list can hide parents at shallow
        // boundaries and cannot distinguish missing parents without parsing prose.
        // No git-bug operation blobs or commit messages are interpreted.
        let args = super::strings(&["--no-pager", "--no-optional-locks", "cat-file", "--batch"]);
        let spec = self.spec(
            CommandCategory::GitFacts,
            &self.executables.git,
            args,
            format!("{revision}\n").into_bytes(),
        );
        let output = self.execute(spec, cancel).await?;
        if output.stdout == format!("{revision} missing\n").as_bytes() {
            return Err(failure(
                FailureKind::MissingObject,
                format!("missing revision {revision}"),
                output,
            ));
        }
        let newline = output
            .stdout
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| decode::invalid(&output, "missing batch object header"))?;
        let header = std::str::from_utf8(&output.stdout[..newline])
            .map_err(|error| decode::invalid(&output, error.to_string()))?;
        let fields: Vec<_> = header.split(' ').collect();
        if fields.len() != 3 || fields[0] != revision.as_str() {
            return Err(decode::invalid(&output, "malformed batch object header"));
        }
        if fields[1] != "commit" {
            return Err(failure(
                FailureKind::WrongObjectType,
                format!("{revision} is not a commit"),
                output,
            ));
        }
        let size: usize = fields[2]
            .parse()
            .map_err(|_| decode::invalid(&output, "invalid batch object size"))?;
        let object = &output.stdout[newline + 1..];
        if object.len().checked_sub(1) != Some(size) || object.last() != Some(&b'\n') {
            return Err(decode::invalid(&output, "incomplete batch object"));
        }
        let mut headers = object[..size]
            .split(|byte| *byte == b'\n')
            .take_while(|line| !line.is_empty());
        let tree = headers
            .next()
            .and_then(|line| line.strip_prefix(b"tree "))
            .ok_or_else(|| decode::invalid(&output, "commit has no tree header"))?;
        self.revision(
            std::str::from_utf8(tree)
                .map_err(|error| decode::invalid(&output, error.to_string()))?,
            &output,
        )?;
        let mut parents = Vec::new();
        for header in headers {
            if let Some(parent) = header.strip_prefix(b"parent ") {
                parents.push(
                    self.revision(
                        std::str::from_utf8(parent)
                            .map_err(|error| decode::invalid(&output, error.to_string()))?,
                        &output,
                    )?,
                );
            }
        }
        Ok((parents, output))
    }
}
