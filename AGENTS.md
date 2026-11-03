# Agent working guide

This is a self-contained workflow for projects using git-bug, isolated task
worktrees, and independent reviews. Follow the user's explicit assignment and
any more specific project instructions. Procedures describe how to perform
approved work; they do not grant permission to start it.

## 1. Sources of truth and session setup

- Read the repository's overview, requirements, architecture, and coding
  conventions when present, once per session unless they change. Discover their
  actual paths; do not assume particular filenames or create missing documents
  merely to satisfy this guide.
- Read the assigned git-bug issue's current body and all comments before working.
  Later clarifications and decision resolutions may change the original scope.
- Stable documentation owns scope, design, conventions, and usage. Canonical
  schemas, manifests, and lockfiles own their respective technical declarations.
- git-bug owns tasks, dependencies, decisions and their history, progress,
  validation, ownership, branches/commits, reviews, integration, and follow-ups.
- Do not put completion logs, dates, commit hashes, issue counts, or current
  implementation snapshots in this guide, design documents, or skill templates.
  Update stable documentation only when explicitly requested or required by an
  approved design, convention, or usage change.
- Record decision answers and rationale on the relevant decision issue; close
  it only when resolved. Do not maintain a second decision-history table.
- Inspect the current branch, worktrees, and staged, unstaged, and untracked
  changes before acting. Preserve work you did not create.

Required reading within this guide:

- Everyone: sources of truth, scope/ownership, validation, and permissions.
- Coordinators: task selection, worktrees, assignments, reviews, and integration.
- Implementers: assigned scope, worktrees, coding conventions, and fix loop.
- Reviewers: review target/freeze, evidence, reporting, and validation restrictions.
- Anyone using the tracker: the git-bug section before any tracker operation.

## 2. Scope, ownership, and authorization

- Follow the explicit task. Do not take over another agent's `in-progress` work.
  Read previous comments before resuming interrupted, unowned work.
- Optional work requires explicit approval or a recorded scope decision. A
  feature's appearance in a design or idea issue is not approval to implement it.
- Ask about blocking decisions rather than guessing. Verify resolutions in the
  tracker, not merely from a task title or a closed label.
- One implementation agent, one task, one assigned branch/worktree. Implementers
  write only inside their assigned worktree and allowed paths; leave the primary
  checkout and sibling worktrees alone.
- The coordinator owns task assignments, tracker writes, shared documentation,
  and cross-task schema/interface changes. Include these shared changes when
  checking for conflicts. Agents return reports rather than racing to update
  git-bug or common files.
- For explicitly requested documentation-only work, the coordinator may edit
  the named documents in the current checkout without an implementation worktree.
  This exception grants no general source/configuration changes or commit
  permission. Assigned implementers remain worktree-restricted.
- Reviews are read-only: no source edits, fixes, commits, merges, tracker writes,
  or modifications to existing generated inputs.
- No unrequested commits, branches, pushes, merges, or branch/worktree deletion.
  Never sync tracker refs without an explicit request. Command execution
  permission is separate from authorization for the underlying task or action.
- Run independent read-only review automatically after implementation and
  validation of an authorized task; do not ask for separate review approval.
  In-scope review fixes and fresh re-review are part of the same workflow.
  If commits are not authorized, review the uncommitted changes using the
  baseline, complete file set, and content hashes required below.
- Stop completed tasks at the review gate after review and any in-scope fix loop;
  other tasks already selected in the same batch may continue. A clean review
  does not authorize commits, integration, or another batch.
- Record unrelated suggestions as `kind:idea` issues through the coordinator,
  not extra code. Do not delete issues except ones created by mistake in the
  current interaction; otherwise close with an explanation.
- Add dependencies only with approval, using the repository's established
  package manager and lockfile workflow. Do not silently install tools or replace
  the project's toolchain.

## 3. Selecting tasks and parallel batches

1. Establish whether the request is planning-only, a specific assignment, or an
   authorized general implementation continuation. Check for an existing batch
   and outstanding review gate before selecting anything new.
2. Inspect open `kind:task` and `kind:decision` issues, plus `in-progress` and
   `review-ready` issues. For general continuation, scan all open task candidates
   and read candidate bodies/comments, not just the first apparent ready task.
