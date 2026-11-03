# git-bug MCP server: agent tool surface

## Purpose

Agents that track work in git-bug through its CLI have to remember the
project's workflow rules: which labels mean what, which labels change together,
what each history comment must contain, and when an issue may be closed. Every
step is a separate command, rules are easy to skip, and each command needs its
own approval when agents run in a sandbox.

This server gives agents a small set of tools over git-bug. A repository may
describe its workflow in a configuration (kinds of issues, lifecycle states,
transitions with required fields and preconditions); the server then enforces
it, records history in a uniform format, and reports results the agent can act
on. Without a configuration, it is a plain, structured git-bug interface.

This document specifies the tools and results an agent sees. Implementation
details (backend, configuration file format, precondition syntax, comment
templates, locking) are out of scope here; see
[Implementation boundaries](implementation-contracts.md).

## Concepts

- **Issue**: a git-bug bug.
- **Ref**: how an agent names an issue: a **key** defined by the issue's kind
  (for example `TASK-12`, `DEC-3`) or a git-bug **hash prefix**. See
  [Keys and refs](#keys-and-refs).
- **Kind**: a configured category of issue, backed by a label. A kind may define
  a key pattern and **series** (named number ranges used when assigning keys).
- **Status**: git-bug's native status, `open` or `closed`. git-bug has no other
  statuses. Agents never set it directly; it changes only through transitions.
- **State**: a configured lifecycle position. Each state maps to exactly one
  status plus at most one label (for example `in-review` = open +
  `state:in-review`, `wontfix` = closed + `resolution:wontfix`). Every issue is
  in exactly one state, or is reported as `inconsistent`. See
  [State consistency](#state-consistency).
- **Transition**: a named state change. It declares the kinds it applies to,
  the states it may start from, its target state, required fields, and
  preconditions. Applying it adds a rendered comment, swaps state labels, and
  changes status when needed, as one logical operation.
- **Relation**: a configured reference from one issue to others, parsed from the
  body (for example a `Depends on:` line). Relations are resolved on read and
  can be used by preconditions.
- **Version**: an opaque token identifying an issue's latest change. Writes may
  pass it as `expect_version` for optimistic concurrency.

### Without a project configuration

The server still works on any git-bug repository:

- Refs are hash prefixes only; there are no kinds, keys, or series.
- States are `open` and `closed`, mapping directly to status.
- Transitions are `close` and `reopen`, each requiring a `reason` field.

With a configuration, only the configured states and transitions exist.

## Keys and refs

- A key is stored as the title prefix `<key>: `. The `title` returned by the
  tools excludes it.
- Key patterns contain literal text and one number placeholder: `{n}` (no
  padding) or `{n:0W}` (zero-padded to width `W`). Examples: `TASK-{n}`,
  `T-{n:03}`.
- Key matching is case-insensitive and compares the number by value, so
  `task-012`, `TASK-12`, and `Task-12` are the same key.
- Hash prefixes must have at least 7 hexadecimal characters.
- A ref is first interpreted as a key. If it matches no key, it is interpreted
  as a hash prefix. If both interpretations match different issues, the result
  is `ambiguous`.
- Outputs use a unique formatted key when available; otherwise they use the
  shortest unambiguous hash prefix of at least 7 characters. Duplicate keys and
  key/hash collisions must not produce an ambiguous canonical ref.
- `id` is a 7-character display prefix, not a unique identifier. `full_id` is the
  full git-bug issue ID. Full IDs are accepted as exact issue identities before
  key interpretation, so ambiguity results always provide usable candidate refs.

## State consistency

An issue's state is derived from its status and labels:

- With exactly one state label, the issue is in that state, provided the
  state's status matches the issue's status.
- With no state label, the issue is in the configured unlabeled state for its
  status (for example `todo` for open, `done` for closed).

The issue is `inconsistent` if it has more than one state label, if its state
label's status disagrees with the issue's status, or if it has no state label
and the configuration defines no unlabeled state for its status. This happens
when issues are edited outside the server.

## Common rules

- The deployment model is one MCP server per repository, shared across linked
  worktrees. It serializes tracker operations within the process. Direct CLI
  writers can still interleave between native commands: version checks detect
  observed conflicts but do not provide cross-process atomic compare-and-swap.
- Every tool accepting `ref` accepts any ref form.
- Only `transition` changes state or status. `update_issue` rejects state
  labels and kind labels.
- Configured kinds, states, series, and transition names appear as enums in the
  tool input schemas, so valid values are visible without calling
  `describe_workflow`. The tool list and schemas remain fixed for the server
  process.
- Every issue write returns the observed issue summary when available, not a
  fabricated post-write state. Read bodies/comments with `get_issues`. A failure
  with unreadable state can omit `issue` and must report uncertain effects.
- Where supported, `dry_run: true` validates input and preconditions and returns
  a preview of the effects without writing anything. `add_comment` deliberately
  has no dry-run parameter.
- Long text is truncated explicitly, never silently; `truncated` says what was
  cut and how to fetch the rest.
- Server metadata embedded in comments (for retry detection) is stripped from
  returned text.

### Retries

Retry behavior depends on the operation and the available recovery evidence.
Unkeyed creation and comment calls are not safe to repeat automatically after a
timeout: the first call may have succeeded, and repeating it can create a
duplicate. `sync` has separate remote-error handling and is not retried blindly.

- **`transition` and `update_issue`** are recognized by content. The server
  writes the history comment first, tagged with a fingerprint of the call
  (tool, transition name, normalized fields); label and status changes follow.
  A matching intent record plus compatible revision/state evidence identifies
  an eligible retry. It completes confirmed remaining steps or returns `noop`.
  A matching comment alone is not enough to replay a write over later edits.
- **`create_issue` and `add_comment`** accept an optional `idempotency_key`,
  because identical content may be intentional. While the retry record remains
  intact, a matching completed call returns `noop` and the existing issue; a
  pending call resumes only with compatible evidence. Reusing a retained key
  with different content fails with `invalid_fields`. Keys are scoped to the
  repository for `create_issue` and to the issue for `add_comment`. Without a
  key, these calls are not deduplicated.

**Removing retry metadata removes retry protection.** For example, replacing an
issue body or comment through the CLI can erase its retry record. A later call
with the same key can then be treated as new and create a duplicate; after
restart, the server may have no evidence that the key was used. Content-based
retry recognition also depends on retaining its record. The server preserves
records during its own edits, but does not recover erased records from a separate
index or historical key lookup. Ordinary validation and `expect_version` checks
still apply; metadata removal does not bypass them. A retained but malformed or
unreadable record is an error, not evidence that a key is unused.

Content-based detection covers immediate retries. A completed operation followed
by other writes is no longer an immediate retry; without `expect_version`, a
matching call can be a new operation. Recognized incomplete operations with
observed incompatible changes return `conflict`, never automatic replay. This
includes metadata removal observed during a live call, but does not promise to
detect a record that disappeared before retry lookup. Recognized safe
retries are checked before rejecting the version change caused by that operation
itself. Recovery preserves completed steps and never rolls back automatically.
Separate CLI commands do not form an all-or-nothing transaction.

### Text and unavailable metadata

- Creation trims surrounding whitespace from title/body; title updates and new
  comments also trim. Body updates preserve their text. The same operation-specific
  normalization is used for validation, fingerprinting, preview, and execution.
  Internal whitespace and line endings are not otherwise rewritten.
- A missing comment creation time or edit flag is returned as `null`, never an
  invented date or `false`. Nullable metadata does not affect comment identity,
  text, ordering, or issue revision checks.
- Server retry metadata is not user text. Clients must not submit the reserved
  final-line metadata envelope described in [Write recovery](write-recovery.md).

## Result shapes

```ts
type IssueRow = {
  ref: string            // canonical ref
  id: string             // 7-character display prefix; not necessarily unique
  full_id: string        // stable, unambiguous git-bug issue identity
  title: string          // without the key prefix
  kind: string | null
  state: string          // configured state, or "inconsistent"
  status: "open" | "closed"
  labels: string[]       // all labels, including kind and state labels
  updated: string        // ISO 8601
  diagnostics?: { code: string, message: string }[] // malformed kind/key claims
}

type Issue = IssueRow & {
  body: string
  comments: Comment[]            // excludes the body
  relations: Relation[]
  available_transitions: string[] // names whose kind and source state match;
                                  // preconditions are not evaluated here
  version: string
  inconsistency?: { status: string, state_labels: string[] }
  truncated?: {
    body?: boolean
    comments_omitted?: number
    retrieve: Retrieval
  }
}

type Comment = {
  id: string             // full comment ID
  author: string
  created: string | null // ISO 8601, or unknown
  edited: boolean | null // unknown is distinct from false
  text: string           // server metadata stripped
  transition?: string    // set when the comment was written by a transition
  truncated?: true
  retrieve?: Retrieval   // present with truncated
}

type Retrieval = {
  tool: "get_issues"
  arguments: { refs: string[], comments: "all", max_chars: null }
}

type Relation =
  | { name: string, ref: string, title: string, state: string, status: string }
  | { name: string, raw: string, unresolved: "not_found" | "ambiguous" }

type Effect = {
  step: number           // zero-based index in this operation's ordered plan
  action: "create" | "comment" | "title" | "body"
        | "remove_labels" | "add_labels" | "status" | "finalize"
}

type Effects = {
  applied: Effect[]       // confirmed completed
  remaining: Effect[]     // confirmed not yet executed
  unknown: Effect[]       // completion cannot currently be established
}

type Outcome =
  | { code: "done" | "noop" | "not_found" | "locked" }
  | ({ code: "partial" } & Effects)
  | { code: "ambiguous", candidates: IssueRow[] }
  | { code: "wrong_state", actual: string, valid: string[] }
  | { code: "precondition_failed", reasons: { path: string, message: string }[] }
  | { code: "invalid_fields", errors: { path: string, message: string }[] }
  | { code: "conflict", current_version: string | null, effects?: Effects }
  | { code: "remote_error", message: string } // deferred sync only

type WriteResult = {
  outcome: Outcome
  issue?: IssueRow       // state after the write (or unchanged, on failure)
  preview?: {            // dry runs only
    key?: string         // provisional key for create_issue
    comment?: string
    add_labels?: string[]
    remove_labels?: string[]
    status?: "open" | "closed"
  }
  hint?: string          // actionable next step on failure
}
```

## Outcomes

| Outcome | Meaning | Expected agent reaction |
|---|---|---|
| `done` | The write was verified, or the dry-run plan validated. | Continue. |
| `noop` | Already applied; nothing changed. | Continue. |
| `partial{applied, remaining, unknown}` | The operation stopped; completion may be uncertain. | Reconcile unknown steps before continuing; never blindly repeat a non-idempotent step. |
| `not_found` | No issue matches the ref. | Check the ref; search with `list_issues`. |
| `ambiguous{candidates}` | The ref matches several issues. | Retry with a longer prefix or a candidate's ref. |
| `wrong_state{actual, valid}` | The transition does not start from the current state. | Use one of `valid`, or report. |
| `precondition_failed{reasons}` | Transition preconditions are unmet. | Resolve the reasons or report them. |
| `invalid_fields{errors}` | Input failed validation; all errors listed. | Fix every listed field and retry. |
| `conflict{current_version, effects?}` | Stale version or incompatible interference. Confirmed/uncertain effects are retained. | Re-read and decide; do not overwrite intervening changes. |
| `locked` | The repository is busy. | Retry later. |
| `remote_error{message}` | `sync` failed at the remote. | Report; do not retry blindly. |

### Mapping to MCP

- `done` and `noop` are normal tool results.
- Every other outcome is a tool result with `isError: true`. Structured content
  is still present, so the agent can read the outcome's details and `hint`.
- Protocol-level errors are reserved for requests the server cannot interpret
  and for internal failures.
- Read tools do not fail as a whole for missing issues: `list_issues` returns no
  rows, and `get_issues` reports per-ref outcomes. Whole-call validation, lock,
  or consistency failures return `{ outcome: Outcome, hint?: string }`.

The table abbreviates the tagged JSON objects defined above. Error paths are
JSON Pointers into arguments (for example `/fields/checks/0/outcome`) or configured
preconditions (for example `/preconditions/1`). See
[Wire details](implementation-contracts.md#wire-details) for deterministic ordering,
pagination, normalization, and validation rules.

## Text rendering

Each result carries structured content, which is authoritative, and a compact
text rendering of the same information for clients that only pass text to the
model:

- An `IssueRow` is one line: `TASK-14 [in-progress] Title (label, label)`.
- An `Issue` is its row line, then the body, then each comment headed by its
  id, author, date (or `date unknown`), and transition name if any. Truncated text
  is explicitly marked with retrieval guidance; unknown edit status is not shown
  as unedited.
- A `WriteResult` is the outcome on the first line, then the issue row, then the
  preview or hint.

## Tools

### `describe_workflow`

Describes the repository's workflow and the server's capabilities. Agents
normally need it once per session, or to read transition field schemas.

Parameters: none.

Returns:

- `identity`: `{ id, name }` for the selected git-bug identity, or `null` when
  none is selected. Read-only operation needs no identity; writable startup
  requires an existing selected identity and never creates/adopts one.
- `kinds`: label, key pattern, series, default state, required labels.
- `states`: status and label of each state.
- `transitions`: kinds, source states, target state, field JSON Schema, and a
  human-readable list of preconditions.
- `relations`: names and how they are written in bodies.
- `label_rules`: namespace constraints (for example exactly one `kind:` label).
- `duplicates`: keys currently assigned to more than one issue.
- `server`: `{ read_only, sync_enabled }`.

### `list_issues`

Finds issues by structured filters.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `kind` | string \| string[] | any | Configured kind(s). |
| `state` | string \| string[] | any | Configured state(s), or `inconsistent`. |
| `status` | `open` \| `closed` | `open` if `state` is not given, otherwise any | Native status. Use `state` for finer filtering. |
| `labels` | string[] | none | Issues must have all listed labels. |
| `text` | string | none | Full-text search over titles, bodies, and comments. |
| `sort` | `key` \| `updated` \| `created` | `key` | See below. |
| `limit` | integer | 20 | 1 to 100. |
| `cursor` | string | none | From a previous `next_cursor`. |

Sorting by `key` orders keyed issues by kind (in configuration order), then by
number, followed by issues without a key, oldest first. `updated` and `created`
sort newest first.

Returns `{ rows: IssueRow[], next_cursor? }`.

### `get_issues`

Reads one or more issues in full.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `refs` | string[] | required | 1 to 20 refs. |
| `comments` | `all` \| `none` \| `{ last: n }` \| `{ since: comment_id }` | `all` | `since` is exclusive. |
| `relations` | boolean | `true` | Resolve relations to related issues' refs, titles, and states. |
| `max_chars` | integer \| null | 8000 | Per body and per comment; `null` disables truncation. |

Returns `{ results: (Issue | { ref: string, outcome: Outcome, hint?: string })[] }`,
in requested order, retaining duplicates. Each missing/ambiguous ref has its own
outcome, including full-identity candidates. One bad ref does not hide valid
entries. Malformed whole-call parameters fail validation before any reads.

### `create_issue`

Creates an issue in its kind's default state.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `kind` | string | none | Without a kind, the issue gets no kind label and no key. |
| `title` | string | required | Without the key prefix; the server adds it. |
| `body` | string | required | Markdown. |
| `series` | string | none | Required when the kind defines series; selects the number range for the key. |
| `labels` | string[] | none | Additional labels. Kind and state labels are rejected. |
| `idempotency_key` | string | none | Deduplicates retries while the retry record is retained; see [Retries](#retries). |
| `dry_run` | boolean | `false` | Preview includes the provisional key. |

Returns `WriteResult`. Fails with `invalid_fields` for missing required labels,
an unknown series, or an exhausted number range.

### `update_issue`

Edits an issue's title, body, or non-state labels. The required `reason` is
recorded as a comment, so edits never disappear from the history.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `ref` | string | required | |
| `title` | string | none | The key prefix is preserved automatically. |
| `body` | string | none | Replaces the body. |
| `add_labels` | string[] | none | Kind and state labels are rejected. |
| `remove_labels` | string[] | none | Kind and state labels are rejected. |
| `reason` | string | required | Why the change was made. |
| `expect_version` | string | none | Fails with `conflict` if stale. |
| `dry_run` | boolean | `false` | |

At least one change is required. Returns `WriteResult`. Rejected state labels
come with a `hint` naming the transitions that set them.

### `add_comment`

Adds a free-form comment.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `ref` | string | required | |
| `text` | string | required | Markdown, non-empty. |
| `idempotency_key` | string | none | Deduplicates retries while the retry record is retained; see [Retries](#retries). |
| `expect_version` | string | none | Fails with `conflict` if stale. |

Returns `WriteResult`.

### `transition`

Applies a configured transition: checks the kind, source state, fields, and
preconditions; then adds the rendered comment, swaps state labels, and changes
status when the target state requires it.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `ref` | string | required | |
| `name` | string | required | Enum of configured transitions. |
| `fields` | object | `{}` | Validated against the transition's schema from `describe_workflow`. |
| `expect_version` | string | none | Fails with `conflict` if stale. |
| `dry_run` | boolean | `false` | Evaluates preconditions; previews the comment and label/status changes. |

Returns `WriteResult`.

- A dry run is the way to ask whether an issue is ready for a transition: it
  reports every unmet precondition in `precondition_failed{reasons}`.
- Issues in the `inconsistent` state accept only transitions configured to start
  from any state, so repairs are recorded like any other change.
- Field types available to configurations: `text`, `bool`, `enum`, `ref`
  (must resolve), `commit` (must exist in the repository), lists of these, and
  records of these; any field may be optional.
- Precondition checks are read-only. Examples: related issues are closed, a ref
  exists, a label is present or absent, a commit is an ancestor of a branch.

### `sync` (deferred)

Sync is outside the local-only scope. The server does not expose this tool or
accept a sync-enabling mode; `server.sync_enabled` is false. No local operation
implicitly contacts a remote.

The following describes the future tool's design intent, not an available or
finalized contract. Preview behavior, partial-result reporting, and interaction
with read-only mode must be settled before sync is implemented.

Exchanges issues with a remote when explicitly enabled at launch.

| Parameter | Type | Default | Description |
|---|---|---|---|
| `direction` | `pull` \| `push` | required | |
| `remote` | string | `origin` | |
| `dry_run` | boolean | `false` | For `push`, lists the issues that would be published. |

Returns `{ outcome, new: string[], updated: string[] }`, listing refs so the
agent can re-read only what changed:

- For `pull`, `new` lists issues that did not exist locally, and `updated`
  lists local issues that received remote changes.
- For `push`, `new` lists issues the remote did not have, and `updated` lists
  issues for which the remote received new changes.

## Server modes

Modes are chosen when the server is launched, not by repository content,
because a cloned repository is untrusted input.

- **Default**: all tools except `sync`.
- **Read-only**: only `describe_workflow`, `list_issues`, and `get_issues`;
  suitable for reviewers.
- **Sync enabled (deferred)**: a future mode for adding `sync`; not accepted in
  the local-only scope.
- The repository is fixed at launch; no tool accepts a repository path.

Workflow configuration is read and validated once at startup. Invalid
configuration prevents startup; absent configuration uses the unconfigured
workflow described above. Workflow rules remain fixed for the server process.
Configuration file changes take effect only after restarting the server; there
is no file watcher or reload mechanism.

## Design decisions

- **One `transition` tool, not one tool per transition.** The tool list stays
  the same across repositories, and transition names still appear as an enum.
  Field schemas come from `describe_workflow` rather than per-tool input
  schemas, because many clients handle `oneOf` schemas poorly. The cost is that
  clients apply one approval setting to all transitions.
- **No status parameter anywhere.** Lifecycle changes have exactly one path, so
  an issue cannot be closed without its resolution state, comment, and
  preconditions.
- **States are labels, not hidden metadata.** Labels are visible and repairable
  with the plain git-bug CLI, which cannot write metadata. The cost is that
  anyone can create inconsistencies; the server reports them instead of
  guessing.
- **One issue per call.** Transitions never modify several issues at once
  (promoting an idea is `create_issue` followed by `transition`), so a failure
  stays local to one issue and is easy to retry.
- **Writes record intent before later effects.** Updates/transitions start with
  a history comment; creation carries intent in the body. If interrupted, an
  eligible retry can use retained intent and compatible evidence to complete
  confirmed remaining steps.
- **Modes and the repository are fixed at launch.** The server usually runs
  outside agent sandboxes, so neither repository content nor tool arguments may
  widen what it can do.
- **Read-only Git checks only; no Git writes, no hooks.** The tracker records
  work; it does not manage working state. Combining tracker and Git writes
  would create half-applied changes across two systems, and hooks would let
  repository content run commands outside the sandbox.
- **Structured filters only.** Building git-bug query strings from user input
  breaks on labels containing `:` and invites injection.
- **Explicit outcomes and hints.** The agent decides its next step from the
  result rather than from error text.
- **Per-ref results for batch reads.** One missing issue does not hide the
  others.
- **Server-rendered comments.** History is uniform across agents and sessions,
  and transition comments can be identified when read back.

## Non-goals

- Deleting issues.
- Managing identities.
- Bridges to other trackers.
- Passing raw git-bug query-language strings.
- Git working-state changes: branches, worktrees, commits, merges.
- Hooks or running commands on transitions.

## Example

With a configuration defining kind `task` (key `TASK-{n}`), states `todo`,
`in-progress`, `in-review`, and `done`, and a `depends_on` relation:

```ts
list_issues({ kind: "task", state: "todo" })

transition({ ref: "task-12", name: "start", dry_run: true })
// → precondition_failed: depends_on TASK-9 is in-review, not closed

transition({ ref: "TASK-14", name: "start", fields: { assignee: "agent-2" } })
// → done; issue.state = "in-progress"

transition({ ref: "TASK-14", name: "submit", fields: {
  commit: "def5678",
  checks: [{ command: "make test", outcome: "passed" }] } })
// → done; issue.state = "in-review"

transition({ ref: "TASK-14", name: "submit", fields: { ... same ... } })
// → noop

create_issue({ kind: "task", series: "core", title: "Cache parsed input",
  body: "...", idempotency_key: "agent-2:cache-task" })
// → done; issue.ref = "TASK-15"
// repeated with the same idempotency_key, record retained → noop; issue.ref = "TASK-15"

update_issue({ ref: "TASK-14", add_labels: ["state:done"], reason: "..." })
// → invalid_fields; hint: "state labels change only through transitions: merge"
```
