# sim-periph-stm32

STM32 peripheral IP models, organized by IP version, the STM32 bus middleware ([`bus`]: the AHB-to-APB bridge; the
RCC's gate is [`rcc::BusGate`]) and the generated peripheral windows of the STM32U585 ([`u585`]) and its Default
Stubs ([`u585_stubs`], one generated `#[model]` per stub layout).

## Invariants not enforced by types
- **`gpdma-channel-number`**: a channel number the GPDMA model derives lies in the range of the port type it
  converts to: a bit position of a 16-bit channel set (`masks.rs` `members`, the arbiter's grant) is a `Channel`,
  the number of a `LinearChannel` or a `TwoDChannel` (the index of a register array) is a `Channel`, and a
  `Channel` below or from 12 is a `LinearChannel` or a `TwoDChannel` (`Kind::of`). Not enforced: `PortNumber` has
  no conversion from a bit position or between ranges, so the one conversion (`gpdma.rs` `port`) goes through
  `TryFrom`. Guard: `src/gpdma/tests.rs` `a_channel_set_names_its_members_lowest_first`,
  `a_channel_indexes_the_register_arrays_of_its_kind` and `the_2d_arrays_of_an_enabled_channel_keep_their_words`,
  and the arbiter's tests in `src/gpdma/arbiter.rs`. Exit: a conversion of `sim-periph` from a bit set of ports
  and from a narrower range of port numbers.
- **`slot-after-anchor`**: a slot of the GPDMA model not made yet is an edge of its clock after the clock's anchor,
  so its instant exists (`gpdma/transfer.rs` `slot_instant`): the slot action makes its slots at their edges, and
  the machine makes the deferred ones in a catch-up before the clock takes a new value (it catches a deferred
  writer up before each of its handlers). Not enforced: the beat engine kept until the transfers rebuild keeps its
  slots as counts of the clock and asks the clock for an edge's instant, which a clock answers only from its
  anchor on. Guard: `src/gpdma/tests.rs` `deferred_slots_across_clock_changes_keep_their_edges`. Exit: the
  rebuild of the beat engine on a transfer master, which seeks its slots on the clock instead.
- **`noted-line-in-range`**: the line of a `Note` that the GPDMA model's noted reaction (`gpdma.rs` `requested`)
  takes is a `Line`: the framework notes only lines of the group `req`, which has one input per request line. Not
  enforced: `Note` carries the line as a `usize`, the index of the input in its group. Guard:
  `src/gpdma/tests/noted_tests.rs` `the_noted_reaction_keeps_the_instant_of_a_lines_change` (a note on the highest
  line 125 reaches its `request_changed`) and the noted tests there that drive line 60 through the harness. Exit:
  the DMA handshake without `Note` and `#[on_noted]`, so the model receives no line number to convert.