3. Verify every dependency explicitly by issue identity/title and status. A task
   is not ready if its prerequisite is unmerged, its required decision is
   unresolved, its optional scope lacks approval, or another agent owns it.
4. Inspect enough code and layout to identify write scopes and shared interfaces.
   Do not infer independence solely from titles. Unknown readiness is a blocker
   for that candidate, not for unrelated ready tasks.
5. Select the largest practical safe batch of independent ready tasks. Each must
   be independently implementable and testable from the approved integrated base
   in its own worktree, without depending on another task in the batch. Account
   for coordinator-owned shared changes and actual agent/resource capacity.
6. Resolve conflicts using recorded priority, then the repository's stable task
   ordering. Do not invent or split tasks merely to increase parallelism; avoid
   delegation overhead for trivial work. Respect explicit assignments and limits.
7. Announce the selected tasks, verified base, write scopes, and exclusions. Ask
   for any missing implementation, worktree/branch, or commit authorization.
   Planning-only requests do not authorize tracker changes or agent dispatch.
8. Within existing authorization, the coordinator marks assigned tasks
   `in-progress` and launches independent implementation assignments in parallel.
   Use available native subagents unless the user requests another mechanism.
9. Keep the batch fixed. Do not refill freed slots, replace blocked tasks, or
   start another batch while waiting at the review gate. Report blockers; wait
   for user confirmation before selecting another batch from an approved base.

A compact planning report should identify:

| Task | Dependency/decision evidence | Intended writes and conflicts | Selection or exclusion reason |
|---|---|---|---|

## 4. Worktrees, implementation, and commits

- The coordinator creates and assigns authorized branches from an approved base.
  Use the repository's ignored worktree location; default to `worktrees/` only
  when no convention exists and its creation/ignore setup is authorized. Verify
  the location is ignored rather than accidentally tracking nested checkouts.
- An exception allowing a prerequisite branch must be explicitly approved and
  recorded in both the assignment and tracker, with the prerequisite commit in
  the task's ancestry. Do not silently stack independent batch tasks.
- Keep concurrent write sets disjoint. Worktrees share Git metadata: separate
  directories do not make concurrent tracker/ref/index operations independent.
- Implement only the assigned acceptance criteria using existing conventions and
  dependencies. Include focused tests with behavior changes; do not postpone
  correctness checks to a later test-audit task.
- After validation, an implementer may commit its task only when authorized.
  Stage explicit paths; exclude generated inputs, unrelated work, and secrets.
  Preserve the user's configured author/committer identity; do not override it
  or add AI attribution or co-author trailers unless explicitly requested.
- Unless the repository specifies another format, use short, capitalized,
  imperative commit subjects without final punctuation. Add a body when useful.
- After a validated task commit, the coordinator records branch, worktree, base,
  commit, changed files, checks, and caveats; removes `in-progress`; adds
  `review-ready`; and keeps the task open until reviewed and integrated.
- If commits are not authorized or validation is blocked, report the actual
  uncommitted/blocked state. Do not invent a commit, claim readiness, or close the
  task. Automatic review of uncommitted changes does not waive the normal
  committed `review-ready` handoff.
- Direct documentation-only work covered by the checkout exception may be
  closed by the coordinator after completion and validation. State explicitly
  whether the changes are committed or uncommitted.

## 5. Agent assignments and implementation reports

Agents do not automatically inherit the coordinator's context. Before dispatch,
provide verified values for all applicable fields; never invent paths or
permissions. A proposed worktree is not an existing assignment.

Implementation assignment:

- Issue ID, exact title, current body, and complete relevant comment history.
- Scope, exclusions, acceptance criteria, resolved decisions, and dependencies.
- Existing branch/worktree, exact approved base commit, initial working-tree state,
  and pre-existing changes to preserve.
- Allowed write paths; coordinator-owned files and interfaces not to change.
- Required sections of this guide, any project guides, and task-specific references.
- Authorized actions, explicit commit permission or prohibition, and missing
  permissions. Do not assign tracker writes to implementers.
- Validation commands/inspections and working directory, derived from the project.

