# Local write planning and recovery

This contract assumes [one MCP server and serialized operations](implementation-contracts.md#native-locking-and-mutation-evidence).
It uses the native CLI for mutations, structured current-issue reads, server-owned
comment metadata, and ordinary read-only Git revision/parent queries. It does not
require decoding git-bug's internal operation blobs. Direct CLI writers are not
atomically excluded; evidence checks detect interference, not authenticate who
performed a matching operation.

## Planning boundary

Resolve refs to full identities, normalize parameters, establish a consistent
snapshot, and validate workflow fields, labels, and prerequisites before any
mutation. Use the same planner for a dry run and execution. Preflight the encoded argument
sizes of every effect, including the complete carrier, before writing history.
Do not switch preserving edits to the trimming stdin path. Record versions of
related issues and resolved branch tips used by predicates; the target's version
alone does not cover them. Exclude the target from independent related-issue
facts: self-relations use its validated before-state, while its own subsequent
changes are checked against the expected plan prefix.

For an existing issue, a normalized request includes tool name, target full ID,
transition name when applicable, requested changes/fields, and reason. Normalize
ref/commit fields to full IDs and label sets to sorted unique arrays. Preserve
omission versus an explicit empty value where it changes behavior. Transport
parameters (`dry_run`, `expect_version`) are not effect identity. An optional
idempotency key is a separate exact-string lookup key, not part of user content.

A fingerprint is SHA-256 of canonical JSON for
`{"request": NORMALIZED_REQUEST, "workflow": WORKFLOW_DIGEST}`. It is not a
security signature. Workflow changes
cannot silently reinterpret pending effects; restart with a different workflow
requires reconciliation rather than blind replay.

### Ordered effects

Each effect has a zero-based `step`, an `action`, and the prepared values necessary
for that primitive. Omit unchanged mutations: even an already-closed status
command can create another git-bug revision. Label additions/removals are each
one set-valued primitive, not a series of independently planned labels.

| Tool | Ordered plan |
|---|---|
| `create_issue` | `create` with body-carried intent; add kind/default-state/ordinary labels; set status if the default is closed; `finalize`. |
| `update_issue` | Append intent/history `comment`; change title; change body; remove labels; add labels; `finalize`. |
| `transition` | Append intent/history `comment`; remove obsolete state labels; add target state label; change status; `finalize`. |
| `add_comment` | One `comment` effect carrying its complete keyed record when a key is supplied; no dry run. |

Skip inapplicable/unchanged middle effects and number the remaining plan
contiguously. `finalize` edits the carrier's metadata without changing its visible
text. It makes completion durable, rather than relying on an in-memory successful
return. The body/comment ID comes from a read, not a synthesized identifier.

Creation is the exception to history-before-mutation: no issue exists to receive
a prior comment, so the first body contains its intent. Subsequent metadata must
not be postponed to a second, deduplication-critical creation command.

A new update with no requested change parameter is invalid. With requested
parameters but no effective change, return `noop` without appending history.
A transition may intentionally record an event even when its target state is
unchanged; its history and completion effects still apply. Add/remove overlap is
invalid, not order-dependent. Preconditions apply before the history effect.

## Durable envelope

Use one reserved final line on a carrier, separated from nonempty visible text
by exactly two LF characters. An empty visible body stores the envelope alone:

```text
<!-- issue-tracker-mcp:v1 HEX -->
```

`HEX` is lowercase hexadecimal encoding of the UTF-8 canonical JSON record.
Hex avoids comment-delimiter and line-breaking ambiguity. A valid envelope is
recognized only at the end of the message, with an exact schema/version; remove
only its two separator LFs and envelope when presenting nonempty visible text;
an envelope-only message has empty visible text. Do not trim body updates while
stripping metadata. Reject user content whose final line
starts with the reserved `<!-- issue-tracker-mcp:` prefix. Inserted template data
cannot acquire metadata authority.

Malformed/unsupported reserved envelopes are not valid recovery records. Report
a backend integrity error for writes that need them rather than overwrite or
silently trust them. Reads retain malformed text with a diagnostic instead of
silently removing unknown user data. Well-formed records are not authentication:
someone with direct tracker write access can edit them.

A version-1 record has these members (all present; explicit null where stated):

| Member | Contract |
|---|---|
| `version` | Integer 1. |
| `tool` | `create_issue`, `update_issue`, `transition`, or `add_comment`. |
| `target` | Full issue ID, or null for a creation record whose carrier establishes identity. |
| `author` | Selected full identity ID for the operation; validate carrier authorship and recheck selection before further writes. |
| `key` | Exact idempotency key or null. |
| `request` | Canonical normalized request; sufficient to compare content and rebuild prepared effects. |
| `workflow` | Digest of the canonical validated workflow. |
| `fingerprint` | Digest of normalized request plus workflow. |
| `base_revision` | Target revision before the intent, or null for creation. |
| `before` | Target materialization evidence before the intent, or null for creation. |
| `facts` | Full related-issue revisions and branch-tip IDs used by the plan. Empty when none. |
| `effects` | Contiguous ordered effect records, including prepared values and `finalize` when applicable. |
| `phase` | `pending` or `complete`. |
| `completion_parent` | Revision immediately before writing the complete record; null while pending. |

Prepared effect values are closed records: `create` has full stored title and
normalized visible body; `comment` has normalized visible text; `title` has full
stored title; `body` has exact visible replacement and the retained creation
record, if present; label effects have sorted labels; `status` has native status;
`finalize` has no caller-controlled value. The carrier envelope is added by the
executor, not recursively embedded in the prepared body/comment value.

Materialization evidence contains title/body digests, native status, sorted
labels, and the ordered existing ordinary comments as `[full ID, full author ID,
raw-message digest]`. Exclude timestamps, display names, and issue revision from
this value; they are not requested effects. Body identity comes from the current
body comment. The operation's own carrier is checked separately against its
expected visible text and exact record, avoiding a self-referential digest. All
other metadata remains part of raw-message evidence. Preserve old comment IDs;
never match old comments by text alone.

Exact nested record shapes (IDs/digests are validated strings):

```ts
type CommentEvidence = { id: string, author: string, raw_sha256: string }
type Materialization = {
  title_sha256: string
  body: CommentEvidence
  status: "open" | "closed"
  labels: string[]
  comments: CommentEvidence[]
}
type Facts = {
  issues: { id: string, revision: string }[]
  branches: { name: string, revision: string }[]
}
type PreparedEffect =
  | { step: number, action: "create", title: string, body: string }
  | { step: number, action: "comment", text: string }
  | { step: number, action: "title", title: string }
  | { step: number, action: "body", body: string, creation_record: object | null }
  | { step: number, action: "remove_labels" | "add_labels", labels: string[] }
  | { step: number, action: "status", status: "open" | "closed" }
  | { step: number, action: "finalize" }
```

`before` is `Materialization | null`; `facts` is `Facts`, sorted by ID/ref name;
`effects` is `PreparedEffect[]`. `creation_record`, when present, must validate
as the complete version-1 creation record, not an arbitrary JSON object. Text
hashes use the exact UTF-8 bytes of the string (not its JSON-quoted encoding).
The body/ordinary-comment fields retain their full IDs and author IDs. Creation
starts with null `before` and derives its initial expected fields from `create`.

Existing creation records live in the body and must survive later server-generated
body updates. Compose the new visible body with that existing record; its original
request/key is not replaced by the new body. Update/transition records live in
their own history comments. Server operations must not edit other history or erase
older retry evidence. The server exposes only visible text, but must read full
raw messages internally.

### Metadata lifetime

Removing the required carrier metadata removes retry protection. An external CLI
edit that replaces a body/comment can erase its record. Current-view lookup may
then find no record of the previously used key, especially after restart. The
server treats such a key as unused, subject to ordinary validation/version checks;
the call can create a duplicate. It cannot promise to detect the loss or return
conflict when no surviving evidence identifies the earlier operation.

This applies to both completed deduplication records and pending recovery intent.
Content-based update/transition recognition also ends when its required record
is erased; an unrecognized call follows normal new-operation checks. No historical
key lookup or separate durable index restores erased protection. Do not infer a
past operation merely from similar visible text.

This limit does not permit the server to erase records itself or ignore known
interference. A live operation that observes its carrier disappear must stop and
report conflict/uncertain effects using its retained evidence. An absent record
is distinct from a present malformed, unreadable, or incompatible record; the
latter still follows integrity/conflict handling, never unused-key fallback.

A keyed add-comment record is `complete` in the same append command, with the
pre-append target revision as `completion_parent`; it needs no second finalize
write. Unkeyed comments need no durable deduplication record. Unkeyed creation
still needs intent for its multi-step execution, but its content is never a
repository-wide retry key.

## Execution and interruption

Hold the in-process operation permit across reads, planning, writes, and
reconciliation. Before each primitive, check target evidence and the related
facts on which it depends. A changed fact causes conflict; do not silently replan
an already-partial operation. Own lifecycle effects are checked against the
expected plan prefix, not mistaken for external source-state changes.

For the supported CLI adapter, each changed primitive creates exactly one
single-parent issue revision. The first creation revision has no parent. Verify
this behavior through disposable adapter tests; never extrapolate it to an
unknown backend/version. Capture the full revision before/after each command and
check the expected materialization. A zero exit is not by itself durable proof;
a failure or cancellation is not proof of no write.

After an interrupted command, obtain a fresh consistent read:

1. If revision and materialization still equal the before-state, the attempted
   effect is confirmed remaining.
2. If a single-child revision and expected after-state agree, the effect is
   confirmed applied under the supported single-server model.
3. If reads fail, mark the attempted effect unknown; later unattempted effects
   remain confirmed remaining. Preserve earlier confirmed effects.
4. If evidence shows incompatible edits, missing/replaced intent, rewritten
   history, or a merge, return conflict with effect evidence; do not roll back.

Before-command native lock failure is `locked` when no effect was attempted.
A later lock failure is a partial result preserving previous effects. If no
current issue row/version can be established, omit the row and use null version
where the outcome permits it. Never fabricate current state from the plan.

When all business effects are verified, set `phase: complete` and
`completion_parent` to their resulting revision, then edit the carrier. Verify
that finalization creates the expected single child and preserves visible text.
Only then return `done`. If finalization is uncertain, report it as an unknown
step; a restart can inspect the complete record without repeating business work.

## Restart and eligible retries

After syntax, identity, and normalized-content checks, inspect retry evidence
before applying new-operation source-state/precondition/version checks. Otherwise
a successful transition would reject its own retry merely because it changed
state. Do not bypass validation for a different request, workflow, target, or
key. Safe retries must retain the original prepared values, not reallocate a key
or rerender history from newly changed external facts.

An existing pending intent must be reconciled before unrelated new mutations on
that issue. Return conflict with a retry/inspection hint instead of layering a
second operation over uncertain effects. Reads remain available. If external
interference prevents safe completion, report the exact confirmed/unknown work
for manual reconciliation; the server does not silently mark the old operation
complete or rewrite its intent. There is no implicit abort/rollback API.

For a pending update/transition, compare current materialization against each
prefix of the stored plan, accounting separately for its unique carrier. A safe
prefix must have a linear revision chain from `base_revision` with exactly one
revision for the history append plus each applied changed primitive. The expected
carrier, existing comments, and full target state must all agree. Accept only one
matching prefix; otherwise return conflict or unknown completion, not a guess.
Use revision/parent IDs only; no git-bug operation-blob decoder is required.

For creation, use the creation revision as the root of the corresponding linear
chain. Discover the new full issue/body IDs from structured reads. A pending
creation record describes the chosen key and final labels/status, not a fresh
allocation on restart. Keyed creation scans open and closed issues for its key;
multiple matches are conflict, not permission to select one or create another.
No match follows the new-operation path, including when a prior record was
removed and is no longer discoverable; the metadata-lifetime limit applies.

Linear-count checks detect additional/reverted edits and unsupported merged
history. They do not prove authorship if an external writer exactly mimics a
planned effect. This is the documented external-writer limitation, not an atomic
compare-and-swap or adversarial integrity guarantee.

A complete record's `completion_parent` anchors the completed write. For
content-based update/transition retries, it is immediate only while the current
tip is the expected direct child of that parent and materialization still agrees.
Return `noop` without appending history. A later write ends that immediate-retry
window: enforce `expect_version` for a new call. Never treat an incompatible
pending record as a completed operation merely to escape recovery checks.

A matching keyed create/comment record that is complete returns `noop` and the
currently observed issue even after later edits; it does not restore old content.
The complete record must be intact and its completion parent still in history.
Same retained key with different normalized content fails at `/idempotency_key`.
Erased records provide neither deduplication nor content-mismatch protection.
A pending keyed operation resumes only with compatible evidence. Changed workflow
or unreadable/multiple key records requires explicit conflict handling, not reuse.

Without a key, a later create/comment call is a new operation, even with identical
content. During one still-live call, the executor may reconcile creation against
its captured before/after issue-ID sets and exact intent. After losing that
context, it must not claim safe deduplication from matching text alone.

## Outcomes and dry runs

`applied`, `remaining`, and `unknown` partition the operation's planned effects;
report step/action pairs in plan order, without embedding potentially large user
text in the outcome. An unknown step is never also remaining. Conflict after
partial execution retains the same evidence. Recovery first reconciles unknown
steps; it cannot blindly repeat create/comment/finalize commands.

Dry runs validate the same request, projected state, predicates, and retry
eligibility, but create no history, key reservation, or metadata. A new valid plan
returns `done` with preview; an already-complete eligible retry returns `noop`.
A pending retry previews only remaining known effects, or reports uncertainty if
it cannot establish them. Dry run does not imply future readiness against direct
external edits. `add_comment` deliberately has no dry-run parameter.

Fault-injection tests must cover interruption before/after every primitive,
including history and finalization; lost successful replies; stale version on a
recognized retry; process restart; rewritten/missing markers; external edits and
merges; unchanged operations; keyed/unkeyed creation/comments; and unreadable
reconciliation. Missing-marker cases must distinguish live observed removal
(conflict) from absent metadata on a later/restarted lookup (new-operation checks,
with duplicate creation possible). Cover both keyed creation and keyed comments,
retained-record deduplication, malformed-record errors, and preservation by server
edits. Do not substitute happy-path command success for those tests.
