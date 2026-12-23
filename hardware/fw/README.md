# Driver-module firmware

Crates: `fw-protocol`, `fw-core`, `fw`, `fw-target-test`, `fw-host`, `fw-host-cli`

The driver-module firmware runs on the driver module of a capture board, an Olimex RP2350-PICO2-BB48 with an
RP2350B. It makes the module a bridge that the host drives over the module's one USB cable: an I2C bridge on the
module's I2C pins, and a PIO bridge through which the host loads PIO programs, configures state machines, assigns
pins, and moves data. The firmware knows nothing about tests, pin maps, or SWD. The host does SWD itself: `fw-host`
drives a host-loaded PIO program from probe-rs to program and debug the STM32 on the board. The firmware is project
infrastructure, not a product: nothing outside the project uses it. It's the same for every SoC board, because it
knows only the module's fixed pins, and the host assigns every other pin.
Until a capture board exists, a NUCLEO-U575ZI-Q stands in for the SoC.

```text
 ┌────────────────────────────────────────────────────────────────────────┐
 │ host: the container of ./x hw                                          │
 │ hw.py ──► fw-host-cli ──► fw-host: bridge client, SWD driver           │
 │ hw.py ──► picotool                                                     │
 └───────────────────────────────────┬────────────────────────────────────┘
                                     │ USB: bridge interface, reset interface
 ┌───────────────────────────────────▼────────────────────────────────────┐
 │ fw on the RP2350B                                                      │
 │ USB device ──► bridge task ──► I2C bridge ──► I2C1                     │
 │                            └─► PIO bridge ──► DMA ──► PIO0 to PIO2     │
 │ GPIO 25: LED                                                           │
 └──────┬───────────────────────────────────────────┬─────────────────────┘
        │ GPIO 2 SDA, GPIO 3 SCL                    │ GPIO 0 to 47 except 2, 3, 25
        ▼                                           ▼
 ┌──────┴─────────────────────────┐  ┌──────────────┴─────────────────────┐
 │ I2C: EEPROM, INA226, others    │  │ target: SWCLK, SWDIO, NRST         │
 └────────────────────────────────┘  └────────────────────────────────────┘
```

The host reaches the module through `./x hw`, the one command whose container sees USB devices. There `hw.py` runs
the command-line tool `fw-host-cli` over the library `fw-host`, and picotool, the Raspberry Pi command-line tool for
RP2040 and RP2350 chips, which loads a new firmware over USB. The bridge task of `fw` runs each request on the I2C
bridge, which drives I2C1 on GPIO 2 and 3, or on the PIO bridge, which moves every host-directed write to the three
PIO blocks through DMA. The PIO blocks drive the pins that the host assigns them, such as the target's SWCLK, SWDIO,
and NRST, and GPIO 25 drives the module's LED.

## Concepts
- **Driver module**: the RP2350B module plugged into a capture board.
- **Target**: the STM32 that the host debugs through the module: the U585 on a capture board, or the U575 on a
  NUCLEO-U575ZI-Q.