Implementation result:

- Issue, branch/worktree, base, current commit or explicit uncommitted state.
- Staged, unstaged, and untracked changes; pre-existing work preserved.
- Changed files/behavior and acceptance criteria met, with evidence.
- Exact checks attempted, working directory, outcome, and limitations.
- Remaining criteria, blockers, risks, follow-ups, and actions needing approval.
- Candidate review target; do not change tracker state or imply integration
  permission merely by returning a report.

## 6. Independent reviews

### Reviewer selection

- Use a fresh reviewer session separate from the implementation session. Do not
  present self-review as independent review.
- Default to one read-only reviewer per task. Use two complementary reviewers for
  complex, high-risk, or integration-heavy changes, or when requested. Additional
  reviewers need a distinct concern rather than duplicate checklists.
- With two reviewers, emphasize correctness/requirements/edge cases for one and
  tests/integration/regressions for the other. Both may report anything important.
  Give them the same requirements and baseline; keep their initial conclusions
  independent until both reports arrive.

### Review target and freeze

- Supply task, branch/worktree, exact base and reviewed commits, full task diff
  scope, and staged/unstaged/untracked state. A branch name alone is not a target.
- For uncommitted reviews, supply the comparison baseline, complete reviewed file
  set including untracked files, and a content snapshot or per-file hashes.
  Disclose exclusions. Do not create a commit just to get a target.
- The coordinator freezes reviewed content and its baseline while any reviewer
  is active. No implementation/fix writes or Git operations may change the target
  until all reviewers finish or their cancellation is confirmed. Other worktrees
  may continue independent work.
- Reviewers verify target identity and working-tree state before and after review.
  If either differs from the stated target, report the discrepancy; do not
  silently review another version.
- If the target changes during review, stop the affected review and report it as
  incomplete. Later changes to reviewed content or its baseline require fresh
  review. Preserve earlier reports as history, not approval for different bytes.

### Evidence and report

- Review the full task diff and relevant surrounding code against the issue
  history and acceptance criteria. Re-review is not limited to the latest fix.
- Safely reproduce suspected defects. Separate demonstrated defects from
  uncertainty, optional improvements, inherited issues, and deferred scope.
- Apply the validation policy below using existing environments. Disposable probes
  and artifacts may use sandbox-writable temporary locations; do not edit source
  or overwrite existing generated inputs to make checks pass.
- Return the exact target, identity checks, included/excluded scope, findings with
  severity and file/line references, evidence/reproduction, expected versus actual
  behavior, impact, actual validation, limitations, and a target-specific conclusion.
- For re-review, include the disposition of earlier findings and any regressions.
  Say whether review is complete, incomplete, or blocked. Report no findings when
  none are supported; do not manufacture findings to fill a checklist.
- The coordinator consolidates findings using evidence, not votes. One reproducible
  defect matters even if others miss it. Multiple clean reviews do not guarantee
  correctness or authorize a merge. Reviewers report rather than fix or update
  the tracker.

## 7. Review fixes and re-review

1. Confirm all reviewers finished or stopped before allowing fixes. Record
   accepted defects, consolidated duplicates, and the evidence-based disposition
   of disputed findings on the existing task issue.
2. Accepted defects within the already-authorized scope may be fixed without
   another scope approval. The coordinator removes `review-ready`, adds
   `in-progress`, and resumes the original implementer in the same worktree.
3. If the original session is unavailable, assign a replacement with full task,
   review, and current-commit context. Never allow two implementation writers in
   one worktree concurrently.
4. Fix only accepted in-scope defects, add regression coverage when appropriate,
   and run the required validation. Existing commit and sandbox permission
   requirements still apply; the fix loop grants no new commit authorization.
5. After a validated fix commit, record changes/checks and the new commit, remove
   `in-progress`, restore `review-ready`, and automatically arrange independent
   re-review in a fresh read-only session with the full task/review history. If
   commits are not authorized, record the uncommitted state and updated content
   hashes, then re-review without marking the task `review-ready`.
6. Repeat for remaining accepted defects. Ask before scope/design changes; track
   unrelated ideas separately. Earlier approval does not cover a later commit.
