---
name: triage-divergence
description: Analyze a failing test or oracle divergence (any test layer) down to its first divergence and classify the cause - model bug, test or spec defect, an oracle defect, harness defect, flakiness, architecture gap. Use on any red test, gate failure, or ISA vector that differs from the board.
---

# triage-divergence

Read first: [testing](../../../specs/architecture/testing.md), for the five test layers and the oracle of each.

## Steps
1. Reproduce with the single failing test. Keep terse output on screen and full logs on disk.
2. Find the first divergence, the earliest point where actual differs from expected, against the layer's oracle:
   - Unit tests: the first assertion that fails, with its inputs.
   - ISA tests: the register, flag, or memory difference after the instruction against the stored vector, the
     outcome the STM32U575 gave (`./x vectors record`).
   - Model tests of a core: the first step of exception entry, return, or fault handling that differs from the architecture
     pseudocode.
   - Model tests of a peripheral: the first register value, output, or time that differs from the requirement test.
   - Firmware tests: the first differing console line, indication pin, or end state against the image's pass
     criteria, or the first failing case of the core vendor's validation suite.
   - System tests: the first differing result between the configuration under test and the reference configuration, or
     between a split run and one long run.
3. Take a short context: a few events before and after, nothing more.
4. Shrink where possible: an ISA test shrinks by itself; elsewhere, drop stimulus steps.
5. Run it twice more. Different results mean it is flaky.
6. Check `FAILED_APPROACHES.md` for the same signature before trying a fix.
7. Classify:

| Class | Meaning | What happens |
|---|---|---|
| Model bug | The model contradicts the spec or source | Fix the model |
| Test or spec defect | The expected value contradicts the cited source | A question to the lead, with the requirement ID and citation; a fresh reconciler decides; an oracle test stays unchanged until then |
| Oracle defect | The board's result is wrong: two runs differ under `./x vectors record --verify`, or the self-test fails | Fix the oracle (`vectors-oracle`, `vectors-runner`) and record again |
| Harness defect | The harness or an oracle wrapper is wrong | Fix it if it is in the feature's files; otherwise a backlog entry |
| Flaky | Results differ between runs | A backlog entry; a quarantine counts as a skip and needs the human |
| Architecture gap | The interfaces cannot express it | Goes to the human, through the lead |

## Avoid
- Chasing the last divergence: later ones are usually consequences of the first.
- Fixing a divergence by loosening a comparison, adding a tolerance, or skipping.
- Assuming a test is wrong without a citation that says so.
- Pasting full traces into reports.

## Output
```
DIVERGENCE: <test> at <step or time>: expected <x>, actual <y>
CONTEXT: <3 to 6 lines>
CLASS: <class>
EVIDENCE: <citation or trace reference>
LOG: <path>
```
