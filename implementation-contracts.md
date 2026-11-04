# Implementation boundaries

This document specifies implementation boundaries beneath the
[agent tool surface](git-bug-mcp-tools.md). It is not a claim that the tools are
implemented. Task progress, capability-probe evidence, unresolved decisions, and
review results belong in git-bug, not here.

## Repository and process boundary

The launch-selected repository is fixed for the process. Resolve its worktree
location, when present, and its common Git directory before serving requests.
Linked worktrees share issue refs, identity selection, and native git-bug locking;
a different worktree path is not a separate tracker.

Resolve executable paths at launch. Invoke git-bug and permitted read-only Git
operations using argument arrays, with the selected repository as the working
directory. Never construct shell commands or query-language strings from tool
arguments. Never initialize a repository, create/adopt an identity, install a
tool, or sync implicitly.

Separate stdout and stderr. MCP owns server stdout; subprocess output is captured
and decoded, not forwarded into the protocol. Set noninteractive Git/editor/pager
behavior explicitly. Close subprocess stdin after writing, bound execution and
output, and reap children after cancellation. A timeout does not establish that
a mutation did not happen.

### CLI compatibility boundary

The git-bug v0.11 CLI has these relevant interfaces and limitations. The adapter
must verify compatibility rather than assume that another release behaves the
same way.

| Operation | CLI argument vector after `git-bug` | Interpretation |
|---|---|---|
| Enumerate issues | `bug --format json` | Full IDs and summaries; labels can be null. |
| Read an issue | `bug show FULL_ID --format json` | Current body is the first comment; subsequent entries are comments. |
| Selected identity | `user show --field id` | Full identity ID; absence is an error, not permission to adopt one. |
| Identity display data | `user --format json` | Join by full ID, never by display name. |
| Create | `bug new --non-interactive --title=TITLE --message=BODY` | One argument per option/value pair; supports leading dashes in text. |
| Change title | `bug title edit FULL_ID --non-interactive --title=TITLE` | Preserving the workflow key is the domain layer's responsibility. |
| Change body | `bug comment edit BODY_COMMENT_ID --non-interactive --message=BODY` | Use the body entry's comment ID, not an assumed issue-ID alias. |
| Append comment | `bug comment new FULL_ID --non-interactive --message=TEXT` | One option/value argument preserves column-zero Markdown `#` lines; file/stdin input strips them. |
| Edit comment | `bug comment edit COMMENT_ID --non-interactive --message=TEXT` | Preserve exact replacement text; stdin/file editing trims it. |
| Add/remove labels | `bug label new FULL_ID -- LABEL...`, `bug label rm FULL_ID -- LABEL...` | The delimiter protects leading-option labels. |
| Set native status | `bug status close FULL_ID`, `bug status open FULL_ID` | `open`, not `reopen`, is the CLI command. |

`FULL_ID`, `TITLE`, and other uppercase values above are explanatory metavariables,
not literal commands or shell interpolation. The server resolves refs before
calling primitives and supplies full IDs.

`bug new --file=-` consumes a combined **title, blank line, body** document; it
is not a body-only alternative to `--message`. It can replace an explicitly
supplied title. An adapter choosing that route must encode the complete document
and verify its round trip. Large argument limits must fail explicitly rather
than trigger an unverified fallback.

Creation trims surrounding whitespace from title and body. Title edits and
comment creation also trim; body/comment edits through `--message` preserve it,
but edits through `--file` trim. Never substitute stdin for a preserving edit.
For appends, use `--message`, not the file/stdin path that strips column-zero
`#` lines. This append path removes one CR before each LF; encode each CRLF as
CR-CR-LF to preserve the requested stored line endings.
Preserving body/comment edits must not use that encoding. Apply argument-size
preflight to the final encoded arguments; oversized appends must not fall back
to the text-changing file/stdin path.
Normalization is operation-specific, not a universal trim rule. Empty body and
empty title are different cases. The adapter must not promise byte-preserving
text round trips without a compatible encoding and explicit public normalization
contract. Preflight every prepared command, including finalization, against a
conservative 64 KiB maximum per encoded argument (including its option prefix)
and 128 KiB for the argument vector. Reject oversized requests before the first
write with `invalid_fields` and an actionable size hint; do not silently select
a text-changing input path. Operating-system resource failures remain possible
and must preserve truthful completion evidence.