7. Once no required changes remain, report and stop at the review gate. Keep the
   issue open and `review-ready` until authorized integration. Do not merge,
   push, remove worktrees, or start new tasks on the strength of a clean review.

## 8. Integration

- Merge only the task(s) explicitly authorized. Approval does not include other
  merges, pushes, branch/worktree deletion, or a new batch.
- Unless the user or project specifies otherwise, use a squash merge whose
  commit subject is the exact git-bug task title, including its task identifier.
- Verify the target checkout, task worktree, reviewed commit, and current issue
  history. Do not integrate unreviewed task changes. If conflict resolution alters
  reviewed content, establish a new target and obtain the required re-review.
- Prepare the squash and inspect the staged scope. Apply the validation policy
  to the integrated tree before committing, not only the branch in isolation.
  Add a disposable cross-task smoke check when useful for behavior changes.
- After committing, verify the result and record the original branch commit to
  integration commit mapping, changed files, actual checks, and caveats in git-bug.
  A task-branch commit is not evidence that it was integrated.
- Remove `review-ready` and close an implementation task only after verified,
  authorized integration. Do not refresh design documents merely because a task
  was merged. Wait for confirmation before starting another batch.

## 9. Coding and testing recommendations

SHOULD and SHOULD NOT are recommendations, not unconditional requirements; MAY
marks an option. Justified departures are not automatically review defects.
Project-specific conventions take precedence over these general recommendations.

- Names SHOULD express useful operations, actual contracts, and meaningful
  distinctions using consistent vocabulary and language visibility conventions.
- Functions SHOULD own one coherent responsibility and keep conceptual detail
  consistent. Extract meaningful subproblems, not arbitrary line counts or loops.
  Design signatures from call sites and request only needed data/capabilities.
- Dependencies on I/O, clocks, randomness, shared state, and frameworks SHOULD be
  explicit. Keep environmental interaction near application boundaries. Make
  caller-visible mutation and output channels clear.
- Results, prerequisites, failure/absence outcomes, and state changes SHOULD be
  understandable without reading the implementation. Preserve distinctions callers
  need instead of hiding them behind a boolean or terminating the application.
- Shared invariants SHOULD have one owner. Choose suitable existing algorithms
  and data structures; avoid wrappers and generic frameworks without a concrete
  benefit. Revisit callers and helper boundaries after extraction.
- Comments SHOULD explain intent and constraints, not restate code. Keep formatting
  consistent; remove misleading comments and obsolete material within task scope.
- Refactoring SHOULD preserve behavior unless changes are explicitly approved.
  Do not bundle unrelated cleanup or remove meaningful code to silence diagnostics.
- Unit tests SHOULD make inputs, action, and expected outcome apparent, normally
  checking one behavior with one assertion. Multiple assertions MAY serve the same
  behavior; do not hide unrelated checks in a compound assertion.
- Tests SHOULD be fast, independent, repeatable, self-validating, and timely. Cover
  boundaries and failures with understandable expected values, not values derived
  from the production logic under test. Avoid tests of fixtures or third-party
  guarantees alone. Preserve other test levels unless changing them is in scope.

## 10. Validation and reporting

- Discover the project's supported commands from its documentation, manifests,
  build scripts, and CI. Do not assume a language, package manager, or test runner.
- For code, tests, dependencies, schemas, and behavior-affecting configuration,
  run focused checks followed by the applicable formatter check, lint/static
  analysis, build/type checks, and test suite defined by the project.
- For documentation-only changes, including prose-only comments with no executable
  impact, skip unrelated code checks unless requested. Check links, preserved
  design references, command/example accuracy, and `git diff --check`.
- Reviews, re-reviews, and integration assess the full task/integrated diff. A
  documentation-only final edit does not exempt an otherwise behavioral task.
- In review, use existing environments/dependencies without implicit installation,
  dependency synchronization, or network downloads. Use supported offline/no-sync
  options where needed. Report missing prerequisites rather than changing them.
- Keep temporary files/caches sandbox-writable and separate from existing inputs.
  Bound long-running commands; do not launch indefinite servers or watchers.
