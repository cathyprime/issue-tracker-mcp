# Workflow configuration, version 1

This is the declarative configuration contract, not an installed project workflow.
See [startup selection](implementation-contracts.md#startup-configuration-boundary)
and the [public tools](git-bug-mcp-tools.md). Configuration is immutable after
startup; it never grants execution or sync capabilities.

## Document shape

A present file is TOML with integer `version = 1`. Root properties are `version`,
`states`, `kinds`, `transitions`, `relations`, and `label_rules`. `states` is a
required nonempty array; the other collections default to empty arrays. Reject
unknown properties at every level, duplicate declaration names, files over 1 MiB,
and field-descriptor nesting beyond 16 levels. Report property paths and source
locations when available. Invalid repository issues do not prevent configuration
loading: they are diagnosed on read.

Use ordered arrays of named records, preserving kind order for key sorting.
Declaration names match `[a-z][a-z0-9_-]*` and are case-sensitive. References to
states, kinds, fields, and relations must resolve at startup. The following tables
define the allowed properties; omitted optional properties have only the defaults
specified here.

## States, kinds, and plain mode

| Declaration | Required properties | Optional properties |
|---|---|---|
| State | `name`, `status` (`open` or `closed`) | `label` |
| Kind | `name`, `label`, `default_state` | `key_pattern`, `series`, `required_labels` |
| Series | `name`, `start` | `end` |

A state has one native status and at most one label. State labels are unique;
there is at most one unlabeled state per native status. Kind labels are unique
and disjoint from state labels. `inconsistent` is reserved for the derived
status/state-label condition, not an ordinary configured state.

Each kind's default state must exist. Creating without a kind uses the unlabeled
open state; if none exists, creation fails with `invalid_fields` at `/kind`.
Kindless creation gets no key/kind label and cannot select a series. Label rules
still apply, so a workflow can require callers to choose a kind.

With no configuration, there are no kinds, keys, series, relations, or label
rules. States are unlabeled `open` and `closed`; creation starts open. The only
transitions are `close` (`open` to `closed`) and `reopen` (`closed` to `open`),
each requiring a non-whitespace `reason` text field. A present configuration
replaces these defaults completely; omitted transitions are not inherited.

## Keys and series

- A pattern contains exactly one `{n}` or `{n:0W}`, where `W` is 1 through 19.
  Other characters are visible ASCII excluding braces, colon, comma, and
  whitespace. Commas delimit relation refs, so allowing them in keys would make
  relation parsing lossy. Literal text is matched ASCII-case-insensitively;
  numbers use ASCII digits.
- Numeric values range from 0 to 9,223,372,036,854,775,807. Ignore leading zeros
  when comparing and detect overflow without wrapping. Padding is a minimum
  width, not a range bound: `T-{n:03}` can format `T-1000`.
- Store keys as the exact title envelope `<key>: <title>`. Canonical spelling
  uses the configured literals and minimum width. Do not strip unverified text.
- Series ranges are inclusive; omitted `end` is the numeric maximum. Ranges
  must not overlap within a kind. Reject reversed bounds, duplicate series names,
  or series on a kind without a key pattern.
- With explicit series, the caller must select one, even if there is only one.
  Without series, allocation uses the implicit range `[1, maximum]` and rejects
  a caller-supplied series.
- Allocate one above the highest occupied value in the chosen range, or its
  start when empty. Include open and closed issues and recognizable defective
  claims. Do not fill gaps. Exhaustion is `invalid_fields` at `/series` or `/kind`.
  A preview does not reserve a number. Existing keys outside a configured series
  are still keys; series constrain new allocation, not past assignments.
- Different patterns can overlap. Resolution unions distinct full issue IDs
  from all matching claims, including hash matches; it never chooses the first
  pattern or the healthiest-looking issue. Duplicate keys remain readable by
  full ID. No general pattern-language intersection engine is required.

### Defective kind/key metadata

Exactly one configured kind label establishes a kind. No configured kind labels
means kindless; unknown labels such as `kind:external` are ordinary labels unless
a namespace rule constrains them. Multiple configured kind labels mean no unique
kind, not arbitrary selection.

Preserve raw title/labels and report `IssueRow.diagnostics` entries:

| Code | Condition |
|---|---|
| `multiple_kinds` | More than one configured kind label; `kind` is null. |
| `invalid_key` | A keyed kind lacks a matching title envelope or has an overflowing number. |
| `duplicate_key` | More than one issue claims the normalized key. |

Only verified envelopes are stripped from returned titles. Unkeyed/kindless or
malformed issues keep their raw titles. Recognizable claims on multiple-kind or
otherwise defective issues still participate in ambiguity detection and number
allocation. These diagnostics do not redefine the status-derived `state`.

Reads and comments remain available by full ID. Updates/transitions reject
multiple-kind or invalid-key issues with `invalid_fields` at `/ref` and a repair
hint: kind/key correction requires an external edit, not an undocumented change
through a state transition. Duplicate but otherwise valid keys are not a write
ban; resolve the target by full ID and preserve its key.

## Labels

Kind `required_labels` defaults to `[]` and contains ordinary exact labels that
must be supplied/preserved, not automatically inserted. It cannot contain kind
or state labels. A namespace rule has `prefix`, optional `min` (default 0), and
optional `max` (unbounded when absent). Counts refer to distinct labels with that
case-sensitive literal prefix. For example:

```toml
label_rules = [{ prefix = "area:", min = 1, max = 1 }]
```

Labels and prefixes are nonempty, contain no control characters, and have no
surrounding Unicode whitespace. Do not silently trim or case-fold them. Reject
invalid count bounds, duplicate rules for the same prefix, and directly
contradictory required-label declarations. Overlapping rules all apply.

Validate the projected final label set for create/update/transition, not each
intermediate step. Reads and comments do not require label repair. Protect exact
configured kind/state labels in additional-label parameters; no other prefix
becomes reserved merely because of its spelling. Reject overlap between an
update's add/remove sets rather than guessing which wins.

## Relations

A relation has `name` and `marker`, for example:

```toml
relations = [{ name = "depends_on", marker = "Depends on:" }]
```

Markers are nonempty single-line literals ending in `:`, without surrounding
whitespace. Reject duplicate or prefix-overlapping markers. Match at column zero
of LF/CRLF-delimited body lines, followed by space, tab, or end of line. Parse the
remainder as comma-separated refs, trimming surrounding Unicode whitespace.
An empty remainder means no targets; an empty token within a nonempty list is
an unresolved ref. Descriptive prose after a ref is not silently discarded.

Concatenate repeated lines in body order. Deduplicate resolved targets by full
ID, preserving first occurrence; retain unresolved raw tokens and their outcomes.
This is raw-line syntax, including matching lines inside code fences. There is
no Markdown parser, regular expression, comment search, or transitive traversal.
Relations use the same ref resolver as tools.

## Transitions and fields

A transition requires `name`, `from`, and `to`. Optional properties are `kinds`,
`fields` (default `{}`), `preconditions` (default `[]`), and `comment`.

- Omitted `kinds` means every kind, including kindless. An explicit list is
  nonempty and contains only declared kinds. Excluded kinds fail call validation
  at `/name`; a wrong source state uses `wrong_state`.
- `from` is a nonempty array of state names or the string `"*"`. Only `"*"`
  includes `inconsistent`. `to` names one configured state.
- Wildcards do not bypass field validation, kind/key defects, label rules, or
  preconditions. Transitions change lifecycle labels/status, never kind labels.

`fields` maps names matching `[a-z][a-z0-9_]*` to the following descriptors:

| `type` | Additional properties | Accepted JSON value |
|---|---|---|
| `text` | Optional `non_empty` (default false) | String; when nonempty is required, whitespace-only is invalid. |
| `bool` | None | Boolean, without coercion. |
| `enum` | Required nonempty, duplicate-free `values` string array | One exact listed string. |
| `ref` | None | String resolving to one full issue ID. |
| `commit` | None | Unambiguous hexadecimal object ID/prefix resolving directly to a commit. |
| `list` | Required recursive `items` descriptor | Array of matching values. |
| `record` | Required `fields` descriptor map | Object without unknown members. |

Named fields may set `optional = true`; otherwise they are required. Optional
means omittable, never JSON null. Reject `optional` on list-item descriptors.
Empty text/lists/records are valid unless their constraints say otherwise.
Validate nested required fields only when their containing optional record is
present. Accumulate errors as JSON Pointers such as `/fields/checks/2/outcome`.

Resolve refs/commits during call validation. Commit prefixes require at least
seven hexadecimal characters; reject ambiguous objects, non-commit objects,
and revision expressions such as `main~1`. Preserve missing versus ambiguous
lookup failures. No tag peeling is implied by a `commit` field.

Generate field JSON Schema from these same descriptors; do not accept arbitrary
JSON Schema, external references, validators, or executable expressions.

## Read-only predicates

`preconditions` is an all-of array of fixed tagged records:

| `type` | Other required properties | Meaning |
|---|---|---|
| `label_present` / `label_absent` | `label` | Exact current-issue label membership. |
| `related_status` | `relation`, native `status` | Every direct target has that native status. |
| `related_state` | `relation`, configured `state` | Every direct target has that derived state. |
| `commit_ancestor` | `field`, literal `branch` | A required top-level commit field is an ancestor of the branch tip. |

`branch` must be a valid fully qualified `refs/heads/...` name. Related predicates
fail on unresolved targets; an empty relation satisfies the universal condition.
Cycles/self-relations are evaluated directly, without recursion. Missing branch
and false ancestry are distinct unmet reasons; failed backend reads are errors,
not false facts. Report every evaluable failed predicate in declaration order.

A `ref` field already validates existence. No extra expression language, nested
boolean trees, shell/Git command fragments, hooks, filesystem predicates, or
network access is allowed.

## Comment templates

`comment` is literal text with `{{issue.ref}}`, `{{transition.name}}`, and
`{{fields.NAME}}` substitutions. Named record-member paths are allowed; indexing,
functions, conditions, and loops are not. Validate paths at startup. Missing
optional values render empty. Strings render as text, booleans as `true`/`false`,
resolved refs/commits as full IDs, and lists/records as compact canonical JSON.

Use `{{{{` and `}}}}` for literal `{{` and `}}`; tokenize escapes before
substitutions. Inserted values are never reparsed as templates or metadata.
Always include the fixed heading `Transition: NAME`; when `comment` is absent,
render supplied fields as canonical JSON beneath the heading. Apply the storage
normalization defined in [write recovery](write-recovery.md) after rendering.
The plain close/reopen templates render their reason beneath that heading.

## Example

This intentionally defines only a finish transition; it is not a complete
workflow. A recorded command is data, never executed by the server.

```toml
version = 1
states = [
  { name = "todo", status = "open" },
  { name = "review", status = "open", label = "review-ready" },
  { name = "done", status = "closed" },
]
label_rules = [{ prefix = "kind:", min = 0, max = 1 }]
relations = [{ name = "depends_on", marker = "Depends on:" }]

[[kinds]]
name = "task"
label = "kind:task"
key_pattern = "T-{n:03}"
default_state = "todo"
series = [{ name = "main", start = 1 }]

[[kinds]]
name = "decision"
label = "kind:decision"
key_pattern = "D-{n:03}"
default_state = "todo"

[[transitions]]
name = "finish"
kinds = ["task"]
from = ["review"]
to = "done"
comment = "{{fields.reason}}\nCommit: {{fields.commit}}\nChecks: {{fields.checks}}"
preconditions = [
  { type = "related_status", relation = "depends_on", status = "closed" },
  { type = "commit_ancestor", field = "commit", branch = "refs/heads/main" },
]
[transitions.fields]
reason = { type = "text", non_empty = true }
commit = { type = "commit" }
decision = { type = "ref", optional = true }
checks = { type = "list", items = { type = "record", fields = { command = { type = "text" }, outcome = { type = "enum", values = ["passed", "skipped"] }, cached = { type = "bool", optional = true } } } }
```
