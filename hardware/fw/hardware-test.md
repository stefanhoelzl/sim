# Flashing and the hardware test

Read first: [driver-module firmware](README.md)

How the host flashes the driver module and reaches it from the container, and how the hardware test proves the
bridge and the SWD driver on a connected target, with the wiring of a NUCLEO-U575ZI-Q for it.

## Flashing the module
picotool loads the firmware ELF over the USB interface of the RP2350B boot ROM. A module that runs this firmware needs
no button: `picotool reboot -u`, selected by `--vid 0x1209 --pid 0x0001`, restarts it into the boot ROM through the
reset interface, and `picotool load`, selected by the serial number, loads the firmware into the boot ROM. A module
that runs other firmware enters its boot ROM when someone holds its BOOT button while plugging it in. So does a module
whose firmware enumerates without a serial number: `hw.py flash` refuses it, because picotool can't follow it.

```text
./x hw python3 -I tools/hw/hw.py flash
```

## The container's USB access
`./x hw <cmd>` runs a command in the pinned container, like `./x env`, with `/dev/bus/usb` bind-mounted and the SELinux
label of the container turned off, so the container sees each device node that appears, also after a module restarts
into its boot ROM. It holds the CodeHydra lock `fw-probe` while it runs, so only one workspace at a time uses the
module; when another workspace holds the lock, it refuses with one line on stderr and exit code 1. `./x env` and the
gate never see USB devices.

`ch lock run` releases `fw-probe` when its own process ends, even while another `./x hw` of the same workspace still
runs, so `./x hw` also holds the file lock `target/hw.lock` of its checkout and refuses a second call in the same
checkout with one line on stderr and exit code 1.

`./x hw` keeps the memory cap of `./x env` but not its lower CPU and I/O priority, so a gate running at the same time
doesn't starve the tools' timeouts.

The host gives the user access to the devices through a udev rule with `TAG+="uaccess"`, in a file that sorts before
systemd's `73-seat-late.rules`, for example `/etc/udev/rules.d/70-fw-probe.rules`:

```text
SUBSYSTEM=="usb", ATTR{idVendor}=="2e8a", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="1209", ATTR{idProduct}=="0001", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="0483", ATTR{idProduct}=="374e", TAG+="uaccess"
```

The first line covers the RP2350B boot ROM (`2e8a:000f`), the second this firmware, the third the STLINK-V3E of a
NUCLEO-U575ZI-Q, through which the ISA vectors' hardware oracle steps its cases. After the file is in place,
`sudo udevadm control --reload` and `sudo udevadm trigger --subsystem-match=usb` apply it without a reboot.