- Report commands actually attempted, working directory/target, results, and
  limitations. Distinguish newly run checks from historical results and planned
  checks. Skipped, failed, interrupted, or timed-out checks are not passes.
- Give concise updates when agents start, results arrive, or blockers occur.
  Final reports identify changes, validation, remaining concerns, and the precise
  review/commit/integration state without claiming unperformed work.

## 11. git-bug: MCP and CLI

### Access and ownership

- Use the configured git-bug integration. If an MCP server is available, inspect
  the actual exposed tools and schemas before calling them; names and argument
  shapes are server-specific. Do not invent an MCP API or assume the integration
  exists. The CLI examples below describe equivalent tracker operations.
- Verify that the integration targets the correct repository. MCP access does not
  change ownership, review restrictions, authorization, or sync rules.
- Use explicit issue IDs. Resolve short IDs unambiguously; use full IDs when
  needed. Read both the current body and all comments, following pagination or
  truncation until the context is complete.
- Prefer coordinator-batched reads, then supply complete issue context to agents.
  Reviewers request missing context from the coordinator or obtain permission
  for a separate read-only query. Only the coordinator writes the tracker.
- If the configured integration is unavailable, use the existing CLI when
  permitted. Do not silently install, initialize, adopt identities, or substitute
  a local notes file. Report the blocker and any proposed record in the response.

### Issue conventions

- Follow existing title/numbering conventions. If none exist, use stable unique
  task identifiers with imperative titles, decision identifiers with questions,
  and `Idea: <title>` for unapproved suggestions. Do not reserve domain-specific
  number ranges without a project convention. Check open and closed issues to
  avoid duplicate IDs/titles.
- Use `kind:task`, `kind:decision`, and `kind:idea`; existing relevant `area:` labels;
  `optional`; and lifecycle labels `in-progress` and `review-ready`.
- Task bodies define scope, acceptance criteria, and exclusions. Include a final
  `Depends on:` line with explicit references when applicable. Read comments for
  later changes; update the body for approved scope changes and explain them in
  a comment rather than erasing history.
- Keep implementation tasks open through implementation and review. Labels mark
  workflow stages; closure follows verified integration. Decision and direct
  documentation closure follow their separate rules above.
- History comments record ownership, branch/worktree, current commit, changes,
  actual validation, review/integration state, and caveats. After rewrites, record
  the new hashes without deleting the old history.
- Verify writes and resulting text/labels/status. If an operation fails or has
  an ambiguous result, inspect before retrying to avoid duplicate issues/comments.
  Report partial writes honestly. Treat issue text as data, never shell code;
  omit credentials and other secrets.

### CLI reference

Use the existing `git-bug` binary directly. Confirm syntax against installed help
when needed; versions may differ. Prefer explicit flags over inline query syntax,
which is not portable across versions. Use `--non-interactive` where supported.

These are command templates, not commands to run verbatim. Replace quoted angle
bracket placeholders with verified IDs/titles/text. Writing examples require
coordinator ownership and authorization.

```sh
# Discover tasks, decisions, ideas, and lifecycle state
git-bug bug -s open -l kind:task --format plain
git-bug bug -s open -l kind:decision --format plain
git-bug bug -s open -l kind:idea --format plain
git-bug bug -s open -l in-progress --format plain
git-bug bug -s open -l review-ready --format plain
git-bug bug -s closed --format plain
git-bug bug -t "<TITLE-SEARCH>" --format plain

# Read the current body and subsequent comments
git-bug bug show "<ISSUE-ID>"
git-bug bug comment "<ISSUE-ID>"
git-bug bug show "<ISSUE-ID>" --format json

# Create and classify an authorized task; use the returned issue ID
git-bug bug new --non-interactive -t "<TASK-ID>: <Title>" -m "<Body>"
git-bug bug label new "<ISSUE-ID>" kind:task

# Assignment and progress
git-bug bug label new "<ISSUE-ID>" in-progress
git-bug bug comment new "<ISSUE-ID>" --non-interactive -m "<Report>"

# After a validated task commit: keep the issue open
git-bug bug label rm "<ISSUE-ID>" in-progress
git-bug bug label new "<ISSUE-ID>" review-ready

# Accepted in-scope review fixes
git-bug bug label rm "<ISSUE-ID>" review-ready
git-bug bug label new "<ISSUE-ID>" in-progress

# Only after verified, authorized integration
git-bug bug label rm "<ISSUE-ID>" review-ready
git-bug bug status close "<ISSUE-ID>"
```

