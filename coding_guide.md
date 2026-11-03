# Coding guide

The keywords SHOULD, SHOULD NOT, and MAY follow [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119):

- **SHOULD** marks a recommendation. A departure can be justified in particular
  circumstances after understanding and carefully weighing its implications.
- **SHOULD NOT** marks a discouraged practice. A departure can be justified when
  its benefits and consequences are understood and carefully weighed.
- **MAY** marks an optional choice.

These recommendations do not replace explicit task scope or project operating
rules.

## Naming

- **Name useful operations.** Names SHOULD communicate the operation or concept
  callers need, without requiring them to inspect its implementation.
- **Match the contract.** Names SHOULD reflect actual behavior and dependencies.
  A simple-looking accessor SHOULD NOT hide unrelated filtering or state changes.
- **Make distinctions meaningful.** Names SHOULD explain differences between
  values or operations rather than rely on vague suffixes or names such as `data1`
  and `data2`.
- **Use readable names.** Names SHOULD be searchable and pronounceable, avoiding
  unexplained abbreviations and unnecessary mental translation.
- **Use consistent vocabulary.** The same concept SHOULD have the same name
  throughout the codebase.
- **Avoid redundant context.** Names SHOULD NOT repeat information already clear
  from the language or surrounding code.
- **Avoid internal-use prefixes.** Ordinary helper names SHOULD NOT use a leading
  `_` solely to signal internal use. This recommendation does not change Python
  special names or required framework and tool hooks.

## Functions

- **Extract for local reasoning.** A function SHOULD give a meaningful operation
  a boundary that can be understood and tested independently. Extraction MAY be
  useful before code is repeated; function size SHOULD NOT be governed by an
  arbitrary line limit.
- **Give each function one responsibility.** A function SHOULD solve one coherent
  problem, with subordinate problems expressed as meaningful operations.
- **Keep conceptual detail consistent.** A function body SHOULD describe steps
  at a consistent abstraction level. Finding an item and inspecting its type can
  be peer steps; implementing the search algorithm introduces another subproblem.
  Code SHOULD NOT be extracted merely because it contains several lines, a loop,
  or a conditional.
- **Design signatures from call sites.** Function design SHOULD start by
  considering how a caller would use the operation and what information it can
  reasonably supply. Signatures SHOULD request only the data, capabilities, and
  guarantees the operation needs, rather than an entire domain object or a
  particular container for convenience.
- **Make arguments understandable.** Callers SHOULD NOT have to guess the meaning
  of positional booleans. Purpose-built argument records or stronger types MAY
  improve clarity, with their boilerplate and copying costs weighed against that
  benefit. Clear boolean configuration MAY remain a parameter; a flag alone does
  not justify splitting an operation into separate functions.
- **Expose dependencies.** Function design SHOULD account for reads and writes
  involving files, the clock, randomness, shared state, and framework objects.
  Relevant state SHOULD be explicit through arguments or the receiver rather
  than hidden in mutable globals or environmental inputs.
- **Make mutation explicit.** A function MAY modify caller-supplied state and
  return information about the same operation. The affected state and both output
  channels SHOULD be clear and controllable by the caller.
- **Choose suitable output channels.** Functions MAY return values or modify
  supplied state according to their contract. When collecting every result would
  be too expensive, an iterator or callback SHOULD be considered for incremental
  processing.
- **Support conceptual navigation.** A function body SHOULD explain its operation
  at the level suggested by its name, with lower-level details available to inspect
  when needed. This does not prescribe the order of definitions within a file.
- **Define the contract.** A function's results, prerequisites, failure or absence
  outcomes, and state changes SHOULD be clear without reading its implementation.
  The contract SHOULD NOT assume that every failure requires an exception or that
  every absent result requires `None`.
- **Outline before extracting.** Work SHOULD be described as meaningful steps,
  identifying which steps contain their own subproblems before choosing helper
  boundaries.
- **Choose the right owner.** Boundary design SHOULD consider whether a helper,
  existing algorithm, or data structure owns the problem most naturally. A
  dedicated prerequisite value SHOULD clarify the contract rather than merely
  add a wrapper; Python annotations alone do not enforce its invariant.
