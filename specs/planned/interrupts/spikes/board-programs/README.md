# Programs on the board

Status: the measurement programs of [the spike of feature 2](../board-programs.md). Study code, run by hand; nothing in
`tools/` calls it, and no workspace of the repository has it as a member.

- `programs/*.s` are the programs, each with its vector table at the start of the code window. `common.inc` is what they
  share: the table, the log in the data window, and the handler of an exception that a program doesn't expect.
- `src/` is the host tool. The debugger alone loads a program, sets its start state, runs it with halting debug, and
  collects the outcome at its BKPT. It writes RAM, the core's registers, and the registers of the RCC, TIM6, and EXTI;
  no flash memory, no option byte, no FLASH register.
- `run.sh` assembles the programs, builds the host tool from a copy in `target/scratch/board-programs/host`, and runs
  it, inside the container. The manifest is `Cargo.toml.in`, since the gate takes each `Cargo.toml` of the tree as a
  workspace.

```sh
R=specs/planned/interrupts/spikes/board-programs/run.sh
./x hw $R programs 10                # every program ten times, every other run after a reset; or: programs 10 NAME...
./x hw $R mixed pendsv nvic wraps    # each of these after each other one, without a reset
./x hw $R start                      # start states that the debugger sets: pending exceptions, Handler mode
./x hw $R systick                    # SysTick under a halt and a step
./x hw $R options                    # the count of interrupts, the priority bits
./x hw $R access                     # each register's accesses, by width, lane, and privilege
./x hw $R cost                       # the time of each part of a case
./x hw $R runner                     # vectors-runner goes on beside a case; it sets the core to 160 MHz
```

`./x hw` takes the CodeHydra lock of the probe, which belongs to a workspace: from a worktree outside one, start the
worktree's `x` by its path with the workspace as the current directory.

A program's outcome prints as four lines: its end, the log's words, the registers (R0 to R14, MSP, PSP, and CONTROL with
the masks), and the nonzero registers of the System Control Space. A log's words are read against the program's source:
`MARK` writes a number, `LOGREG` a register. The images go to `target/scratch/board-programs/images`.
