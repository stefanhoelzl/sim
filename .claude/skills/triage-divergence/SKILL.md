---
name: triage-divergence
description: Analyze a failing test or oracle divergence (L1 to L5) down to its first divergence and classify the cause - model bug, test or spec defect, oracle disagreement, harness defect, flakiness, architecture gap. Use on any red test, gate failure, or Unicorn or QEMU mismatch.
---

# triage-divergence

Read first: [testing](../../../specs/architecture/testing.md).

## Steps
1. Reproduce with the single failing test. Keep terse output on screen and full logs on disk.
2. Find the first divergence, the earliest point where actual differs from expected:
   - L1: the register, flag, or memory difference at that step against the oracle (Unicorn, QEMU).
   - L3 and L4: the first differing MMIO, IRQ, DMA, or time event.
   - L5: the first differing hash or event between the two runs or configurations.
3. Take a short context: a few events before and after, nothing more.
4. Shrink if you can. L1 shrinks by itself; elsewhere, drop stimulus steps.
5. Run it twice more. Different results mean it is flaky.
6. Check `FAILED_APPROACHES.md` for the same signature before you try a fix.
7. Classify:

| Class | Meaning | What happens |
|---|---|---|
| Model bug | The model contradicts the spec or source | Fix the model |
| Test or spec defect | The expected value contradicts the cited source | Report the requirement ID and citation; a fresh reconciler decides |
| Oracle disagreement | Unicorn and QEMU disagree | A hardware capture decides: an entry in `ops/hw-capture-queue.md` |
| Harness defect | The harness or an oracle wrapper is wrong | Fix it if in scope; otherwise a backlog entry |
| Flaky | Results differ between runs | A backlog entry; a quarantine counts as a skip and needs the human |
| Architecture gap | The interfaces cannot express it | Goes to the human |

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