Issue JSON contains current comment text and full comment IDs, but not comment
creation timestamps or edit flags. Return null for both unavailable fields;
comment order follows the backend's materialized order, not invented dates.
Do not scrape human output or decode internal git-bug operations solely to fill
these presentation fields. Ordinary Git ref/ancestry queries remain available
for revision and recovery evidence.

Do not derive domain outcomes from arbitrary CLI error strings. Resolve missing
or ambiguous refs in the domain layer. Preserve exit code, bounded stdout/stderr,
command category, and whether a mutation may have started. Only recognized
compatibility-specific errors, such as native lock contention, get a specific
backend classification; other failures remain explicit backend failures.

## Identity, revision, and snapshot boundaries

Keep these distinct:

- **Issue ID:** the full git-bug identifier, stable across edits.
- **Comment ID:** the full identifier exposed for a comment, stable across edits;
  the first comment represents the body.
- **Git revision:** the full object ID at the issue's `refs/bugs/FULL_ID` ref.
- **Display prefix/key:** presentation and resolution input, never a storage key.

Git object IDs and git-bug entity IDs are different namespaces. Do not assume
they have the same length or algorithm. Validate full identifiers before using
them to construct a ref name; never pass a user-supplied revision expression in
place of an internally resolved issue ref.

An issue's edit timestamp is display information, not a concurrency token:
multiple mutations can share one timestamp. Version evidence must include the
issue's full ref revision. A read-only ref lookup can observe a change even when
materialized fields or timestamps appear unchanged.

An issue revision alone does not version related issues, identity display names,
Git ancestry facts, or startup configuration. Operations requiring those facts
must collect their own evidence. In particular, relation preconditions must not
be treated as covered by the current issue's `expect_version`.

A checked read samples the relevant ref revisions before and after the CLI
materialization and rejects or retries a changed sample with a bounded policy.
For collection reads, include the complete issue ref set so creations and
removals are detectable. This detects ordinary interference; it is not an atomic
snapshot or protection against refs being changed and restored between samples.
Do not publish cursors whose ordering assumptions are unrelated to their
snapshot evidence.

## Native locking and mutation evidence

Use git-bug's native lock. It is shared across worktrees and held for one CLI
invocation, including an invocation waiting for input. A contending command can
fail immediately. Separate invocations do not share a transaction or conditional
write guarantee. The server must not remove lockfiles itself or assume that a
successful read reserves a later write.

The supported deployment has one MCP server per repository, including its
linked worktrees. Serialize tracker operations within that process across the
whole read/validate/write/reconcile sequence, not merely each subprocess call.
A single server can receive concurrent MCP requests; they must not interleave
multi-command operations or expose their intermediate states to its own reads.
No multi-server coordination or custom cross-process lock is required.

This does not assume that users never run the git-bug CLI directly. Retain the
native per-command lock and revision checks to detect external interference;
stop unsafe recovery when interference is observed. Direct CLI edits between
commands are not atomically excluded. `expect_version` detects observed stale
state, not compare-and-swap against arbitrary external writers.

The executor owns ordered effects and recovery; the process adapter only owns
individual commands. For each attempted effect, distinguish:

- Confirmed applied, based on durable evidence.
- Confirmed not applied, safe to consider as remaining work.
- Completion unknown because execution or reconciliation was interrupted.

An exit code alone is insufficient to classify uncertain completion. Read back
available durable evidence before repeating a potentially non-idempotent step.
Preserve applied effects; do not roll back. Stop recovery when intervening
changes invalidate its prerequisites. An observed desired value alone does not
prove that this operation produced it.

Persist recovery intent with the history operation rather than relying solely
on memory. Content identity must cover the tool, resolved target identity,
normalized requested changes/fields, and relevant workflow interpretation. Do
not normalize away distinctions meaningful to callers. Presentation, output
truncation, and a retry's transport envelope are not durable effect identity.

