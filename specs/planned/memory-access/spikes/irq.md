# Spike: where a timer interrupt's instructions go, and what taking it inside the run saves

Branch `study/rebuild-irq` (worktree `wt-rebuild-irq`), from `study/rebuild-pinned` 8adac8823. Native backend
(`SIM_BACKEND=native`), loop regions on, gate profile, main thread. Ir = callgrind instructions per interrupt, as the
difference of a 40- and a 10-iteration run divided by the interrupts per iteration (s3_timer 100, s3_multitimer 156,
p3_isr_status 100). Result files: `spikes/irq-results/`. Study code; nothing merges.

## Summary
- The whole interrupt is 33.7 k Ir on this base (native; 33.7 k with the r15 budget pin too, +0.1 %). The guest's
  own code is 228 Ir of it (0.7 %). The rest is the machine around 4 runs, 5 `on_event` calls, 10 instants and 10
  plans per interrupt.
- The largest stages:
  - the ISR's one MMIO store with its end-of-run commit: 7.8 k;
  - the core's `on_event` work: 7.0 k, of it exception entry 2.4 k, return 1.3 k, and the NVIC decision 0.5 k;
  - the framework's bookkeeping of the 7 core calls per interrupt (5 `on_event`, 2 helpers): 3.2 k;
  - the 4 run ends and starts: 4.6 k;
  - the run loop and its plans: 4.4 k;
  - the timer's event: 3.4 k;
  - the line change: 2.7 k.
- Built, switchable (`SIM_IRQ_INRUN=ret,req,wait`): the core takes the stop inside the run, through the same Rust
  pseudocode (one mechanism). The exception return at `EXC_RETURN`, the entry at a `CPSIE` that makes an interrupt
  due, and WFI all go through `on_event` inside the run, without a return to the dispatcher.
  - Measured with all three, after fix round 1, against the switch off: s3_timer 34.1 to 32.5 k (-4.6 %),
    s3_multitimer 34.3 to 32.7 k, p3 42.6 to 41.3 k.
  - Against the base without the hook (33.7 k), that is -1.1 k: the hook itself costs +0.43 k with the switch off,
    because its call is not gated before the bus context is built.
  - The exception return alone (`ret`) gives most of it: -1.3 k. WFI alone loses 0.1 k.
  - Zephyr kernel.timer: 17.15 M to 14.52 M Ir per guest ms (-15.3 %). CoreMark: +0.04 %.
  - Runs per interrupt: 4 to 2. Plans: 10 to 5.
- Leaving the dispatcher is cheap on this base. An empty instant is about 0.15 k and a plan 0.23 k, so a removed
  boundary saves about 1 k. What costs is the core call itself: an operation of the core's instance (open, collect,
  drain, about 1.4 k per call) and the Rust pseudocode with its bus accesses.
- Priced, not built: exception entry and return compiled from IR would save another 4 to 5 k (to about 27 k). The
  5 k target needs all of these together, plus the mmio spike's ideas 4, 5 and 7 (the store's 7.8 k, the line's
  2.7 k) and a cheaper timer event (3.4 k). None of them alone gets near it.
