# Transfers

Planned: published to `docs/reference/model/` by phase 5 of the planned design `A-reactive-state`. The
publishing phase rewrites the links that leave `docs/reference/model/` to their published location and drops this
line.

A model never accesses memory or the bus itself. A master that moves data on its own describes its transfers, and
the framework runs them on the master's ports and reports their progress back. Such masters are the General
Purpose Direct Memory Access controller (GPDMA), the Low-Power Direct Memory Access (LPDMA) controller, the DMA2D
graphics accelerator, the internal DMA of the SDMMC1 card interface, and a cache refill. The core and the debugger
use the same mechanism for their own sequences. This page is for authors of master models: it covers
`TransferMaster`, `Transfer`, `Beat`, `Access`, `Link`, `Progress`, errors, the DMA handshake, a peripheral's own
RAM, and executing masters.

## Before you start
- [Model](model.md): cells, views, actions, and `fx: &mut Effects`.
- [Ports](ports.md): value outputs, streams, `PortIndex`, and connectors.
- [Memory access](memory-access.md): the memory system, latency, and the path an access takes.
- [Testing](testing.md): the per-beat reference configuration (`.per_beat()`).

## How a transfer runs
A transfer master offers, per index (a GPDMA channel), the transfer that index runs now. The framework runs it beat
by beat, or in bulk where the result is the same, and calls the master's `progress` action at defined points so
that its cells show what ran. After a transfer's last beat, its link decides what follows:

```text
 transfer(i) = Some(t) ──► Transfer t: beats ──► t.link() ──┬── None ────► end: Done
                              ▲                             │
                              │                             └── Some(l) ──► Link l: reads
                              │                                               │
                              └──────────────── l.next(words) ◄───────────────┘
```

`transfer(i)` is a memoized view of the master's cells. `Transfer t` runs its beats; `t.link()` is `None` at the
chain's end, or a `Link l` whose reads load the next linked-list item, one grant each; `l.next(words)` forms the
next transfer from the loaded words, without a model call. A GPDMA block (RM0456) is a `Transfer`.

## `TransferMaster`
Everything about a master's transfers is in one implementation; the `#[model]` macro sees it:

```rust
pub trait TransferMaster<M: MemorySystem>: MasterPorts {  // Self::Port: the master ports; GPDMA: GpdmaPort
    type Index: PortIndex;                  // GPDMA: Channel
    type Error: Clone;                      // what stops a transfer; GPDMA: Dtef, Ulef
    type Transfer: Transfer<M, Self::Error>;
    type ArbiterState: Clone + Default;     // kept by the framework, in the snapshot
    /// Words of read-only beats the framework buffers between `progress` calls; 0 without such beats.
    const READ_BUFFER_SIZE: usize;

    /// View, an output: the transfer this index runs now; `None` = idle.
    fn transfer(&self, i: Self::Index) -> Option<Self::Transfer>;
    /// Action: bring the cells up to date with what ran since the last call.
    fn progress(&mut self, fx: &mut Effects, i: Self::Index, p: Progress<'_, Self::Error, Self::Transfer>);
    /// View: which pending index gets the next grant of a port.
    fn arbitrate(&self, port: Self::Port, pending: &Pending<Self::Index>, state: &Self::ArbiterState)
        -> (Self::Index, Self::ArbiterState)
    {
        /* default: the lowest pending index, the state unchanged */
    }
}
```

- `transfer` is an output and memoized. A changed value is a basis change: the framework brings the running
  transfer up to the current instant, then continues with the changed one.
