# Host library

Crates: `fw-host`
Read first: [driver-module firmware](../README.md), [bridge protocol](../protocol/fw-protocol/README.md)

`fw-host` is the host side of the driver-module firmware: the bridge client and the SWD driver for probe-rs. The
command-line tool `fw-host-cli` and the hardware test use it to drive a module over USB. This file is its
crate-level text; the design is in the driver-module firmware's README, and this file links its sections.

```text
 probe-rs ──► SWD driver ──┐
                           ▼
 fw-host-cli test ──► bridge client ──► Transport ──► nusb adapter (fw-host-cli) ──► USB
                                        └──► fake, in the unit tests
```

## Concepts
- **Bridge client**: typed ops, request batching, and bridge sessions over the
  [bridge protocol](../protocol/fw-protocol/README.md).
- **`Transport`**: the port between the bridge client and USB. `fw-host-cli` holds its `nusb` adapter; the unit tests
  use a fake.
- **SWD driver**: the probe-rs driver over the SWD packet program; see
  [SWD on the host](../README.md#swd-on-the-host).

## How it works
- The client selects a module as [the USB device](../README.md#usb-device) states.
- The [hardware test](../hardware-test.md#the-hardware-test) runs the client and the SWD driver on a module and a target.
- The [guarantees](../README.md#guarantees) state the coverage of `fw-host`.