- A compiled entry that covers only the no-fault path leaves two mechanisms. A single mechanism needs every fault
  path as IR emitters with the pseudocode's names, and the NVIC state as plain register-block words with a served
  "highest pending" value, not tracked cells. See [The pseudocode rule](#the-pseudocode-rule-and-one-mechanism).
- Correctness with `SIM_IRQ_INRUN=all` against off (native):
  - guest state, console, time and cycles are identical on all 44 oracle images in both configurations, and on 10
    Zephyr and Cube images;
  - only the engine's `blocks` counter differs: on frac-48mhz (57 410 against 58 590) and over 70 s of
    `kernel.fpu_sharing` (by 1). The cause is not settled;
  - the gate's 13 firmware-test cases, among them the 4 CMSIS-6 CoreValidation images, pass with the same cycle counts;
  - the suites under the switch: 4 profile tests fail, because the in-run path doesn't book the recorder's `nvic`
    entry and return frames. One more test, the core's warning instants, failed before fix round 1 and now passes.
    `prof1_11` fails in both, as on the pinned spike.

## The breakdown (s3_timer, native, per interrupt)
Firmware: TIM2 at 100 kHz. The ISR (`IRQ45_Handler`) is 7 instructions with one store, `TIM2_SR = ~UIF`. The thread
loop runs `cpsid i; ldr; adds; bne; wfi; cpsie i`. Per interrupt the machine runs these steps:
1. a run up to `WFI`;
2. `on_event(Wait)`, then sleep and a jump in time;
3. the timer's instant: UIF sets and the line rises, noted on the core;
4. `on_event(Pending)`: the line pends, and WFI wakes (PRIMASK = 1, so nothing is taken);
5. a run of `cpsie`: the helper may make work due, so the run ends;
6. `on_event(Ran)`: exception entry;
7. a run of the handler up to the store, whose line fall ends the run;
8. `on_event(Ran)`, with nothing due;
9. a run of the handler's rest up to `bx lr`;
10. `on_event(IndirectBranch)`: exception return.

Each run end and each `on_event` opens an instant.

| Stage | Ir | What |
|---|---:|---|
| ISR MMIO (one `TIM2_SR` store) | 7 800 | store trampoline and routed write 3 270; the end-of-run instant's commit of the timer's anchors (`commit_clocks`, the counter recommitted after the write) 3 630; that instant's own work 900 |
| `on_event` work (5 calls) | 7 000 | `HandleExceptionTransitions` 4 160 (entry about 2 400: `PushStack` 8 stores 1 290, `ExceptionTaken` with the vector 410, activation and masks 250, its share of the function 420; return about 1 300: 8 pops 900 and its share 420; the NVIC decision `pending_exception` and `RawExecutionPriority` 530); wake 430; the fixed work of each call (`nothing_due`, stepping, debug events, `resume_point`, the functions' own) about 2 400 |
| core-call bookkeeping (the operations of 5 `on_event` and 2 helpers) | 3 200 | `with_core`'s open, `collect` of effects, the drain of the noted lines 480 |
| run ends and starts (4 runs) | 4 600 | `execute` and `begin_run` 1 540; the run hook `run_ended` in its operation 1 640; the dispatcher 990; 3 empty end-of-run instants 400 |
| run loop and plans | 4 400 | 10 plans 2 350; `slices`, `sync_breakpoints`, stepping and hold tests, `end_open` 2 080 |
| timer event | 3 400 | `fire_timer` 1 530; the instant's commit, the agenda's `next`, and the instant's own work 1 900 |
| line change (rise and fall) | 2 700 | `wire_store` into the core's noted input 910 + 890; the core's drain 480, `pend_open_lines` 290, `note_pend_events` 120 |
| `CPSIE`/`CPSID` helpers | 1 420 | two helper calls with their operations |
| WFI and wake, beyond the above | 460 | `wake`, `wait` |
| generated code | 230 | the guest's 13 instructions per interrupt |
| total | 33 700 | (`stages.py` sums to 33 665) |

The legacy profile's "other" 11.4 k is mostly the instants (6.6 k of `open_instant` with its tracked-memo work:
`mark_word`, `any_red_of`, `serve`, `read_in_frame`) and the run loop's own functions (`slices`, `plan_core`,
`plan_with`, `execute`, `drive`, 4.8 k). Their names fit none of the legacy buckets.

The "block end of about 2 k" is about 2.6 k per boundary here: run start and end 1.15 k, the run hook 0.4 k, the
after-`on_event` instant and plan about 0.4 k, and the `on_event` call's fixed part and operation about 0.6 k. Only
about 1 k of it is outside the core call.

The r15 budget pin moves nothing here: s3_timer 33 699 against 33 665, multitimer 33 915 against 33 881, p3 42 270
against 42 217.

The other rows:
- s3_multitimer: 33.9 k per interrupt, the same structure. Its three timers (100, 40, 16 kHz) never coincide closely
  enough to tail-chain: still 4 runs, 5 `on_event` and 4 `HandleExceptionTransitions` per interrupt, so the row
  doesn't exercise tail chaining.
