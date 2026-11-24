---
name: implement-peripheral
description: Implement one STM32U585 peripheral model against the reconciler's requirement spec and requirement tests, with the model API of the peripheral feature's design. Use when a task of a feature plan builds a peripheral model.
---

# implement-peripheral

The spec pipeline comes first: two extractors and the reconciler turn the vendor documents into the peripheral's
requirement spec and its requirement tests, and the implementer builds the model against them. The model API is the
one the peripheral feature's design states; no API is fixed before the feature that first needs it
([principles](../../../specs/planned/rebuild/principles.md)).

Read first:
- the peripheral's directory `specs/hardware/stm32-periph/<peripheral>/`: `spec.md` (the requirements), `tests.md`
  (the test plan), and, where they exist, `conflicts.md`, `decisions.md`, and `errata.md`
  ([the spec index](../../../specs/hardware/stm32-periph/README.md));
- the reference notes the spec cites, in `specs/hardware/stm32u585/ref/`
  ([index](../../../specs/hardware/stm32u585/README.md)) and `specs/hardware/cortex-m33/ref/`
  ([index](../../../specs/hardware/cortex-m33/ref/README.md));
- the feature's design and plan: the model API, where the model's crate, its requirement tests, and any register
  override go, and what the task builds;
- the matching entries of `FAILED_APPROACHES.md`.

## Steps
1. Run the requirement tests to see the starting failures: `./x cargo nextest run -p <crate> [<filter>]`.
2. Build the model with the feature design's model API, requirement by requirement, and run the tests after each.
3. On each failure, use `triage-divergence`. Fix the model, never the test: the requirement tests are oracle tests,
   and the gate rejects a change to them.
4. Check the cost the feature's design states for an idle peripheral: no work while nothing observes it.

## Building a model
- Each requirement ID maps to the code that implements it and to at least one requirement test.
- A value that follows from state is computed from that state where it's read, never stored a second time.
- Do no work per cycle, tick, bit, beat, or character where the design's mechanism computes the result in closed
  form; an eager step that remains carries a comment with its reason and requirement ID.
- State lives where the design's model API puts it, serializable, with no host handles.
- Shared helpers, such as counters and FIFOs, before local copies.

## Avoid
- Test values or test names in `src/`, or branches that exist only to satisfy a test.
- `todo!`, `unimplemented!`, placeholder returns, silently ignored writes to modeled fields, swallowed errors.
- References between models: models meet through the ports the design defines.
- Changes to the model API beyond the task. If it can't express a behavior, stop and report it: the feature lead
  takes it to the design.

A test or spec the implementer thinks is wrong goes in its report as a question, with the requirement ID and a citation; a fresh
reconciler decides it.
