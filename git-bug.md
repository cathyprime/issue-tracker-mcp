# git-bug reference

Read [AGENTS.md](../../AGENTS.md) first, especially its
[tracker ownership rules](../../AGENTS.md#scope-and-safety-boundaries) and
[sandbox permissions](../../AGENTS.md#sandbox-and-permissions). Read-only queries
also require a metadata-lock exception; only the coordinator updates the tracker.
For task lifecycle and status transitions, follow [Task workflow](workflow.md).

Use the `git-bug` binary directly. Pass explicit issue IDs (7-character short
IDs suffice) and `--non-interactive` where supported. Inline `label:kind:task`
queries do not parse in the tested version; use flags.

```sh
# Discover work and history
git-bug bug -s open -l kind:task --format plain
git-bug bug -s open -l kind:cleanup --format plain
git-bug bug -s open -l kind:decision --format plain
git-bug bug -s open -l kind:idea --format plain
git-bug bug -s open -l in-progress --format plain
git-bug bug -s open -l review-ready --format plain
git-bug bug -s closed --format plain
git-bug bug -t "T-020:" --format plain

# Read the current body and subsequent comments
git-bug bug show <ID>
git-bug bug comment <ID>
git-bug bug show <ID> --format json

# Create and label a task
git-bug bug new --non-interactive -t "T-0NN: Title" -m "Body..."
git-bug bug label new <ID> kind:task area:core

# Create and label a cleanup task instead
git-bug bug new --non-interactive -t "C-XXX: Title" -m "Body..."
git-bug bug label new <ID> kind:cleanup area:docs

# Record work
git-bug bug label new <ID> in-progress
git-bug bug comment new <ID> --non-interactive -m "Files, validation, notes..."
git-bug bug label rm <ID> in-progress
git-bug bug label new <ID> review-ready

# After review and integration
git-bug bug label rm <ID> review-ready
git-bug bug status close <ID>
```

- Titles: `T-0NN: <imperative title>` for ordinary tasks,
  `C-XXX: <imperative title>` for cleanup tasks, `D<n>: <question>`, or
  `Idea: <title>`. Cleanup uses its own three-digit sequence starting at `C-001`;
  choose an unused C-number. Choose an unused T-number in the relevant range:
  00 environment, 10 layout, 20 data, 30 core, 40 reports, 50 CLI, 60 tests,
  70 extras, 80 docs, 90 final.
- Task bodies describe scope, acceptance criteria, and a final `Depends on:`
  line when applicable. Read comments for later clarifications; update the body
  when scope changes and preserve the explanation in a comment.
- Labels: `kind:task|cleanup|decision|idea`,
  `area:env|core|data|report|cli|tests|extras|docs`, `optional`, `in-progress`,
  `review-ready`.
- `kind:cleanup` identifies required late-project work, not optional ideas. Use
  C-number titles with the same scope/acceptance criteria and status lifecycle as
  ordinary tasks. Follow the [cleanup scheduling and completion gate](workflow.md#cleanup-tasks);
  discover both task kinds when assessing remaining work.
- History comments identify changes, actual validation, review/merge state, and
  caveats. Use current commit hashes after rewrites without deleting prior
  history. Do not treat a branch commit as proof it was merged.

## Sync and fresh clones

Issues and identities are not fetched by a normal clone. Sync only when asked.
Repo-local aliases must be configured once per clone (Git config writes need
permission); check first with:

```sh
git config --local --get-regexp "^alias\.bug-"
```

When authorized, create missing aliases using single quotes:

```sh
git config --local alias.bug-push 'push origin refs/bugs/*:refs/bugs/* refs/identities/*:refs/identities/*'
git config --local alias.bug-pull '!git-bug pull origin'
```

Then use `git bug-pull` / `git bug-push`. Without aliases, the equivalent commands
are `git-bug pull origin` and
`git push origin "refs/bugs/*:refs/bugs/*" "refs/identities/*:refs/identities/*"`.
Do not use `git-bug push`: its built-in Git library does not use the system
credential helper for this HTTPS remote, whereas plain Git does.

After an authorized pull on a fresh clone, check `git-bug user`. If no identity
is configured, ask the user to run `git-bug user adopt 6d445b4`
(Magdalena Jaroszyńska); do not change identity silently.