For keyed creation/comments, detect an existing matching key before rejecting
an otherwise eligible retry solely because that operation changed the version.
Different content under a retained key remains invalid. A matching key does not
permit replaying remaining effects over conflicting intervening edits. Without
a supplied key, identical create/comment content can intentionally represent
another operation; never deduplicate it by content alone.

Retry protection lasts only while its required carrier metadata is retained.
Removing that metadata can make an old key indistinguishable from an unused one,
so a later call may create a duplicate. Do not add a historical key reader or
separate index to recover erased records. Server-generated edits must preserve
existing records. Observed loss during a live operation remains interference;
a wholly absent record discovered after restart cannot by itself prove a prior
operation or justify inventing a conflict. Existing version and validation checks
still apply. Present malformed/unreadable records are errors, not absent keys.

## Startup configuration boundary

Workflow configuration is TOML, read and validated once before tool discovery.
The launch interface uses required `--repo PATH` for repository selection and
`--config PATH` for an explicit configuration file. Relative launch paths are
resolved against the launch working directory, not arbitrary later tool calls.

The default configuration location is `.git-bug-mcp.toml` at the selected
worktree root. A bare repository has no default worktree configuration; use an
explicit configuration path or plain mode. Do not search parent directories,
merge multiple files, expand environment variables, or infer configuration from
another worktree.

A missing default file means plain mode. A missing explicit file, unreadable
file, invalid TOML, or invalid configuration prevents startup. A present file
must declare `version = 1`; missing/unsupported versions and unknown properties
are errors. An empty file is not the same as an absent file.

The validated model must own both behavior and schema generation. Configuration
cannot choose executables, repositories, identities, or launch capabilities.
No includes, hooks, arbitrary expressions, command fragments, file-reading
templates, watchers, or reload paths are allowed.

Represent kinds as an ordered collection because key sorting depends on
configuration order. Validate unique names and referenced declarations before
exposing tools. A state has one native status and at most one label; at most one
unlabeled state exists per status. Kind labels and state labels must be distinct.
`inconsistent` is derived, not a configurable ordinary state. Only configured
states/transitions exist when a configuration is present; do not merge in the
plain workflow behind the user's back.

Transition field types are a closed declarative vocabulary: `text`, `bool`,
`enum`, `ref`, `commit`, lists, and records, with explicit optionality. Preserve
these distinctions in validation and generated JSON Schema. Resolve dynamic
refs/commits when validating the call, not by executing configuration at startup.
Comment templates substitute declared values as data, never evaluate code or
reparse inserted values as template syntax.

A TOML parser is a separate dependency choice requiring approval through the
normal manifest/lockfile workflow. Do not hand-write a partial TOML parser just
to avoid that approval.

The complete version-1 grammar and semantic rules are in
[Workflow configuration](workflow-configuration.md). Launch also accepts
`--read-only`; the default is writable local mode. Read-only startup permits a
missing selected identity; writable startup reports that prerequisite without
creating or adopting an identity. Sync-enabling options are not accepted.

## Wire details