- p3_isr_status: 42.2 k, +8.5 k against s3_timer, for its 9 `TIM2_SR` reads, 1 `DIER` read and 1 store (MMIO,
  the mmio spike's share).

## Pricing
Per interrupt (s3_timer), against 33.7 k, by mechanism:

| Mechanism | Saves | Status |
|---|---:|---|
| (a) stops taken inside the run (return, entry at `CPSIE`, WFI) through the Rust pseudocode | 1.55 k measured against off (1.1 k against the base without the hook) | built |
| (a') entry and return compiled from IR (stacking as fast stores, vector load, state in register-block words, the decision as a served value): replaces about 3.7 k of pseudocode and 2 of the core calls (about 1.4 k each) with about 0.3-0.5 k of generated code | about 4.5-5 k more | priced: entry and return Ir from the tree, compiled form estimated from the measured RAM store (9 Ir) |
| (b) WFI and wake without the general path: `on_event(Wait)` in the run is built (measured -0.2 k); a wake that doesn't go through an instant, a plan and `on_event(Pending)` needs the line to reach the core without an instant | about 1.5-2 k | built only the WFI half |
| (c) line change as a lowered deadline, no run end at the line fall (mmio idea 7) | 2.7 k line + 2.6 k one boundary | not built here (mmio spike, hole H7) |
| ISR store as a write form, the timer's anchors not recommitted at a W1C of UIF (mmio ideas 4, 5) | up to 7 k | mmio spike |
| timer event without tracked-memo bookkeeping | up to 2.5 k | outside both spikes |
| core-call operations without `with_core` bookkeeping (core state that generated code and the pseudocode reach directly) | 3.2 k | design question |

A sum is not a product of these rows: (a') removes core calls that (b) and (c) would also remove. The floor of the
interrupt is the guest's 0.23 k, plus 0.3-0.5 k for compiled entry and return, plus the timer event's lazy reaction
and one run boundary for the WFI sleep. That is about 2-3 k, so 5 k is reachable only with all rows together.

## What was built
- `sim-engine`:
  - `Env::take_stop(TakeStop, &mut BusCx) -> Taken`, default `Taken::No`;
  - `TakeStop` is `Indirect { target, stop_cycles }`, `Wait { kind, pc }`, or `Requested { pc }`;
  - `Taken` is `No`, `Continue { pc, cycles }`, or `Ended { pc, cycles }`;
  - `Exit::Handled`;
  - the dispatcher's `decode` offers an exit-target branch, a wait, and an exit request to the environment when
    budget is left and the run isn't a step (`Engine::take`). It charges the cycles the environment spent to the
    budget, so later accesses are at their exact instants and the run's deadline still holds. A changed
    translation configuration ends the run, and a run that goes on starts the loop-region observer afresh.
- `sim-machine` `RunEnv::take_stop`:
  - the conditions: nothing is due before the deadline, no output changed, the core didn't change
    (`System::ends_block`), and an exit request came from a helper that may make work due;
  - the sequence, as the machine would run it after the run's end: the run hook retires the cycles up to the stop
    (minus the stop's cycles for the return); then `Cpu::on_event` runs through `core_call` at the stop's instant;
  - the run goes on if the core runs and nothing became due; otherwise it ends with nothing pending (`Stop::Handled`);
  - the run's end retires only the cycles after the last mark (`inrun_mark`).
- The budget > 0 condition is what keeps the order exact. Position p < target means every event is at or after p's
  instant, and an executing core acts at p before events at p. The old path's plan put `on_event` first in exactly
  that case.
- A gap the first measurement found: `BusCx` (a slow path's guest memory) had no `fast_load`, so every read of a core
  call during a run took the routed bus path, about 1.1 k Ir per pop. With it added, the in-run return's pops cost
  what they cost between runs. The gap also slows the reads of the lazy-FP preservation helper today.
- Not changed: the exception pseudocode in `sim-cortex-m` (`exception.rs`), and the core's tests.
- Fix round 1, from the suites: the core's warnings moved in time (`core_effects`). Before an in-run `on_event` at a
  later time than the run's last slow path, the old path ran and ended the instant of those slow paths. The in-run
  path now does the same: `end_run` and `end_open` inside the run, and the run ends if that made something due. It
  costs `req` and `wait` most of their gain, because `CPSID` and `CPSIE` are slow paths of the same run.
- Lines (`git diff --stat`, `crates/`): 248 added, 12 removed in 8 files: the engine 131 (`env.rs` 52, `jit.rs` 74,
  `exit.rs` 3, `lib.rs` 2), the machine about 127 (`executor.rs`, `host.rs` 7, `fault.rs` 3), and the harness test
  match 1. Study scripts are in `spikes/irq/` (copies in `irq-results/`).

### Measured (after fix round 1, `totals-v3.txt`)
| Row (per interrupt) | base (no hook) | off | ret | req | wait | all |
|---|---:|---:|---:|---:|---:|---:|
| s3_timer | 33 665 | 34 094 | 32 788 | 33 738 | 34 205 | 32 543 |
| s3_multitimer | 33 881 | 34 310 | 33 004 | 33 937 | 34 421 | 32 742 |
| p3_isr_status | 42 217 | 42 646 | 41 539 | 42 290 | 42 755 | 41 292 |

Before the fix round, `all` gave 31 988, 32 152 and 40 541 (`totals-v2.txt`). With `all`, per interrupt: 2 runs, 3
in-run core calls (6.5 k with their operations), 5 plans, and 5 instants (`all-s3_timer-tree.txt`, before the fix).
The remaining run ends are the store's line fall, which ends the block as a consumed output, and WFI.

### Guard
Ir of the main thread per guest ms, (150 ms - 50 ms) / 100, production. The console and stats are identical without
the worker counters (`guard2.txt`).

| Image | off | all |
|---|---:|---:|
| Zephyr kernel.timer (SysTick) | 17 152 401 | 14 521 680 (-15.3 %) |
| Zephyr arch.arm.swap.common (PendSV), idle after its suite | 14 460 | 14 949 (+3.4 %) |
| Cube GPIO_IOToggle | 1 177 479 | 1 176 223 (-0.1 %) |

| Row (per iteration) | off | all |
|---|---:|---:|
| s1_coremark | 198 157 | 198 216 (+0.03 %) |
| p2_timebase (10 SysTick per iteration) | 19 436 856 | 19 423 739 (-0.07 %) |

The kernel.timer gain is far above s3's. That image's handlers return often, and each return is now taken in the run.
Its share per return was not attributed.

## The pseudocode rule and one mechanism
- The built variant keeps the rule whole. `ExceptionEntry`, `PushStack`, `ExceptionTaken`, `TailChain`,
  `DerivedLateArrival`, `ExceptionReturn`, `PopStack`, and `HandleExceptionTransitions` are the same Rust functions;
  only the caller moves from between runs to inside the run. Every fault path is the same code: STKERR, MSTKERR,
  STKOF, VECTTBL and lockup, UNSTKERR, INVPC, `return_fault`, lazy FP, CLRONRET, and sleep-on-exit. A path that
  leaves the core not running ends the run.
- Compiled entry and return (a') keep one mechanism only if the IR source covers every path, as emitter functions
  with the pseudocode's names, and the Rust path goes:
  - `push_stack`, `push_words` with the stack-limit floor, STKERR, `write_sp_on_entry` (STKOF), and `push_fp` with
    LSPEN and `update_fpccr`;
  - `exception_taken`, `vector` with VECTTBL as a terminal fault, `activate_exception`, `tail_chain`, and
    `derived_late_arrival`, which is recursive and needs a loop in IR with a bound;
  - `exception_return`, `validate_exception_return` (INVPC), `deactivate`, CLRONRET, sleep-on-exit, `pop_stack`
    (UNSTKERR, INVPC on the PSR mode), `pop_fp` with LSPACT, and `return_fault` with its three lockup paths;
  - the debug events after the transition (step, vector catch).

  That is about the 600 lines of `exception.rs` again as emitters, and the line-by-line review then reads IR builders
  against the pseudocode. The no-fault path alone (stacking, vector, activate; pop, deactivate) is about 40 % of it. A
  compiled fast path with a Rust exit for the rest is two mechanisms. It can stand only as a measurement, and this
  spike doesn't build even that.
- The real hole is the state, not the code. The pseudocode's state today is tracked model cells:
  - `exc: State<ExceptionState>` (pending, active and enable bits, priorities, PRIGROUP, IPSR), `masks` (the copy of
    PRIMASK, BASEPRI and FAULTMASK), `pended`, `irq_rise`, `event`, and `run`, all in `core.rs:258-282`;
  - VTOR, FPCCR and FPCAR, as register fields of the SCB window.

  Generated code can't write a tracked cell, because each write must reach the tracking. Compiling entry therefore
  needs these as plain register-block words, the way PRIMASK, BASEPRI, FAULTMASK, CONTROL, the stack limits, and
  `excl_valid` already are. The core window's register methods (ICSR, ISPR, IABR, SHCSR) would then read them as
  views. That is an architecture change in the core-model seam (core-machine.md "Registers in place").

## Core state the compiled entry would touch
| Item | Lives today | Invalidation dependency | Notes |
|---|---|---|---|
| pending, active, enable bits, priorities, PRIGROUP, IPSR | `exc` cell (`exceptions.rs:192-205`) | NVIC and SCB writes (window), lines (`pend_open_lines`), SysTick (`systick_zero`, `core.rs:376-381`, which pends internally, not through a line) | the decision is `pending_exception` (`exceptions.rs:616-635`): one pass over the pending and active words; execution priority is `boost(masks).min(raw)` (`exceptions.rs:537-590`) |
| PRIMASK, BASEPRI, FAULTMASK | register block plus the `masks` copy cell (`registers.rs:80-90`, `core.rs:263-268`) | `CPSIE`/`CPSID`, `MSR` (helpers), entry and return (`set_masks`) | `CPSIE` and `MSR BASEPRI` must re-evaluate the decision: today a helper that may make work due ends the block; in-run it's the `Requested` stop |
| CONTROL (nPRIV, SPSEL, FPCA) | register block | `MSR CONTROL`, entry, return | entry clears SPSEL and FPCA (`activate_exception`) |
| VTOR | SCB window field (`core.rs:1216`) | `VTOR` write | a compiled vector load bakes VTOR + 4n: invalidation on a VTOR write, or a load of VTOR at run time |
| FPCCR (LSPEN, LSPACT, CLRONRET, the ready bits), FPCAR | SCB window fields | `FPCCR` write, `fp_changed` | lazy FP: `push_fp` and `update_fpccr` on entry, `pop_fp_words` and LSPACT on return, `preserve_fp_state` in the FP-check helper |
| stack limits MSPLIM, PSPLIM | register block (`splim`), `stack_limits` cell (sticky config bit) | `MSR` writes | `write_sp_on_entry` (STKOF) and the floor in `push_words` |
| event register | `event` cell | `SEV`, `rxev`, entry and return (set) | WFE |
| exclusive monitor | register block `excl_valid` | entry and return clear it | |

## Cycles
- In-run, the cycles `on_event` returns are charged to the run's budget at the stop. The CPU position, the core's
  resume point (`resume_after`), and the instant of every later access come out as on the old path. The run hook
  retires only instruction cycles, so `S_RETIRE_ST` and the retired count don't change.
- The constants are those of `exception.rs:19-27`: entry 12, FP stacking 29, return 10, FP unstacking 27, tail chain
  6. A compiled entry must charge exactly these, because the oracle compares cycles.
- Under T1, wait-state latency of the stacking and vector accesses (SRAM on S-AHB, the vector in flash on C-AHB)
  would enter as each access's latency answer, on top of the constant. In-run, that is the same `CoreBus` path; in
  compiled code, the latency word of each store and load, as for any compiled access.

## Correctness
`SIM_IRQ_INRUN=all` against off, native, regions on:
- Cross-backend oracle, 44 board images, compile-first and production (88 runs):
  - 86 lines are byte-identical;
  - frac-48mhz differs in both configurations, only in the engine counter "blocks entered" (57 410 against 58 590):
    registers, SRAM, time, cycles, the recorder's counters, and semihosting are the same;
  - the cause is not settled. A guess: after an in-run stop the run goes on, and a later budget stop then cuts a
    different block, a prefix or a suffix. It counts dispatches, not guest state.
- Zephyr and Cube through `u585-full` (console and stats without the worker-timing counters): identical for
  arch.arm.swap.common (PendSV context switch), swap.common.fpu_sharing, arch.arm.interrupt,
  arch.arm.irq_advanced_features, arch.arm.interrupt.nmi, arch.arm.user.stack.float, kernel.timer (300 ms),
  kernel.context (300 ms), and GPIO_IOToggle (650 ms). The ztest images report SUITE PASS.
  `kernel.fpu_sharing.generic.arm` (70 s, lazy FP) has the same console and passes; its stats differ only in
  `blocks` (81 405 663 against 81 405 664).
- The oracle and image results above were rerun after fix round 1 and are the same (`images2.out`).
- The gate's 13 firmware-test cases (`l4.CASES`: 6 Zephyr, 3 Cube, 4 CMSIS-6 CoreValidation): 0 failures in both,
  with identical cycle counts per case (`l4-off.txt`, `l4-all.txt`).
- Suites `sim-machine`, `sim-gdb`, `sim-board-stm32u585`, `sim-board-armcm33`, `sim-cortex-m`, and `sim-harness`,
  native, gate profile (`suites-*.log`):
  - off: 1 failure, `recorder_tests::prof1_11` (pre-existing, as on the pinned spike);
  - all, after fix round 1: that one, plus 3 tests that read the profile's `nvic` entry and tailchain frames:
    `patterns::the_isr_status_pattern_reads_the_status_once_per_flag` (it counts the entries through the profile),
    `profile_models::the_model_profile_of_s3_timer_is_the_same_in_every_tier`, and
    `executor::tests::a_profiled_run_records_the_entry_and_return_of_each_exception`. `RunEnv::take_stop` calls
    no `P::event_begin`/`event_end`, so the recorder books no `nvic` frame for an in-run stop. That is a profiling
    gap of the study code, not guest behavior. A production form would open the frames inside the run's frame,
    which changes the stack shape these tests read (3 frames). That is a decision for the profile format.
  - all, before the fix round: also `core_effects::a_cores_warnings_reach_the_machine_in_order_with_the_models`. The
    warnings of a store and `SEV` were stamped at the WFI's time (700 ns instead of 500 ns), because the instant of
    the run's slow paths moved past the in-run `on_event`. Fixed as described in [What was built](#what-was-built).
- The core's own tests (`sim-cortex-m`, exception entry, return, tail chain, lazy FP, faults) pass in both. They
  call the pseudocode directly, which the spike leaves unchanged.

## Not built, and why
- (a') compiled entry and return: the time box, and the state hole above. A partial build would be the two
  mechanisms the brief rules out.
- (b) the wake half and (c) the line change: (c) is mmio idea 7 with hole H7 open (never a spurious pend), left to
  the mmio spike as the coordinator directed. The line's share is reported here as data: 2.7 k, plus the boundary at
  the store, 2.6 k.
- Real late arrival isn't modeled, only `DerivedLateArrival`. Nothing here tests late arrival.
- No new tests were written. The existing ones run under the switch:
  - split runs at every cycle around an interrupt: `invariance.rs` `splitting_a_run_changes_nothing`, 1 ps slices,
    busy program with interrupts every 500 ns;
  - split runs around WFI and wake: `sleep.rs`.

  Still open from the reviewer's list:
  - a named test for WFI with PRIMASK = 1 under the switch (s3_timer is that case and is oracle-identical), WFE
    with SEVONPEND, sleep-on-exit, debug halt and MON_STEP or C_STEP into and out of handlers, and vector catch;
  - snapshots around entry, and ICSR.VECTPENDING or ISPR read between a line change and the next step;
  - named mutation checks on priority, masking and tail-chain decisions.

  The switch sends `MON_STEP`/`C_STEP` to the old path, because the core then reports `Stepping` and the engine
  runs steps, which `take` skips. But no test shows it under the switch.
- The hook is not gated: with the switch off, it costs +0.43 k per interrupt. A production form would test the
  switch before building the bus context.

## Commits not kept
The commit this note names that neither main nor memory-access holds (8adac8823) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.