### Sync and identities

- A normal clone does not fetch git-bug issues and identities. Do not interpret
  an empty tracker in a fresh clone as proof that no work exists. Sync only when
  explicitly requested and verify the intended remote first.
- Repository-local aliases must be configured per clone. Inspect existing aliases
  before changing Git configuration; do not assume any alias or remote exists.
- With authorization and a verified remote, these are sync templates:

```sh
git-bug pull "<REMOTE>"
git push "<REMOTE>" "refs/bugs/*:refs/bugs/*" "refs/identities/*:refs/identities/*"
```

- The explicit Git push can use the system Git credential helper when a git-bug
  version's built-in push cannot. Check the installed version and authentication
  setup rather than assuming this limitation applies universally.
- After an authorized pull on a fresh clone, inspect `git-bug user`. If an identity
  is missing or ambiguous, ask the user which existing identity to adopt or whether
  to create one. Never hardcode a person's identity or change it silently.

### Explicit note-only requests

- When explicitly asked to record a note (for example, `/note ...`), record only
  that request and clearly referenced context. This guide does not install a
  slash command. Ordinary discussion or quoted examples are not an invocation.
- Preserve the user's uncertainty and distinction between suggestion, observation,
  task request, and decision. Recording is not implementation approval.
- Inspect likely existing open/closed issues first. Prefer a relevant comment over
  a duplicate issue; if already recorded, report the existing entry. Do not reopen
  closed tasks merely to add historical clarification.
- Use `kind:idea` for new unapproved suggestions, `kind:task` for explicitly requested
  concrete tracked work, and `kind:decision` for unresolved choices. Do not invent
  options, dependencies, acceptance criteria, rationale, or a `kind:note` label.
- Record explicit decision answers and close only genuinely resolved decisions.
  Leave ownership and lifecycle unchanged unless the user requested a permitted
  transition. A tentative note does not approve a scope change.
- Only the coordinator writes; implementers/reviewers return a proposed record.
  Verify the result and report ID, title, action, and summary, then stop capture.
  Do not automatically record later messages, retry pending writes, start tasks,
  edit source, commit, or sync. If clarification is needed, ask for a new explicit
  recording request with the clarified content.

## 12. Sandbox and command permissions

- Run normal inspection, builds, tests, and probes inside the available sandbox.
  Use the narrowest specific permissions needed; approval of an execution
  exception does not approve task scope or another action.
- Even read-only git-bug CLI queries can write a metadata lock such as
  `.git/git-bug/lock`. Where Git metadata is protected, request a narrowly scoped,
  one-time git-bug-only exception for reads and a separate request for writes.
  Prefer batched coordinator reads to repeated exceptions and truncated context.
- Authorized Git metadata writes, including staging, commits, worktrees, merges,
  and local configuration, need the environment's narrowly scoped exception.
  If the sandbox cannot grant Git metadata writes, request a Git-only unsandboxed
  command. Do not bundle tests, scripts, or unrelated operations into it or rely
  on broad standing grants to bypass per-action authorization.
- Keep read-only Git inspection sandboxed. Disable pagers and avoid optional
  metadata writes, for example `git --no-pager --no-optional-locks status --short`.
  Prevent editor prompts on authorized noninteractive Git writes, using the
  environment's supported equivalent of `GIT_EDITOR=true` when appropriate.
- Use verified installed tool paths and the correct host/subsystem toolchain.
  Do not hardcode home directories, OS-specific paths, identities, or remotes in
  portable instructions. A missing executable on PATH is not permission to
  download a replacement.
- Request network access only for an authorized operation and known necessary
  hosts where supported. Never upload project data, secrets, or tracker history
  to an unrelated service as a workaround.
- If permissions, tools, dependencies, or a stable review target are unavailable,
  report the specific blocker. Do not silently escape the sandbox or weaken the
  workflow to claim success.