The shapes in [the public tool surface](git-bug-mcp-tools.md#result-shapes) are
normative. Unknown optional output members can be ignored by clients; required
nullable members must be present even when their value is null. Reject unknown
input properties, explicit null on non-nullable inputs, NUL in text passed to
commands, and nonintegral numbers where integers are required. No coercion.

### Normalization and identity

- Trim Unicode White_Space at the edges of created titles/bodies, updated titles,
  new comments, reasons, and rendered history text. Preserve body updates and
  ordinary transition text-field values. Do not normalize internal whitespace,
  line endings, Unicode composition, or case in content. Reject empty normalized
  titles/comments/reasons; empty bodies are valid. Titles must be single-line.
- Ref input is trimmed. Match a full existing issue ID first; otherwise union
  key and hexadecimal-prefix matches by full ID. Hashes are case-insensitive;
  key literals use the ASCII rules in the configuration contract. Invalid ref
  syntax resolves to `not_found`, not an attempted CLI query. Ambiguity candidates
  are sorted by full ID and use their full IDs as candidate `ref` values.
- Canonical row refs prefer a unique valid formatted key. Otherwise choose the
  shortest hash prefix, starting at seven characters, that resolves only to the
  issue; fall back to the full ID. Always return `id = full_id[0..7]` for display.
- Label sets are deduplicated and sorted by UTF-8 bytes. Kind/state/series names
  and idempotency keys are case-sensitive. Idempotency keys are nonempty strings,
  not trimmed or case-folded. Commit fields normalize to full Git object IDs.
- For fingerprints and tokens, canonical JSON recursively sorts object keys by
  UTF-8 bytes, preserves array order, emits integers in base 10, and has no
  insignificant whitespace. Encode strings as UTF-8, escaping quote/backslash,
  standard JSON short control escapes, and other U+0000–U+001F as lowercase
  `\u00xx`; do not escape other Unicode characters or `/`. Inputs used here have
  no floating-point values. Normalize set-valued arrays before serialization.
  For workflow identity, expand documented defaults, include all six root fields,
  represent absent optional scalars as null, and retain declaration order. Source
  formatting and TOML comments do not participate in workflow identity.
- SHA-256 means the lowercase hexadecimal digest of those exact UTF-8 bytes.
  This is content identity, not authentication. A hashing implementation/package
  choice is separate from this contract and does not authorize a new dependency.

An issue version token is `v1:FULL_ISSUE_ID:FULL_GIT_REVISION`. Treat it as opaque
at call sites; the server validates its syntax and target identity. It is not a
wall-clock value. A well-formed token for a different/currently changed issue
conflicts; malformed tokens fail at `/expect_version`. Recovery ordering is
specified in [Write recovery](write-recovery.md).

### Collection reads and pagination

Collect issue and identity ref maps before and after materializing a read.
Retry a changed sample at most twice; continued churn returns `conflict` with
`current_version: null` and a retry hint, never a supposedly stable cursor.
Native lock contention returns `locked`. This bounded read policy is detection,
not an atomic snapshot against external writers.

The snapshot digest covers sorted `[full issue ID, revision]` and
`[full identity ID, revision]` arrays plus the canonical validated workflow.
Identity revisions matter because output author names can change. Filters are
applied to the same complete materialization, not pushed into a CLI query string.

- Within `kind` or `state`, values are ORed; between filter categories they are
  ANDed. Empty explicit kind/state arrays are invalid. Labels require every
  listed label; an empty label filter imposes no constraint.
- Apply default `status: open` only if no state filter was supplied. Explicit
  status always intersects the other filters, even when that yields no rows.
- `text` is a Unicode-lowercased substring search over each visible title, body,
  and comment text, with server metadata removed. It does not span fields.
  Empty text imposes no constraint. Do not search hidden retry payloads.
- Key sort: valid keyed issues by configured kind order, number, then full ID;
  unkeyed/defective issues follow by creation timestamp ascending, then full ID.
  Duplicate valid keys still sort by their key, not their fallback display ref.
- Updated/created sort: native timestamp descending, then full ID ascending.
  Timestamp ties are expected and do not collapse entries.

A cursor is `c1.` followed by lowercase hex of canonical JSON
`{"offset":N,"query":QUERY_DIGEST,"snapshot":SNAPSHOT_DIGEST}`. The query digest
covers normalized effective filters, sort, and limit, including defaults.
Reject malformed tokens, changed query/limit, stale snapshots, and offsets beyond
the filtered length with `invalid_fields` at `/cursor`; tell the caller to restart
without a cursor. Never silently reuse an offset against a different dataset.
Cursors reserve nothing and convey no authority. Unchanged data/configuration
allows continuation after restart. Emit `next_cursor` only when more rows exist.

### Full issues, comments, and truncation

`get_issues` returns a `results` array, preserving input order and repeated refs.
Each missing/ambiguous ref gets its own tagged outcome. A bad per-issue comment
cursor gets `invalid_fields` in that entry; other entries remain available.
The top-level MCP result has `isError: true` if any entry is an error, but does
not discard successful entries. Whole-call shape errors are validated first.

The first backend comment is the body, not an ordinary comment. Preserve the
order of the remaining entries from git-bug; no creation-date sorting is possible
when those dates are unknown. Comment IDs are full stable identifiers.

- `comments: "all"` returns all ordinary comments; `"none"` returns none.
- `{last: n}` requires a nonnegative integer and returns the last `n`, preserving
  order. Zero returns none; a value above the count returns all.
- `{since: id}` requires an exact ordinary-comment ID in that issue and returns
  subsequent entries, exclusively. A body ID, unknown ID, or ID from another
  issue is an entry-local validation failure, never an approximate timestamp.
- `max_chars` is null or a nonnegative integer, default 8000. Count Unicode scalar
  values, not bytes or grapheme clusters, after metadata stripping. Zero is valid.
  Cut only text; never cut an ID, outcome, relation, or structured envelope.
- Set `Issue.truncated.body` only when body text was cut; set
  `comments_omitted` only when selection omitted comments, with the exact count.
  Cut comments get `truncated: true` and their own `retrieve` value. Retrieval
  arguments use the issue's full ID, `comments: "all"`, and `max_chars: null`.
- Omit truncation members when nothing was cut/omitted. A transport/resource
  failure is an error, not permission to silently drop results. Nullable creation
  times/edit flags remain null even when content is returned in full.

`relations: false` returns an empty relations array without resolving targets.
Otherwise return parsed relation results in declaration/body order. Applicable
transition names depend only on kind and source state, in configuration order;
ordinary reads do not evaluate predicates or Git ancestry. Multiple-kind or
invalid-key issues return no applicable transitions rather than treating an
unknown kind as genuine kindlessness; their diagnostics explain the defect.

### Result envelopes and errors

MCP `structuredContent` is an object: the direct workflow description, the
`{rows, next_cursor?}` list result, the `{results}` batch result, or `WriteResult`.
Any read tool can instead return `{outcome: Outcome, hint?: string}` for a
whole-call validation/lock/consistency error, with `isError: true`. No partial
success entries are fabricated when the snapshot itself could not be established.
Text content renders the same facts, including unknown dates, truncation, and
uncertain effects. `done` on a dry run means validation succeeded, not a write.

`describe_workflow` returns `identity: {id, name} | null`, declaration-ordered
`kinds`, `states`, `relations`, and `label_rules` records from the validated model;
`transitions` contain `name`, `kinds` (null for all), `from`, `to`, `field_schema`,
and human-readable `preconditions`. `field_schema` is a closed JSON Schema object
with `properties` and `required`, generated recursively from field descriptors.
Return `duplicates: {key, candidates: IssueRow[]}[]` in kind/number order and
`server: {read_only: boolean, sync_enabled: false}`. Required label arrays and
precondition arrays are present even when empty. No identity management is implied.

Configured input choices use enums generated from that model, including the
special `inconsistent` state filter. When there are no kinds/series, omit those
inapplicable input properties and reject them if submitted. Schemas remain fixed
for the process. Do not expose unimplemented tools in a partial milestone.

Validation errors contain JSON Pointer paths and actionable messages, ordered by
parameter/declaration order, then nested record-name order and array index. A
transition excluded by kind is invalid at `/name`; a valid transition with the
wrong state returns its allowed source states. Backend read failures are not
missing refs or failed preconditions. Unsupported protocol messages/uninterpretable
calls and unexpected backend failures use protocol/internal errors. After a write
may have started, prefer its truthful `partial`/`conflict` effect report instead
of losing completion evidence in a generic error. `remote_error` is reserved for
future sync; local-only handlers do not emit it.

## Module ownership and shared interfaces

These are responsibility boundaries, not instructions to create empty modules.

| Owner | Inputs and outputs | Must not own |
|---|---|---|
| Shared model | Full entity IDs, raw native issue/comment records, native status, revision evidence, identity records, typed failures | Process execution or workflow interpretation |
| CLI adapter | Repository-bound reads and individual concrete mutations; explicit completion evidence | Key allocation, lifecycle policy, retry decisions |
| Configuration/domain | Immutable workflow, key/ref index, state/relations, field schemas and semantic intent | Subprocesses, transport, hidden environmental reads |
| Write planner/executor | Validated intent, durable operation evidence, ordered effects and reconciliation | An independent copy of workflow rules |
| MCP/application | Launch capabilities, backend/domain wiring, public results and text rendering | Storage-format decoding or a second validation model |

The shared vocabulary below fixes the seam without creating production modules:

| Value/operation | Required contract |
|---|---|
| `IssueId`, `CommentId`, `IdentityId`, `GitRevision` | Distinct validated full-ID types, never interchangeable display strings. |
| `RawComment` | Full comment ID, full author ID/name, raw message including metadata, nullable creation time/edit flag. |
| `RawIssue` | Full ID, raw title, native status, label set, creation/update timestamps, body `RawComment`, ordered ordinary comments, full revision. |
| `TrackerSnapshot` | Complete raw issues, issue/identity ref maps, selected identity, consistency evidence; no workflow interpretation. |
| `read_snapshot` / `read_issue` | Return complete records or typed backend failures; no hidden truncation, implicit adoption, or sync. |
| `apply_effect` | One prepared primitive, expected before/after fields, explicit invocation result; no workflow policy or automatic retries. |
| `revision_chain(base, tip)` | Ordered full revision/parent IDs; preserve missing objects and non-linear histories as distinct failures. |
| `resolve_commit` / `resolve_branch` | Found/missing/ambiguous/error distinctions, using validated Git inputs; no arbitrary commands. |
| `is_ancestor(ancestor, descendant)` | Boolean only for a successful Git ancestry query; backend error is separate. |
| `Workflow` / `IssueIndex` | Immutable validated declarations and full-ID keyed records; own key/state/relation interpretation. |
| `WritePlan` / `OperationRecord` | Exact requested semantics, expected materialization, ordered effects, evidence and durable format from the recovery contract. |

Backend failures distinguish `locked`, unavailable executable/repository/identity,
invalid output, command failure, timeout, and cancellation; attempted writes also
carry `not_started` versus `may_have_applied`. A fake process runner can supply
stdout/stderr/exit/timeout evidence without a live subprocess. Core domain code
accepts records and explicit Git facts, never a repository path or process handle.

Planned disjoint write scopes after shared interfaces exist: T-002 owns
`src/backend/` and its fixtures; T-003 owns `src/config/` and `src/domain/` and
their tests. Shared `src/model.rs`, `src/lib.rs`, `src/main.rs`, manifests, and
cross-module registration remain coordinator-owned unless explicitly reassigned.
These are future scopes, not files that already exist or permission to create
branches. Later task scopes must be checked against the actual integrated tree.

The coordinator owns shared model interfaces, wire schemas, manifest/lockfile
changes, entry-point wiring, and shared documentation. Backend and domain work
can be assigned disjoint implementation paths only after their shared records
and failure contracts are fixed. A branch/worktree boundary does not by itself
make edits to shared interfaces independent.

Read tools must not call mutation primitives. Write handlers must enforce
launch capabilities at invocation as well as discovery. Do not advertise a tool
whose implementation is absent, and never let a configuration widen permissions.

Sync is outside the local-only scope. Do not implement or advertise `sync`,
accept a sync-enabling launch mode, or contact remotes during startup or ordinary
tool calls. Keep `server.sync_enabled` false. The future sync contract, including
preview and partial-result semantics, is separate work and must not block local
reads, writes, or workflow configuration.

## Validation interface

For Rust changes, use the repository's Cargo manifest and existing lockfile.
The baseline offline commands are:

```sh
cargo fmt --all -- --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo build --offline --locked --all-targets
cargo test --offline --locked --all-targets
```

Run focused tests first. An unavailable package, tool, or target is a reported
prerequisite, not permission to install or synchronize dependencies. `cargo
metadata --offline --locked --no-deps --format-version 1` discovers targets; it
does not validate compilation or test behavior.

For prose-only changes, check local links, examples, preserved public design
references, and `git diff --check`; do not run unrelated code checks to imply
contract verification. Capability probes use disposable repositories and local
remotes, never the project tracker as a mutation fixture. Fixtures may use
synthetic identities, but production code must not manage identities.
