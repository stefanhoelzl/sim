---
name: create-mcu-board
description: Create the capture board of a further MCU in hardware/boards/, from the choice of its package to the checked and routed board, with the human's decisions at each step. Takes the MCU as its argument, for example /create-mcu-board mcxn947. Use when the human asks for a capture board of an MCU that has none.
argument-hint: <mcu>
---

# create-mcu-board

The MCU: `$ARGUMENTS`. If it is empty, ask which MCU. If `hardware/boards/<mcu>/` exists, ask whether the human wants
to go on with that board.

Read first: [the board guidelines](../../../hardware/boards/docs/guidelines.md), the human's, which decide everything;
[how to work on a board](../../../hardware/boards/AGENTS.md); and, before the pin assignment,
[the routing rules](../../../hardware/boards/docs/routing.md). This skill says only what comes in which order and what
to look out for. The folder is `hardware/boards/<mcu>/`, the name in lowercase; `hardware/boards/mcxn947/` is the
example of every file.

Each step ends with something the human looks at, and with one question. The next step starts after the answer.

## Part and sources
1. Fetch the datasheet, the reference manual, the errata, the pin data, and the IBIS file with `fetch-source`. Look for
   further manuals that these refer to, for example a security manual.
2. Compare the packages: which peripherals each brings out, the fab's stock, the footprint, the IBIS model, and what
   the library can't place or route yet. Take what a package has from the datasheet's table, not from the vendor's pin
   data, which can list functions that the package lacks.
3. For each file that the build reads, find out whether a build can fetch it and whether its terms allow it in the
   repository. Settle this now: it stops the gate on GitHub at the end.
4. If the package is of a kind the library hasn't routed, route one side as a trial before anything else.

*The human decides the part.*

## Test units
Files: `src/roles.py`, `src/units.py`.
1. Go through the reference manual chapter by chapter. Each feature of each peripheral gets a test unit or the reason
   why it needs none. A list that uses every pin is not complete: count features, not pins.
2. Name every pin a test needs at the same time, those of other peripherals and of the system too: triggers, clocks,
   wake-up and low-power pins, reset, debug, and a pin on which firmware marks a moment.
3. Test only what firmware can observe or control. An electrical property is no test, and a measured voltage costs one
   of the few measuring pins of a tester.
4. Treat two instances of a peripheral as alike only if the manual says so. Where they are alike, leave the choice to
   the solver.
5. Have two agents check each peripheral chapter, each on its own and without the other's result, small chapters
   together. This is the one place for parallel agents. An agent reads its chapters in full, the register fields too,
   and says so for each chapter; one that read only a part goes on. Its brief names the points 1 to 4, the list, and
   the list of another board.
6. Settle each difference between the two with a citation. Compare the number of tests per area with another board, and
   explain a large difference.

*The human decides what is left out.* For each such test, say what it needs that the board lacks.

## Supplies
File: `src/supply.py`.
1. List the supply pins, what each feeds, the levels the test units need, and the order in which they may rise.
2. Take the switches of `lib/src/switches.py`. The boards behave alike: the target is off when the board gets power.
3. Add up the width of the circuits in front of each side of the target. A switch that finds no room there stands
   beside a tester.

*The human decides each supply switch.*

## Target circuit
Files: `src/target.py`, `src/target_circuit.py`, `src/checks.py`, `src/layouts/`.
1. Take the capacitors, crystals, and regulators from the vendor's documents, each value with its source. Look up how
   far a pin may go over its own supply, also while that is off.
2. Use the library's classes and layouts first. Draw only the layouts that are missing, and check each alone.
3. Let formulas settle the levels, the rise times, and the crystals.

*The human decides each new class or measure.*

## Pin assignment
File: `build/pins.json`.
1. Get one complete solve before improving the solver.
2. If it is slow or many lines cross, find the rule that causes it: drop one rule at a time in a simplified model. Then
   ask whether a test really needs that rule. Never take choices from the solver to make it faster.
3. Show a sketch of the testers round the target, the current and the new one side by side, with the number of lines
   that cross and the lines of each tester. Check that the testers stand all round the target, each in front of the
   middle of its stretch, with room for lines between neighbors.

*The human decides the assignment.* It stays from then on; only `--force` solves it again. Trials go to `.scratch/`.

## Layout
1. Show the placement before the routing.
2. Run `./x board build <mcu>`. It stops at the first thing that doesn't fit. Fix the library or the data, never the
   routed board, and go on until the one command does the whole board.
3. A fix is a rule for every board, not a case for this one. A changed routing rule goes to the human and into
   `routing.md`. If a rule is in the way, say so; don't replace it silently.
4. Look at the picture before the human does: detours, lines that cross in no order, tracks that change their width,
   and parts that crowd one side while another is empty.

*The human decides the layout.* The board keeps the size of the others.

## Other boards
- What two boards need goes into `hardware/boards/lib/`, not into a copy.
- Before a change of the library alters a finished board, ask. Then build that board too; its pin assignment stays.
- Compare the other boards with `main`, not with an earlier build of the branch: `build/pins.json`, and
  `build/otp.json` beside the last file in `otp/`. Tell the human about each difference. A further revision of a board
  may have another pin assignment, since the host reads it from the board's OTP; the files in `otp/` never change.

## Finish
- [ ] KiCad's check finds nothing, and every net is joined.
- [ ] `build/otp.json` names every wired pin at its tester pin, each with the rail that feeds it (`FED_BY`), and every
      state of every supply switch (`SWITCH_STATES`).
- [ ] The report lists the pins whose `min_edge_ns` is null: firmware must not drive them.
- [ ] The board builds from a copy that holds only the files git carries.
- [ ] The gate passes (`specs/process/README.md`, "The gate").
- [ ] The report names what the fab has to confirm: each footprint drawn for this board, and parts with little stock.
- [ ] The board has its line in the root `AGENTS.md` and in `hardware/boards/AGENTS.md`.

*The human decides the commit, the push, and the order.*

## All along
- If a step takes long, find out why before running it again: the load of the machine, one slow part, or a rule that
  leaves no solution. A long run saves its result after each stage.
- Say what is measured and what is estimated. A statement that turns out wrong is corrected in the next message.