- **Revisit the design.** Call sites and function bodies SHOULD be reread after
  extraction, removing wrappers that no longer contribute meaning. Small examples
  of the contract SHOULD guide focused tests. The goal SHOULD be easier reasoning,
  not minimum line count or maximum helper count.

## Comments and formatting

- **Inspect section comments.** Comments labeling successive low-level phases
  SHOULD prompt a check for hidden subproblems and changes in abstraction level,
  rather than substitute for meaningful boundaries.
- **Explain intent and constraints.** Comments SHOULD explain why something is
  necessary or non-obvious, rather than translate statements into prose.
- **Remove obsolete material.** Source files SHOULD NOT retain misleading
  comments, commented-out code, or change-history journals.
- **Format consistently.** Code SHOULD follow the team's formatting conventions
  and keep related statements and definitions meaningfully grouped.

## Structure and dependencies

- **Separate reasons to change.** Classes and modules SHOULD have coherent
  responsibilities. Framework hooks and entry points SHOULD stay focused on
  connecting the framework to application functions rather than accumulating
  application logic.
- **Group coherent subproblems.** Related steps SHOULD sit behind a meaningful
  operation, while consumers of its result remain at their own conceptual level.
- **Encapsulate representation.** An appropriate data structure SHOULD own its
  storage strategy and invariants, such as lookup, ordering, and normalization,
  so callers do not need to coordinate those details.
- **Keep environmental interaction near the boundary.** Core logic SHOULD use
  caller-controlled operations, with file, console, clock, randomness, and other
  environmental interactions connected at the application's outer level.
- **Establish prerequisites before dependent work.** Inputs or dedicated types
  MAY express meaningful preparation or value invariants. Designs SHOULD NOT try
  to encode every possible precondition and postcondition in types.
- **Give shared rules one owner.** Operations that depend on the same invariant
  SHOULD share its ownership rather than maintain separate implementations that
  can disagree. Similar-looking code SHOULD NOT be treated as duplicated
  knowledge without checking whether it represents the same responsibility.
- **Avoid unnecessary layers.** Designs SHOULD prefer suitable existing
  algorithms and data structures and remove helpers made redundant by a better
  abstraction. This small application SHOULD NOT introduce a generic framework.

## Error handling

- **Report expected negative outcomes.** A failed lookup or type match SHOULD be
  reported to the caller rather than terminate the entire application. This does
  not establish a general preference between exceptions and returned errors.
- **Distinguish useful outcomes.** Results SHOULD preserve distinctions callers
  need, such as an absent item versus an item of the wrong type. A richer result
  SHOULD replace a boolean when the boolean would lose relevant information.
- **Handle failed prerequisites where context is available.** Required invariants
  SHOULD be established before the dependent operation, allowing callers with
  more information to handle preparation failures and reuse prepared values.
- **Make absence explicit.** Functions SHOULD use `None` when absence or an
  undefined result is meaningful in their contract. That possibility SHOULD be
  explicit, with a more descriptive result used when callers need to distinguish
  different outcomes.

## Tests

- **Keep tests readable.** Inputs, the action under test, and the expected outcome
  SHOULD be readily apparent.
- **Test one concept.** Each test SHOULD check one behavior rather than combine
  unrelated expectations.
- **Default to one assertion.** Tests SHOULD normally contain one assertion.
  Multiple assertions MAY be used when justified for the same behavior.
- **Follow FIRST.** Tests SHOULD be fast, independent, repeatable, self-validating,
  and timely. This does not prescribe a strict test-first workflow.
- **Cover boundaries and failures.** Tests SHOULD include relevant boundary and
  failure cases rather than only the simplest successful example.
- **Avoid testing the setup itself.** Tests SHOULD NOT exist solely to check
  fixture or setup correctness, framework guarantees, or third-party guarantees.
- **Focus on unit tests.** The current testing work SHOULD focus on unit tests.

## Maintenance

- **Improve clarity within scope.** Changes SHOULD improve clarity within the
  intended scope. Unrelated cleanup SHOULD be proposed separately rather than
  bundled into the current work.
- **Preserve behavior during refactoring.** Structural improvements SHOULD
  preserve behavior and remain distinguishable from intentional behavior changes.
- **Keep routine checks straightforward.** Building and testing SHOULD NOT require
  a complicated manual procedure.