## The hardware test
`./x hw python3 -I tools/hw/hw.py test` runs on a connected target. It builds the tree's firmware, flashes it, and
reads back its build ID and protocol version, which the firmware reports in its answer to `SessionStart`. The build ID is the git tree hash of `hardware/fw/`
as it stands in the working tree: the tracked files plus the untracked files that aren't ignored, so `target/` stays out
and a deleted file drops out. `hw.py` computes it with plumbing commands on a temporary index (`GIT_INDEX_FILE`):
`git read-tree HEAD`, then `git ls-files -z --cached --others --exclude-standard -- hardware/fw/` piped into
`git update-index -z --add --remove --stdin`, then `git write-tree --prefix=hardware/fw/`. It passes the hash to the
build in the environment variable `FW_BUILD_ID`; a build without it, such as the gate's, reports `unset`. It checks the
module's USB descriptors against the values of `fw-protocol`, and then runs `fw-host-cli test`, which:
1. writes and reads a PIO I2C target through the I2C bridge, over the [I2C loopback](#wiring-a-nucleo-u575zi-q),
   and reads at an address no target matches, which answers `Nack(Address)`;
2. round-trips data through the arena, aborts a stream midway, checks `Busy`, and checks each kind of stream:
   - from the arena to a TX FIFO and from an RX FIFO to the arena, through a loopback program from TX to RX;
   - to `InstrMem`, by loading a program and running it, its output in the RX FIFO;
   - to `SmInstr`, by streaming `set` and `push` instructions and reading the RX FIFO;
   - to `PioReg`, by configuring a state machine through streams and reading `PioStatus`;
   - from an RX FIFO to `PioReg`, by a state machine that changes another one's clock divider, seen in the other's
     output rate;
   - from an RX FIFO to a TX FIFO, by two state machines in series, once paced by each DMA request;
   - a timer-paced stream whose `Wait` times out under a short timeout and finishes under a long one;
   - a chained pair of streams;
   - a USB loss by a USB port reset, then `NoSession`, then `PioStatus` with no state machine enabled;
3. reads the target's DPIDR through probe-rs at 1 MHz and 10 MHz, on GPIO 16 (SWCLK), 17 (SWDIO), and 22 (NRST);
4. flashes the target test image, verifies it, and measures the time of a 64 KB flash load;
5. resets and runs the image, halts it, reads its loop counter, resumes it, halts it again, and reads a larger
   counter;
6. steps one instruction and reads the changed PC;
7. writes 4 KB of SRAM in one block and reads it back;
8. connects under reset: the driver holds NRST low while it attaches, and the target halts at its reset vector.

For the I2C step, the test loads a PIO I2C target program on GPIO 6 and 7, with an address match, the
acknowledgment, and a small register file through the FIFOs, and turns on the pull-ups of GPIO 6 and 7 with
`PadConfig`. The step runs at 10 kHz, because its only pull-ups are the RP2350's internal ones, which are weak (32 kΩ
to 86 kΩ at 3.3 V, RP2350 Datasheet release 8 p. 1336), so the rise time can exceed the limit of standard mode,
depending on the wiring's capacitance. So the step covers I2C1, `PinAssign`, program loading, the FIFOs, and DMA.

`fw-host-cli` runs with a timeout in its own process group. When its output ends, `hw.py` waits for its exit code up
to a timeout; when it hangs or `hw.py` exits, `hw.py` kills the group. The first divergence and a short context go
to the terminal; the full logs go to `target/fw/hw-test/`. The author runs it while working, on a NUCLEO
until the capture board exists; it's a development tool, not a step of the gate or of the reviews.

## Wiring a NUCLEO-U575ZI-Q
The NUCLEO's on-board STLINK-V3E has to let go of the target first (UM2861 Rev 10 §7.3.4, Table 5). JP1 (STLK_RST)
on holds it in reset, and JP2 (T_NRST) off keeps it from resetting the target. JP4 stays at [1-2] and JP5 on, so the
target runs at 3.3 V like the module. The module reaches the target through CN5, the STDC14 connector: a SEGGER J-Link
Adapter Cortex-M takes its 1.27 mm 10-pin Cortex debug cable, which sits on CN5 pins 3 to 12 (Table 7), and offers
the 2.54 mm 20-pin J-Link layout; jumper wires connect four of its pins to the module's row EXT1, where module pin n
carries GPIO n - 4. VTref (pin 1) and 5 V (pin 19) stay open. The NUCLEO runs from its USB-C connector CN15 with JP6 at
[7-8], and stays powered while the wires stay connected: an unpowered target draws its supply from the module's pins
and doesn't answer on SWD. The STLINK USB connector can't power it here, because the STLINK held in reset doesn't
enumerate, and only an enumerated STLINK switches its 5 V on (§7.4.1).

```text
 J-Link 20-pin (2.54 mm)                       RP2350-PICO2-BB48, row EXT1
  7 SWDIO  ◄─────────────────────────────────► pin 21  GPIO 17
  9 SWCLK  ◄────────────────────────────────── pin 20  GPIO 16
 15 nRESET ◄────────────────────────────────── pin 26  GPIO 22
  4 GND    ─────────────────────────────────── pin 2   GND
```

Two more jumper wires on the module itself make the I2C loopback of the hardware test.

```text
 RP2350-PICO2-BB48, row EXT1
 pin 6   GPIO 2 (I2C1 SDA)  ◄──────────────────► pin 10  GPIO 6
 pin 7   GPIO 3 (I2C1 SCL)  ◄──────────────────► pin 11  GPIO 7
```
