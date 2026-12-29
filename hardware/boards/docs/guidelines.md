# Capture board guidelines

The concept of the board and how it is built. The human decides these; agents follow them and ask where they are
unclear.

```text
 test units, roles, classes ──► pin assignment ──► circuit ──► simulation ──► layout hints
 part and pin data                                                                 │
                     check, order ◄── placement, routing ◄── final schematic ◄─────┘
```

## Goal
- **G-1** One lab board, built once, to evaluate how the target chip behaves toward firmware. Tester chips drive and
  capture the target's pins.
- **G-2** Only what this goal needs is built, with as little code as possible: a few generic concepts, everything else
  is data for them.
- **G-3** The board is for a controlled lab. Protections go as far as the chip vendors' own evaluation boards go.

## What the test units decide
- **U-1** The test units define what the board needs. Circuit classes, supply switches, and simulated measures exist
  only because a test unit needs them. A test unit tests what firmware can observe or control, and no electrical
  property (the human's decision of 2026-12-28).
- **U-2** Before a new class, supply switch, or measure, the existing ones are reviewed: one is used or adapted. Only
  if none fits, the human is asked, and it is built after the human approved it.
- **U-2a** On every board the target is off when the board gets power. Each supply comes on only when the master has its
  tester switch it on (the human's decision of 2026-12-29).
- **U-3** One measure holds for every pin: voltage and current stay within what both chips can withstand, in the cases
  in which the firmware really drives the pin.

## Inputs
- **I-1** A role is a function from the datasheet, like UART_TX. It maps to the chip's functions (USART1_TX,
  USART2_TX), and the datasheet gives their pins.
- **I-2** A role is described once: its class and who drives it. A role that has to behave differently is another
  role.
- **I-3** A test unit lists its roles, what has to be tested on them, and the supply it needs. It names no pins, no
  register settings, and no test steps. The roles of one peripheral come from the same instance of it.
- **I-4** A class is the circuit between a target pin and its tester pin, with its control pins, and the classes it
  can share a pin with.
- **I-5** Every value has a source: a vendor document, a standard, or a formula over such values.

## The board
- **B-1** The target's supply is switchable and its clocks are controllable.
- **B-2** The testers are RP2350 chips. One master is connected to the laptop through USB-C, drives the target's NRST,
  BOOT0, and SWD, and controls the slaves through SWD and SYNC/TRIG. Its other pins take on test units like the slaves,
  which drive them through PIO. PIO plays fixed sequences from simple programs; no tester runs a protocol stack or
  state machine, so no line needs a neighbouring GPIO for one.
- **B-3** The circuits around the testers, the target, and the supply parts are copied from the vendors' reference
  designs.
- **B-4** Parts come from the fab's stock, basic parts where they fit, assembled on one side.

## Steps
- **S-1 Pin assignment.** One solver decides everything in one step: the pins of each test unit, the tester pin of each
  wired target pin and control pin, and the number of testers. Every test unit can run on at least one set of pins.
  Goals, in this order: as many target pins as possible, as few testers as possible, as few pins out of order around the
  target as possible, as many test units as possible on a single tester.
- **S-1a Several testers.** A test unit may use several testers; they share the clock and the start signal. It stays on
  one if it is faster than TRIG can pass a signal on. A role names the roles it reacts to: it is on their tester, or TRIG
  passes the signal on, one per test unit.
- **S-2 Circuit.** Each wired target pin gets the circuit of the classes used on it. The schematic follows.
- **S-3 Simulation.** The SPICE circuits come from the schematic, one for each target pin, and the supply. They show
  that each pin can do what its test units need. What a formula settles is not simulated.
- **S-4 Layout hints.** The simulation gives the resistor values and the longest track of each pin. The final
  schematic holds these values.
- **S-5 Placement and routing** are automated with existing tools. No manual fix on a routed board.
- **S-6 Check and order.** The routed board is compared with the schematic, and the fab's rules hold.
- **S-7** The steps run once, from first to last, with one command and without an automatic loop. If a step can't be
  met, the human sees why, and an input is changed.
- **S-8** A normal run takes seconds, a fresh solve minutes. A long step is a sign that something is wrong.

## Working together
- **W-1** The human decides the guidelines, every new class, supply switch, and measure, commits, and orders. Agents
  decide the rest and ask one question at a time.
- **W-2** One thing at a time, and each step ends with something the human can look at.
- **W-3** The project folder holds only what is in use. No second version beside the first, no reports, no history.
