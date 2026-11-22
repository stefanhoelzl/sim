# sim-armv8m-bus

Read first: [Memory access](../../specs/architecture/memory-access.md)

The memory system of an Armv8-M core on the Advanced High-performance Bus 5 (AHB5): [`Armv8mAhb5`]. A memory system
fixes the types every access carries ([`MemorySystem`](sim_periph::access::MemorySystem)); Armv8-M chips on AHB5,
such as STM32U5, STM32L5, STM32H5, nRF5340, and LPC55, share this one.

```text
 MemorySystem (sim-periph)
   │ type Attrs, type Error
   ▼
 Armv8mAhb5: Attrs = NeutralAttrs, Error = BusError
```

## Concepts
- [`Armv8mAhb5`]: a type with no values; it only names the attributes and the errors of an access. The master that
  issued an access isn't an attribute: the request names it by its `MasterPort`.

## Limits
- The attributes are the neutral set `NeutralAttrs` (privilege, security domain, debug, and why the access is made)
  and the error is the bus error `BusError`, the same two types as every other memory system, so the machine holds
  no type of this crate. The error has no variants of its own for the core's faults before the bus (the security
  attribution unit SAU, the memory protection unit MPU).