- **Bridge**: what the firmware offers the host over the bridge interface: the I2C bridge and the PIO bridge.
- **Request** and **op**: see the [bridge protocol](protocol/fw-protocol/README.md#concepts).
- **Bridge task**: the task of `fw` that runs the requests.
- **USB loss**: a USB reset, a suspend, or the host's removal of the configuration.
- **Bridge session**: the time from a `SessionStart` to a `SessionStop` or a USB loss.
- **Arena**: the buffer of the PIO bridge, all RAM that the firmware doesn't use itself; the host fills and reads it
  with `BufWrite` and `BufRead`, and DMA moves data between it and the PIO.
- **Bridge channel**: a DMA channel that the PIO bridge owns. `SessionStart` lists them.
- **Stream**: one transfer that a bridge channel runs between two [endpoints](protocol/fw-protocol/README.md#endpoints).
- **`StopAll`**: the op that undoes everything the host started; see the [table of ops](protocol/fw-protocol/README.md#ops).
- **Fixed pins**: the pins GPIO 2 (I2C1 SDA), GPIO 3 (I2C1 SCL), and GPIO 25 (the LED), which the firmware keeps for itself.
- **Boot pad state**: input on, pulls off, isolation on, and no function; every GPIO but the fixed pins is in it at
  boot and after `StopAll`.
- **SWD packet program**: the PIO program of `fw-host` that runs a batch of SWD packets.
- **Target test image**: `fw-target-test`, a target firmware that the hardware test flashes, runs, halts, and reads.
- **Hardware test**: `tools/hw/hw.py test`, the run that proves the bridge and the SWD driver on a connected target.

## How it works
### Crates
`hardware/fw/` is a separate Cargo workspace, so that embassy's dependency tree stays out of the simulator's
`Cargo.lock` and layer rules. It has three parts: `protocol/`, `probe/`, and `host/`.
- `fw-protocol` (`protocol/`, `no_std`, no heap, built for the host and the target): the request and response types,
  their postcard encoding, the protocol version, and the USB identity that both sides need (VID:PID, interface
  numbers, and classes). Its crate-level text is the [bridge protocol](protocol/fw-protocol/README.md). Its unit tests run on the
  host.
- `fw-core` (`probe/`, `no_std`, built for the host and the target): every decision of the firmware: the decoding
  of ops into typed commands, the endpoint and register addresses, the table of valid streams, the arena bounds, the
  fixed pins, the PIO windows, the clocks, the LED status, the boot pad state, and the serial number. It takes the
  USB identity from `fw-protocol`. Its crate-level text is this README. It has no hardware access; its unit tests run
  on the host against fake time.
- `fw` (`probe/`, binary, `thumbv8m.main-none-eabihf`): the embassy-rp glue: clocks, the USB device and its classes,
  the reset interface, the bridge task, the I2C1 driver, the register access for the PIO, GPIO, and pads, the DMA
  module, the LED task, the watchdog task, and the panic handler. It holds no decision that `fw-core` could make.
- `fw-target-test` (`probe/`, binary, `thumbv8m.main-none-eabihf`): the target test image for the STM32U575.
- `fw-host` (`host/`, library): the bridge client with typed ops, request batching, and bridge sessions; the USB
  transport behind the port `Transport`, with a fake for its unit tests; and the SWD driver for probe-rs. Its
  crate-level text is [the host library](host/README.md).
- `fw-host-cli` (`host/`, binary): the `nusb` adapter of `Transport`, the probe-rs `Session` adapter, and the
  command-line `main`, with the command `fw-host-cli test`.
- `vectors-protocol` (`protocol/`), `vectors-runner` (`probe/`), and `vectors-oracle` (`host/`): the ISA vectors'
  hardware oracle, whose design is [ISA vectors](../../specs/architecture/isa-vectors.md#a-run-on-the-board).
  `vectors-oracle programs` runs [the board's programs](../../tests/vectors/README.md#the-programs) by the debugger
  alone, without the runner and at the reset clock.

`fw` builds on `fw-core`, and `fw-host-cli` on `fw-host`; the [bridge protocol](protocol/fw-protocol/README.md#decisions)
states how both sides depend on `fw-protocol`. The gate checks the workspace as
[the gate](../../specs/process/README.md#the-gate) states.

The workspace has no property tests. Its rules over large input spaces are unit tests over systematic cases: the
edges of each range, every value of each small choice, and, for the pin ops' long histories and the stream ops'
choices, the rows of a covering of every pair of values of every pair of columns, with the values the covering leaves
open from a hash of the row. The covering and the hash are `tests/cover.rs`, which the unit tests of `fw-core` and
`fw-protocol` include with `#[path]`.

### USB device
The firmware is a composite USB device with VID:PID `1209:0001`, pid.codes' test PID, which allows in-house devices
that are never given away. Every module with this firmware stays in-house; a device that leaves needs its own PID. The firmware
asks for 500 mA (`bMaxPower`), the capture board's budget. Its serial number is the chip ID from the
one-time-programmable memory as 16 uppercase hex digits, the boot ROM's serial number (RP2350 Datasheet release 8
§5.7.2, p. 376), because picotool follows the module across its restart into the boot ROM by an exact match of that
string (picotool 2.3.1, `main.cpp` and `picoboot_connection.c`, `sources/manifest.toml`). If reading the chip ID
fails, the device enumerates without a serial number: the bridge still works, `fw-host` finds the module only while
it's the only bridge on USB, and picotool can't follow it into the boot ROM.

| Interface | Class | USB endpoints | String |
|---|---|---|---|
| Bridge | 0xFF/0/0 | bulk OUT, bulk IN | `fw bridge` |
| Reset | 0xFF/0/1 | none | `Reset` |

The product string is `fw bridge`. `fw-protocol` holds the IDs, interface numbers, and classes, `fw-core` the
strings and the power draw, and `fw` builds the descriptors from them.
`fw-host` selects a module by its serial number and the bridge interface's class. The reset interface is the one picotool knows from the Raspberry Pi SDK: a vendor request on it
restarts the RP2350B into its boot ROM. Of the request's flags, only the two that turn off the boot ROM's mass-storage
or PICOBOOT interface reach the boot ROM; its activity-LED flags don't, so the boot ROM drives no GPIO.

### Requests and sessions
The bridge task decodes a whole request, and `fw-core` checks every host value against its type, before the first op
runs, so a malformed request runs nothing. The ops of a decoded request then run in order, and the first op that
fails stops the request. Outside a bridge session the bridge task runs only `SessionStart`, which runs `StopAll`
first. `SessionStop` and a USB loss run `StopAll` and close the bridge session; a USB loss also cancels a `Wait` or
an I2C op in progress. The [transport](protocol/fw-protocol/README.md#transport) and the [table of ops](protocol/fw-protocol/README.md#ops)
give every result.

### The I2C bridge
The I2C bridge drives I2C1 on GPIO 2 (SDA) and GPIO 3 (SCL), with the RP2350B's internal pull-ups off, because the
board has its own. A missing acknowledgment answers whether the address or a data byte went unacknowledged, from
`TX_ABRT_SOURCE`, which says which but not where. After a `Timeout` or an `Aborted` result, the bridge re-initializes
I2C1 at the configured speed. A USB loss acts as `SessionStop`, whose `StopAll` re-initializes I2C1 at the default
speed; the [I2C rows](protocol/fw-protocol/README.md#ops) give the default.

### The PIO bridge
The PIO bridge writes to the PIO only through DMA: programs, state machine configuration, start and stop, FIFOs, and
instruction streams. The CPU touches the PIO only for the firmware's own duties: `StopAll`, the reads of
`PioStatus`, the LED's read of which state machines run, and the writes of `GPIOBASE` for `PinAssign` and
`PinRelease`. It writes the GPIO function and pad registers for `PinAssign`, `PinRelease`, and `PadConfig`.

`PinAssign` gives pins to one PIO block. Each block sees a window of 32 GPIOs, starting at GPIO 0 or GPIO 16
(GPIOBASE), and the bridge is the one owner of GPIOBASE: it sets 16 when any pin assigned to the block is 32 or
higher, and 0 otherwise. The bridge never changes the GPIOBASE of a block while one of its state machines runs; the
[pin rows](protocol/fw-protocol/README.md#ops) list the refusals.

`Stream` configures a bridge channel without starting it, `Start` starts channels, and `Wait` waits for them to
finish. `fw-core` tracks which channels a `Stream` configured, and `StopAll` and `Abort` clear that. A state
machine's DMA request, one of the four DMA pacing timers, or nothing paces a stream. The host loads a program with
`BufWrite` and a stream from the arena to the instruction memory, and configures a state machine with `BufWrite` and
one stream from the arena to each register. One write of `Ctrl` with its next-block and previous-block bits starts
state machines across blocks at once.

While any bridge channel runs, the arena belongs to DMA, and the [buffer ops](protocol/fw-protocol/README.md#ops) refuse. The
arena is a fixed `ARENA_BYTES` static after a stated stack reserve, out of the RP2350's 520 KB SRAM; the link fails
if it doesn't fit. Only the private module `fw::bridge::dma` programs the DMA channels and hands the arena to them;
it's the one module of the workspace with `unsafe` code.

Waiting belongs to the PIO: a program waits with `wait irq`, `wait gpio`, IRQ flags, and FIFO and DMA pacing. The
firmware waits only for bridge channels to finish: `Wait` polls them every 100 µs, without a DMA interrupt, up to
its timeout, which the [`Wait` row](protocol/fw-protocol/README.md#ops) bounds. The bridge task awaits while it waits, so the
watchdog task keeps running.

### SWD on the host
The SWD driver of `fw-host` implements probe-rs's `DebugProbe` and `RawDapAccess` directly, as probe-rs's own
`linuxspidevswd` driver does, and connects through `Probe::from_specific_probe`. It uses probe-rs 0.32 as a library,
with its default features off, so no `hidapi`. The driver assembles the SWD packet program with `pio_asm!` on the host,
loads it through the PIO bridge, and assigns it the SWD pins. One stream feeds a batch of SWD packets from the arena
to the program's TX FIFO, and another drains its answers from the RX FIFO to the arena, in one USB round trip. The
program counts idle cycles itself, so an idle packet of any length is one TX word and answers one RX word.

On an ACK that isn't OK, the program enters a drain mode: it pulls each remaining packet without clocking SWD and
pushes an answer marked as not run, so the streams' counts complete and `Wait` ends normally. The driver resubmits a
batch that met a WAIT from the failed packet, in the same request as the resume, up to its setting `wait_retries`, 100
by default as in CMSIS-DAP 2.1.2 `DAP.c`, `DAP_Setup`. Before the resubmitted packet it clocks idle cycles, doubling
with each WAIT up to its setting `max_wait_idle`, as probe-rs's own bit-banging drivers do, and while WAITs keep coming
it clocks them before each AP access, DP write, or read of `RDBUFF` that follows an AP access too. After the first WAIT,
it keeps at least 32 idle cycles until the session ends. A batch whose last packet is an AP access ends with 44 idle
cycles, so that the target finishes the access before SWCLK stops until the next batch. A FAULT or a missing
acknowledgment goes back to probe-rs as an error after the drain. A program that hangs takes the recovery path: the
driver sends `Abort`, clears the FIFOs by toggling `FJOIN` through `ShiftCtrl`, restarts the state machine with
`SM_RESTART` through `Ctrl`, jumps it to its entry through `SmInstr`, and resumes. Before its `SessionStart`, the host
tool sends a request without ops and skips its answer, so that an answer an earlier host left behind can't pass as the
answer to `SessionStart`. If the answer to its `SessionStart` doesn't decode or carries another request's sequence
number, the host tool resets the module's USB port once and starts again, which drops what an earlier host left behind.
The driver closes the bridge session when probe-rs detaches it and when it drops, as probe-rs's CMSIS-DAP driver does,
because probe-rs's `Session` never detaches its probe: it runs the queued writes, disables the state machine, and sends
`SessionStop`. After it closes the session, it sends nothing more.

The SWD packet program only pulls NRST low or releases it, through the PIO's pin direction, and never drives it high;
the target's own pull-up releases it. The RP2350B runs at 144 MHz, the clock the capture board needs. The driver
computes an integer PIO clock divider for the requested SWD clock, rounding to the next slower one, because a
fractional one makes some bits shorter than the rest (RP2350 Datasheet release 8 §11.5.5).

### Pins
`fw-core` lists the fixed pins and the [boot pad state](#concepts) of every other GPIO; the boot pad state is what
the capture board's firmware rules require for its sense inputs. The pin ops never change a fixed pin. `PinAssign`
sets a pin's function to the PIO block, turns its input on, and clears its isolation; an assigned pad starts at
4 mA with slow slew. `PadConfig` sets its pull, drive, slew, Schmitt trigger, and input. The bridge accepts GPIO 46
and 47, the capture board's sense inputs; the host's board rules keep them undriven.

### LED and watchdog
The LED shows the module's state at a glance, and its error codes show only what the module can't report over USB.
An error code wins over the fast blink, the fast blink over the slow blink, and the slow blink over steady on.

| Pattern | Meaning |
|---|---|
| On | A host has USB configured, or the 5 s before code 1 haven't passed yet. |
| Slow blink, 500 ms on and 500 ms off | A bridge session is open. |
| Fast blink, 100 ms on and 100 ms off | Any state machine runs. |
| Error code: n blinks of 200 ms on and 300 ms off, then 1.5 s off | An error that the module can't report over USB is active. |

A code shows its error as long as it lasts. What the host reads over USB, such as an I2C device that doesn't answer,
shows no code, and neither does a past event, such as a restart.

| Code | Error | Starts | Ends |
|---|---|---|---|
| 1 | No USB host | No host configures USB for 5 s after boot or after a USB loss. | When the host configures USB, or at the resume from a suspend that came while the host had USB configured. |

The watchdog task of `fw` feeds the RP2350's watchdog every 250 ms, and the watchdog restarts the module when the
feeding stops for 1 s. `fw`'s panic handler restarts the module through the watchdog.

### Flashing and the hardware test
[Flashing and the hardware test](hardware-test.md) describes how the host flashes the module, the container's USB
access, the hardware test, and the wiring of a NUCLEO-U575ZI-Q.

## Guarantees
- `fw-protocol`, `fw-core`, and `fw-host` have 100 % region coverage from their unit tests on the host, like every
  crate of the simulator.

## Invariants not enforced by types
- **`fw-spawn-once`**: `fw` spawns each embassy task once at boot. Spawning fails only when a task's pool is full,
  which one call at boot can't reach, and no type carries "called once." Exit: none, the API is embassy's. Checked
  from outside: every hardware test run boots the firmware.
- **`fw-init-once`**: `fw` initializes each `StaticCell`, the USB buffers among them, once at boot; a second
  `StaticCell::init` panics. No type carries "called once." Exit: none. Checked from outside: every hardware test run
  boots the firmware.
- **`fw-serial-ascii`**: the digits of a `SerialNumber` are the characters 0 to 9 and A to F, so its
  conversion to a string can't fail; only `SerialNumber::from_chip_id` writes them.
  Rust has no safe conversion of bytes to a string without a check, and `fw` needs a string for its descriptor.
  Exit: none. Checked from outside: the unit tests of `fw-core`'s `usb_identity` render chip IDs with every digit.
- **`fw-watchdog-cell`**: `fw` stores the `Watchdog` in its static cell, a `Cell` behind a blocking mutex, once at
  boot, before it spawns any task, so the watchdog task finds it there. No type carries "stored before the first
  task runs." Exit: none. Checked from outside: every hardware test run boots the firmware, which then runs for
  minutes without a restart.
- **`fw-dma-arena`**: while any bridge channel runs, only DMA touches the arena; the buffer ops refuse, and
  `fw::bridge::dma` is the only code that hands the arena to a channel. Every arena range that `fw-core` passes to
  `fw` lies inside `ARENA_BYTES`, because `fw-core` checks it against the arena size `fw` gives it; the copies index
  the arena, which panics past its end. No type carries it, because the DMA controller reads and writes the arena
  outside the borrows the compiler sees. Exit: none. Checked from outside: the DMA steps of the hardware test, and
  the unit tests of `fw-core` for the table of valid streams and for `Busy`.
- **`fw-response-fits`**: every response fits the transmit buffer, because decoding refuses a request whose answer
  could exceed `max_response`; the response writer indexes the buffer, which panics past its end. No type carries
  the bound, because it depends on each request's contents. Exit: none. Checked from outside: the unit tests of
  `fw-core` at the bound.
- **`fw-packet-fits`**: the bridge task's receive buffer has the bridge endpoint's packet size, so a bulk OUT read
  can't overflow it; embassy-rp's `read` would answer `BufferOverflow` without re-arming the endpoint. No type ties
  the buffer's length to the endpoint's packet size, because embassy-usb takes the size as a value. Exit: none.
  Checked from outside: every hardware test run sends requests of many lengths over the bridge interface.

## Limits
- `fw` and `fw-target-test` run only on hardware, and `fw-host-cli` holds only the `nusb` adapter, the probe-rs
  `Session` adapter, and the command-line `main`: these three crates have no unit tests and count for no coverage. The
  gate builds and lints them, and the hardware test, run by hand during implementation, is their only check. This is the
  one exception to the coverage guarantee of [testing](../../specs/architecture/testing.md#guarantees), with the
  ISA vectors' runner below.
- `vectors-runner` runs only on the board, written into SRAM2 by `vectors-oracle`; it has no unit tests and counts
  for no coverage, and `vectors-oracle`'s `main.rs` and `adapter.rs` (the command line and the probe-rs adapter on the
  STLINK-V3E) neither. `vectors-protocol` and the rest of `vectors-oracle` are host-tested; `vectors-oracle selftest`
  checks the runner and the adapter on the board before each record, and `vectors-oracle programs selftest` the mode of
  the programs before each of theirs.
- JTAG and SWO aren't built: the capture board wires no JTAG, and no capture needs SWO.
- The hardware test runs SWD at 1 MHz and 10 MHz only; the test runs no faster clock.
- The capture board's pin map in its EEPROM isn't read: the host assigns the pins itself.
- The firmware doesn't check the capture board's power rules: a host that drives a pin while the target's VDD is off
  drives it through the board's series resistors.
- Every in-house test device shares `1209:0001`; a second device with that ID on the same host shows up in
  `fw-host`'s device list too, and `fw-host` tells them apart by their serial numbers.
- The module can't sense the target's power, so the LED has no pattern for it.
- The watchdog doesn't catch a task that awaits forever while the executor still runs.
- A panic before `fw` stores the watchdog in its static cell restarts the module only when the watchdog times out.
- The LED doesn't show why the module last restarted.
- A panic inside `embassy_rp::init` hangs the module until someone unplugs it, because the watchdog doesn't run yet.

## Decisions
- Rust on embassy-rp. Why: the firmware, its host tools, and the simulator stay in one language, and the protocol
  logic is unit-testable on the host.
- A generic I2C and PIO bridge, with SWD on the host. Why: one mechanism in the firmware for tests and debugging.
- The hardware test uses only probe-rs, as a library of the host tools `fw-host` and `fw-host-cli`. Why:
  probe-rs is the one debug tool needed.
- The host assigns the pins; the firmware has no pin map. Why: which pin belongs to which PIO block may change
  each time the host configures the PIO again at run time.
- NRST is a regular PIO pin. Why: the SWD pins come from the host like every other pin.
- The bridge is the one owner of GPIOBASE. Why: one source for the window that `PinAssign` checks.
- Every host-directed write to the PIO goes through DMA. Why: one way to reach the PIO, and batches run without a USB
  round trip.
- The driver handles a WAIT with idle cycles and a resubmission, not the SWD packet program. Why: the program fills
  all 32 slots of its block, and a retry in the PIO needs the request byte again, which no free register can hold.
- The SWD packet program counts the idle cycles of an idle packet from one TX word. Why: idle cycles then cost the
  full-speed USB 4 bytes each way at any length, not a word per 32 cycles.
- Waiting belongs to the PIO; the firmware waits only for bridge channels, with a timeout. Why: the PIO already has
  wait instructions and IRQ flags, and the firmware stays free of test logic.
- `MAX_WAIT` bounds every `Wait`. Why: it bounds `StopAll`'s latency and keeps one request from holding the session.
- I2C on the RP2350B's I2C1 peripheral, not on a PIO block. Why: the I2C peripheral needs no PIO block, and the
  EEPROM must be readable before any PIO setup.
- `SessionStart` runs `StopAll`. Why: a host that crashed leaves no state machine running and no pin driven.
- A USB loss closes the bridge session. Why: a new host starts from a known state.
- The arena takes all RAM that the firmware doesn't use itself, as a fixed size the link checks. Why: captures and
  batches get the most room.
- A separate Cargo workspace. Why: embassy's dependency tree would otherwise enter the simulator's lockfile, its
  duplicate-version check, and its layer rules.
- The split into `protocol/`, `probe/`, and `host/`. Why: see the [bridge protocol](protocol/fw-protocol/README.md#decisions).
- The USB transport of `fw-host` behind the port `Transport`, with a fake. Why: the unit tests check the client logic
  without a device.
- The `nusb` adapter, the probe-rs `Session` adapter, and the command-line `main` in a crate of their own,
  `fw-host-cli`. Why: `fw-host` stays a library with 100 % region coverage.
- The RP2350B runs at 144 MHz from the start. Why: the capture board needs that clock for its integer HSE and LSE
  dividers, and the module's timing then doesn't change when the board's functions arrive.
- VID:PID `1209:0001`. Why: the module stays in-house, and the tools find it by its serial number and its interface
  class.
- The reset interface of the Raspberry Pi SDK. Why: picotool knows it.
- USB devices only in `./x hw`, under a CodeHydra lock. Why: a gate or an agent can't flash or reset hardware by
  accident, and two workspaces can't use the module at once.
- One module with `unsafe` code, `fw::bridge::dma`, under `#![expect(unsafe_code)]` with its reason; the crate root
  of `fw` denies `unsafe_code`, and every other module of `fw` and every other crate forbids it. Every block carries a
  `// SAFETY:` note, which clippy's `undocumented_unsafe_blocks` checks in the gate. PIO, GPIO, and pad registers go through embassy-rp's peripheral access crate, whose
  register writes are safe. Why: the compiler can't check DMA writing memory that the program owns, and one small
  audited module is honest about where that risk is.
- A panic resets the module. Why: nothing can read a panic message without a probe on the RP2350B.
- The LED blinks numbered error codes. Why: one green LED is the module's only indicator, and a count is readable
  without a host.
- A watchdog restarts a hung firmware. Why: a hang or a HardFault would otherwise freeze the bridge until someone
  unplugs it.
- The LED's error codes show only what the module can't report over USB. Why: what the host reads over USB needs no
  LED; the LED covers what only it can show.
- The watchdog has a task of its own, apart from the LED task. Why: on the cooperative executor a stall of any task
  stalls all, so the watchdog task stops feeding exactly when the firmware hangs.
- The NUCLEO through CN5 and a J-Link Adapter Cortex-M. Why: no Zio connector carries SWCLK and SWDIO, and the
  morpho positions are holes without headers.
- The hardware test is a development tool, not a gate or review step. Why: the NUCLEO setup lasts only until the
  capture board exists.
