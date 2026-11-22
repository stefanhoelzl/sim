# Planned

Designs that are signed off and not built. [specs/architecture/](../architecture/README.md) describes only what is
built on main. A file here carries a status line and the item ID. When an item builds its part, it moves that part, in the same
branch, to where built design of its kind lives: `specs/architecture/` or the crate's rustdoc for the simulator,
`docs/` for users, and `specs/process/` for the development process. The last step of the item deletes the planned
file.

## Reading order
Start with [usage.md](usage.md) for what users see, then [external-interfaces.md](external-interfaces.md) and the
files it lists for the interface design.

## Files
- [scope.md](scope.md): the goals of v1 and v1.1, the acceptance firmware, and the use cases
- [external-interfaces.md](external-interfaces.md): the interface mechanism: bundles, nets, endpoints, abstraction
  levels, pin multiplexing, and the order of work (v2 and v3)
- [interface-nets.md](interface-nets.md): net models, parties, shared types, and the framework guarantees
- [bus-behavior.md](bus-behavior.md): the common behavior of bus, stream, and state nets
- [interface-time.md](interface-time.md): pacing, host input, and the limits of bus nets
- [interface-protocols.md](interface-protocols.md): the I2C, SPI, USB, Ethernet, MDIO, and CAN decisions
- [analog-waveform.md](analog-waveform.md): the analog value, the pin net, and internal analog channels
- [interfaces/](interfaces/README.md): the signed-off interface pages: analog, UART nets, SPI, I2C, CAN, USB, and Ethernet
- [internal-interfaces.md](internal-interfaces.md): signals between blocks inside the chip, such as the DMA handshake
- [fp-and-stack-limit.md](fp-and-stack-limit.md): faster FP paths (`A-fp-P4`): pure-function helpers and a guarded
  native fast path
- [pins-and-streaming.md](pins-and-streaming.md): streaming additions: waveform signals, lazy regions, bulk writes,
  and analog sources
- [usage.md](usage.md): the usage model, the control API (JSON-RPC), the distribution, and user peripherals
  (`A-usage-model`, v2 and v3)
- [reactive-state/](reactive-state/README.md): cells and tracking, time, connections, the access path, transfers,
  and caches as one framework for peripheral models (`A-reactive-state`), with the user doc pages it publishes
- [host-bridges.md](host-bridges.md): bridges to host mechanisms: virtual COM, Ethernet, and USB (v2 and v3)