- The master's ports are those of its `MasterPorts` implementation, an enum or a `PortNumber`, as for every master
  ([memory access](memory-access.md#interconnects)); `TransferMaster` has no `Port` of its own. A master with one
  index or one port uses `()` for it, as PKA below. The machine description places each port on an interconnect
  (`gpdma.port(GpdmaPort::P0)`).
- `Error` is the master's own error type. Its beats and links map a refused access to it with `on_error`
  ([`Access`, `Pace`, and `OnError`](#access-pace-and-onerror)), and `progress` receives it in
  `Outcome::Stopped(e)`.
- `arbitrate` grants one beat at a time (a burst is one beat of several accesses) and each list word separately.
  Without an implementation, the lowest pending index wins. The framework keeps the arbiter state.
- The framework creates the read buffer of `READ_BUFFER_SIZE` words once, at build; no transfer allocates.

## `Transfer`
```rust
pub trait Transfer<M: MemorySystem, E>: Clone + PartialEq {   // E: the master's `TransferMaster::Error`
    type Beat: Beat<M, E>;
    type Link: Link<M, E, Transfer = Self>;
    fn beats(&self, from: u64) -> impl ExactSizeIterator<Item = Self::Beat>;
    fn buffered(&self) -> u32;              // beats read ahead: FIFO size / beat size
    fn link(&self) -> Option<Self::Link>;   // None: the chain ends after this transfer
}
```

A transfer description holds no allocation: fixed arrays and ranges only.

## `Beat` and its slots
A beat is the smallest self-contained unit of a transfer: for GPDMA, the least common multiple of the source and
destination widths; for DMA2D, the foreground and background reads and one write. Its read and write slots are
arrays of accesses:

```rust
pub trait Beat<M: MemorySystem, E> {
    type Reads: Slots<M>;
    type Writes: Slots<M>;
    fn reads(&self) -> Self::Reads;
    fn writes(&self) -> Option<Self::Writes>;           // None: the master keeps the words
    fn data(&self, results: &<Self::Reads as Slots<M>>::Results) -> <Self::Writes as Slots<M>>::Data;
    fn on_error(&self, slot: usize, e: &M::Error) -> OnError<E>;   // a refused access: stop or continue
    fn report_progress(&self) -> bool { false }         // true: call `progress` after this beat
}
```

The framework implements `Slots<M>` for two array types of any length `N`: `[Access<M>; N]`, whose results are
`[u32; N]`, for a fixed count, and `[Option<Access<M>>; N]`, whose results are `[Option<u32>; N]`, for a count that
depends on the mode. For both, the data is `[u32; N]`: `data` returns one word per write slot, ignored for empty
slots. Per beat, the framework issues reads while fewer than `buffered()` beats wait, passes the results to `data`,
and issues each write when its pace allows it.

## `Access`, `Pace`, and `OnError`
`Access<M>` is one access of a beat or a link. It's the same type for every master and carries no error:

```rust
Access::new(addr, size, attrs, port)        // port: a value of the master's `Port` (SAP, DAP)
Access::word(addr, attrs, port)
    .latency(Latency::edges(&clock, 1))     // the master's own part; the path adds its own
    .waits_for(Pace::Request(line))         // Pace::Free | Pace::Request(line) | Pace::Trigger(line)
```

The framework derives the byte lanes from address and size. `Pace::Free` issues the access as soon as its port
grants it, `Pace::Request(line)` waits for the request on that handshake ([The DMA handshake](#the-dma-handshake)),
and `Pace::Trigger(line)` for a trigger.

When the path refuses an access with the memory system's error `e`, the framework asks the beat or link that issued it:
`on_error(slot, &e)` returns an `OnError<E>`, with `E` the master's `TransferMaster::Error`. `slot` numbers the
accesses of the beat or link: the reads from 0, then the writes after them. `OnError::Stop(error)` ends the chain
with `Outcome::Stopped(error)` at the first refused access; `OnError::Continue` keeps going.

## `Link`: linked lists
```rust
pub trait Link<M: MemorySystem, E> {
    type Transfer;
    type Reads: Slots<M>;                                // GPDMA: [Option<Access<M>>; 8]; None = not loaded
    fn reads(&self) -> Self::Reads;
    fn next(&self, words: &<Self::Reads as Slots<M>>::Results) -> Self::Transfer;
    fn on_error(&self, slot: usize, e: &M::Error) -> OnError<E>;   // GPDMA: Stop(Ulef)
}
```

GPDMA has 8 slots, one per update bit of `CxLLR`. Each read is its own grant on the list port, so the arbitration
runs between list words as on the chip. The item format stays in the model.

## `Progress`, and when the framework calls it
`Progress<'_, E, T>` tells `progress` what ran since the last call:

| Field | Meaning |
|---|---|
| `beats` | beats completed since the last call |
| `transfers` | transfers completed since the last call |
| `list_words` | the words of the last link, as the register file must hold them |
| `read_words` | `&[u32]`: the words that beats without writes read since the last call, in beat order |
| `outcome` | `Outcome::Running`, `Outcome::Done`, or `Outcome::Stopped(E)` |

The framework calls `progress`:
1. at the start of each transfer, with 0 beats and, for a transfer a link formed, that link's words in
   `list_words`; the tracking records the cells the call writes, the continuous cells (for GPDMA, the block
   number of data bytes `BNDT`, the source address `SAR`, and the destination address `DAR`);
2. before a read of any cell that `progress` has written since the transfer started: this call runs before the
   access it serves, ahead of the order of actions in the instant, and covers only what ran before that instant;
3. after a beat whose `report_progress()` is true;
4. at the end of each transfer;
5. at a basis change;
6. before a snapshot;
7. when the read buffer holds `READ_BUFFER_SIZE` words.

After each call the framework forms the description again from the cells, with beats counted from 0. The contract:
`progress` writes the continuous cells unconditionally, also for 0 beats, and changes flags only in calls at these
seven points, so that catching up in steps gives the same cells as catching up at once. The
bulk-against-per-beat oracle tests show a violation as a difference: the per-beat reference calls `progress` after
every beat. A model that needs every read word appends them to its own cells; the snapshot holds no buffer of read
words, because a snapshot calls `progress` first.

## Errors
- A stopping refusal ends the chain with `Stopped(e)` at the first refused access: the transfer error flag `DTEF` for
  a beat, the update link error flag `ULEF` for a list word. For `ULEF`, `list_words` holds the words loaded before the
  error, so the register file is partly updated, as on the chip (RM0456 r7 §17.4.17).
- A silent refusal (GTZC: reads 0, writes ignored) isn't an error of the transfer.
- An invalid setting is checked in the action that enables the channel: GPDMA's write of `EN` sets the user setting
  error flag `USEF` and forms no transfer.
- A value a later flag needs, such as the block size for the half mark, is a cell the model sets at enable.

## The DMA handshake
A DMA request is a connector pair ([Ports](ports.md#the-dma-handshake)): the peripheral has a `Requester<R>` (in: a
sampled stream of `Ack`, out: its request `R`), and the DMA has a `Handshake<R>` (in: the sampled request, out: a
stream of `Ack`). One `.to` joins both directions. An access with `waits_for(Pace::Request(line))` waits on that
handshake; when it completes, the framework appends an `Ack` to the handshake's stream, with `last` set on the final
access of the chain, at the exact instant, also in bulk.

The framework delivers to the DMA a pair: the request value and the number of acknowledges the requester had
sampled when it produced the pair. A requester's sampling of an acknowledge changes the pair, so the DMA samples it
again even where the request stays asserted. Such an access starts only when the delivered pair has the request
asserted and a count equal to the number of acknowledges appended on the line so far, so a request that stays
asserted is served once per acknowledge it sampled, no request is served twice, and model code holds no count. A
requester whose clock is stopped isn't served again until it samples ([ports](ports.md#the-dma-handshake)). A
peripheral that sees each service through the access itself, such as the USART through its `TDR` write, needs no
`#[on]` for the acknowledges.

```rust
usart1.dma_tx().to(gpdma.req(USART1_TX));           // request and acknowledge in one call
```

## Example: GPDMA from SRAM to USART1 `TDR`
Channel 3 moves bytes from a buffer in static RAM (SRAM) to the transmit data register (`TDR`) of the universal
synchronous and asynchronous receiver-transmitter USART1, through a circular linked list of two items:

```rust
struct Model {
    pub hclk: Polled<Clock>,
    block_bytes: Each<Channel, State<u16>>,             // BNDT at enable: one cell per channel
    // generated from the SVD: self.cxcr[c].en, self.cxbr1[c].bndt, self.cxsr[c].tcf, ...
}

impl MasterPorts for Model {
    type Port = GpdmaPort;                              // #[derive(PortIndex)] enum GpdmaPort { P0, P1 }
}

impl TransferMaster<Armv8mAhb5> for Model {
    type Index = Channel;
    type Transfer = GpdmaTransfer;
    type Error = GpdmaError;
    type ArbiterState = RoundRobin<Channel>;
    const READ_BUFFER_SIZE: usize = 0;                  // every GPDMA beat writes

    fn transfer(&self, c: Channel) -> Option<GpdmaTransfer> {
        (*self.cxcr[c].en).then(|| GpdmaTransfer::from_registers(self.registers(c), *self.block_bytes[c], *self.hclk))
    }

    fn progress(&mut self, fx: &mut Effects, c: Channel, p: Progress<'_, GpdmaError, GpdmaTransfer>) {
        if let Some(words) = p.list_words {
            self.load_registers(c, &words);                  // the register file after the loaded item
            *self.block_bytes[c] = *self.cxbr1[c].bndt;
        }
        let bytes = p.beats as u32 * self.width(c).bytes();
        let (before, half) = (*self.cxbr1[c].bndt, *self.block_bytes[c] / 2);
        *self.cxbr1[c].bndt = before - bytes as u16;         // continuous cells: always written
        if *self.cxtr1[c].sinc { *self.cxsar[c].sa += bytes; }
        if *self.cxtr1[c].dinc { *self.cxdar[c].da += bytes; }
        if p.transfers > 0 { *self.cxsr[c].tcf = true; }
        if before > half && *self.cxbr1[c].bndt <= half {    // only the call that crosses the half
            *self.cxsr[c].htf = true;
        }
        match p.outcome {
            Outcome::Running => {}
            Outcome::Done => *self.cxcr[c].en = false,
            Outcome::Stopped(GpdmaError::Dtef) => { *self.cxsr[c].dtef = true; *self.cxcr[c].en = false; }
            Outcome::Stopped(GpdmaError::Ulef) => { *self.cxsr[c].ulef = true; *self.cxcr[c].en = false; }
        }
    }
}

impl Beat<Armv8mAhb5, GpdmaError> for GpdmaBeat {
    type Reads = [Access<Armv8mAhb5>; 1];
    type Writes = [Access<Armv8mAhb5>; 1];
    fn reads(&self) -> [Access<Armv8mAhb5>; 1] {
        [self.source_access().waits_for(Pace::Free)]
    }
    fn writes(&self) -> Option<[Access<Armv8mAhb5>; 1]> {
        let pace = self.b.regs.request.map_or(Pace::Free, Pace::Request);
        Some([self.destination_access().waits_for(pace)])
    }
    fn data(&self, results: &[u32; 1]) -> [u32; 1] { [results[0]] }
    fn on_error(&self, _slot: usize, _e: &BusError) -> OnError<GpdmaError> {
        OnError::Stop(GpdmaError::Dtef)                  // any refused beat access: DTEF
    }
    fn report_progress(&self) -> bool { self.left_after() == u64::from(self.b.block) / 2 }   // HTF
}

impl Link<Armv8mAhb5, GpdmaError> for GpdmaLink {
    // reads: one per update bit of CxLLR; next: the transfer from the loaded words
    fn on_error(&self, _slot: usize, _e: &BusError) -> OnError<GpdmaError> {
        OnError::Stop(GpdmaError::Ulef)                  // any refused list word: ULEF
    }
}
```

`BusError` stands for `<Armv8mAhb5 as MemorySystem>::Error`.

What happens, for block 1 of 10 bytes from buffer A, linking to item 2 (10 bytes from buffer B, linking back to
item 1):

| Instant | Event | What runs |
|---|---|---|
| t0 | firmware writes `EN = 1` | `enable` keeps `BNDT` in `block_bytes`; `transfer(3)` is `Some(block 1)`; `progress` with 0 beats |
| t0 on | reads | the reads from buffer A run ahead, `Pace::Free`, up to `buffered()` = 8 beats |
| t1 | USART1's request rises (`TXE`, `DMAT`) | GPDMA samples it at an HCLK edge; beat 0's write lands on `TDR`: USART's `push` action; the framework appends an `Ack` |
| t1 on | each frame end | `TXE` rises, the request rises, the next write lands; no model call for GPDMA per beat |
| t2 | beat 4 completes (5 bytes left) | `report_progress()` is true: `progress(beats: 5)` sets the half transfer flag (HTF); `irq` rises with HTIE |
| t3 | beat 9 completes | end of the transfer: `progress(beats: 5, transfers: 1)` sets the transfer complete flag (`TCF`) |
| t3 on | link | the reads of item 2's words, one grant each on the list port; `next(words)` is block 2 |
| t4 | block 2 starts | `progress(beats: 0, list_words: item 2)`: `load_registers`, `BNDT` = 10, `SAR` = B |
| t5 | firmware reads `BNDT` in block 2 | `progress` runs first, then the read sees the exact `BNDT`; `transfer(3)` is formed again from the cells |

The chain never ends: block 2 links back to item 1, so the `Ack` with `last` never comes. If item 2's second word
is refused at t3, the outcome is `Stopped(Ulef)` with `list_words = [Some(w0), None, ..]`: `load_registers`
applies the first word, and the model sets `ULEF` and clears `EN`.

## A peripheral's own RAM
A peripheral's RAM, such as the message RAM of the controller area network interface FDCAN1, the
public key accelerator (PKA) RAM, the `OTG_FS` FIFO windows of the USB interface, or the DMA2D color lookup table, is a
plain memory component (`Memory::new(bytes)`) placed in its window; the CPU and DMA access it as memory. The model
never reads or writes memory directly. It uses its RAM only through its own transfers, on its own master port,
through an internal `Bus` that reaches only that RAM. Its availability on the bus side is a
`MemoryAccessMiddleware` in front of the RAM ([Memory access](memory-access.md)); its own port reaches the RAM
without it.

A transfer without writes hands the words it read to `progress` in `read_words`, the words since the last call;
`list_words` stays separate, because it forms the next transfer without a model call. PKA loads its operands this
way and appends the words to its own cell:

```rust
struct Model {
    operands: State<OperandWords>,          // a fixed array and a count: the words loaded so far
    done: Stamp,                            // the end of the computation
}

impl Beat<Armv8mAhb5, PkaError> for PkaBeat {
    type Reads = [Option<Access<Armv8mAhb5>>; 1];    // Load: one read; Store: none
    type Writes = [Option<Access<Armv8mAhb5>>; 1];   // Load: none; Store: one
    // reads, writes, data: per variant
    fn on_error(&self, _slot: usize, _e: &BusError) -> OnError<PkaError> {
        OnError::Stop(PkaError::Ram)                 // a refused RAM word stops the load or the store
    }
}

fn progress(&mut self, fx: &mut Effects, _i: (), p: Progress<'_, PkaError, PkaTransfer>) {
    self.operands.extend(p.read_words);     // empty outside the load
    match (&*self.phase, p.outcome) {
        (Phase::Loading, Outcome::Done) => {
            *self.phase = Phase::Computing;
            self.done.record_after(self.duration(*self.cr.mode));
        }
        (Phase::Storing { .. }, Outcome::Done) => {
            *self.phase = Phase::Idle;
            *self.sr.busy = false;
            *self.sr.procendf = true;
        }
        (_, Outcome::Stopped(e)) => self.fail(fx, e),
        _ => {}
    }
}
```

PKA sets `READ_BUFFER_SIZE` to a buffer of its choice; the framework calls `progress` whenever the buffer is full,
so a load of hundreds of operand words needs no buffer of that size. The `START` write sets `BUSY` and the phase
`Loading`, so `transfer` forms the load; while `BUSY`, the RAM's middleware answers reads with 0 and ignores writes. A
timeline trigger at `done` computes the result from `operands` and sets the phase `Storing`, so `transfer` forms the
store. Erasing an SRAM (the RAM configuration controller RAMCFG, the tamper and backup registers TAMP) is the same:
a transfer of the erase value on the owner's port, with a middleware that stalls the SRAM's accesses until it ends.

## Executing masters: the core and the debugger
The core's and the debugger's instruction-driven accesses come from the executor (JIT or interpreter) through the
framework's tables, not from model code. Their own sequences are transfers:

- **Exception entry**: the core implements `TransferMaster` with its ports C-AHB and S-AHB. Stacking is a transfer
  of 8 word writes on S-AHB, with the data from the description and the attributes of the interrupted mode; the
  vector fetch is 1 read on C-AHB, its own access kind, with the word in `read_words`. Both run in parallel, one
  transfer per port; entry completes when both have ended. MSTKERR and VECTTBL come from `on_error` and `Stopped`.
  The core hands each sequence's transfers to the framework in the call that forms them; where every access answers
  in that instant, the framework runs them there and the core goes on in the same call. A transfer that waits holds
  the core, and its end gives the core its `progress`.
- **Lazy floating-point state preservation** is a transfer that the first floating-point instruction starts.
- **Unstacking** is a read transfer whose `read_words` restore the registers.
- **The debugger** has one port, D-AHB. Each host request (GDB, or the Debug Access Port (DAP) of a probe) is a
  transfer with the debugger's attributes, such as its authentication and `S_SDE`; the response comes in
  `read_words`, and an error sets `STICKYERR` through the outcome.

The framework owns two rules for every master: a master executes on a `Polled<Clock>` input, so while its clock is
gated nothing runs and it resumes at the next edge; and a reset of a master drops its running transfers and held
accesses, which never complete and never act.
