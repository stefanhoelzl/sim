# Bus behavior

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`
Read first: [interface nets](interface-nets.md), [external interfaces](external-interfaces.md)

The common behavior of every bus net. Each bus spec in `docs/reference/interfaces/` follows rules B1 to B10 unless
it says otherwise, and describes its semantics as the behavior of its net. Stream nets and state nets differ in the
ways described at the end.

Bus contributions have the shape `BusDrive<S, R> = Start(S) | Reply(R) | Abort` (see
[shared types](interface-nets.md#shared-types)). The deliveries are:
- `request`: what the parties are asked, at the net's request time point;
- `lost`: sent to arbitration losers (I2C, CAN);
- `end`: the resolved transfer;
- `idle`: where the protocol has it.

```text
 starts ──► collect ──► arbitrate ──► request ──► replies ──► deadline ──► end ──► idle
            (B1)       (B2, B4)       (B3)        (B3)                   (B5)
                            │                                               ▲
                            └── Abort (B8): pins cut, truncated end ────────┘
```

## Concepts
- Transfer: one exchange on the bus, from the winning start to `end`.
- Owner: the winner, and the parties whose start is the same transfer as the winner's, until `idle`.
- Time point: a moment at which the net decides; see [interface nets](interface-nets.md#how-it-works).
- Hold point: the time point at which the net checks an observed line that would be released (I2C: SCL).

## How it works
- **B1 Collect.** The net's reaction to its parties' streams records. It may classify a reply by its time stamp (B3) and record,
  move, or clear the stamps of its own time points, but it delivers nothing. Every delivery and every decision that a party can observe is made in
  the trigger of a time point, at a later time point than the contribution, so no party of a bus net (stream nets included) learns of
  a contribution in its own instant. State values that changed in an instant are settled before the next time point
  (SPI: a chip select changed with the start is delivered before `request`).
- **B2 Start and arbitration.** The net collects starts made in the same instant. At the transfer's first decision time
  point (per net) it arbitrates them; only these compete. The result is one winner, chosen from the values (B9), or
  contention. Each loser receives `lost` at its own first bit that differs from the winner's (I2C, CAN: bitwise
  arbitration decides bit by bit). Contention without an order-independent winner gives no `request`: `end` carries
  the net's failure value after its duration, then `idle`, and until then the bus is busy without a transfer in
  flight (B4). Per instant, a party's first start counts and its further starts are sender violations (trace).
  - Withdrawal: an `Abort` after the same party's `Start` in the same instant withdraws that start. It does not
    compete, it leaves no trace, and nothing was delivered yet (B1). The withdrawal does not consume the `Abort`: an
    owner's `Abort` still ends ownership (B8). After its own `Abort` in an instant, a party's further starts in that
    instant are ignored (trace).
  - From the start instant, the net drives the pin view of the transfer as determined by the starts collected so far.
    Net change per instant means that the pin net sees the instant's final pattern.
- **B3 Request and replies.** At its request time point (per net), the net delivers `request` to all parties. Replies
  count when they are emitted after the `request` delivery and before the reply deadline, a later time point (per
  net). A reply emitted in the deadline's own instant is late. Earlier or later replies are ignored, with a violation
  in the trace. No reply gives `Option` or `Sampled` in the resolved value, or a failure variant (per net). A
  deadline at which nothing has to happen needs no timer: the net classifies each reply by its time stamp when it is
  contributed (`now` before the deadline: it counts) and resolves at its next time point (SPI, MDIO, USB, CAN: at
  `end`; a reply that changes the end time re-arms the `end` timer). Only deadlines that are also hold points (I2C,
  B6) have a timer.
- **B4 Ownership and busy bus.** The winner and the parties whose start is the same transfer as the winner's own the
  bus until `idle`. A tie happens in I2C and CAN, and "same transfer" is defined per net, by value, never by timing.
  Ties, owners, and loss detection go by values, never by timing or party order. A start is handled by bus state:
  - Owned, nothing in flight: an owner's start is accepted. A non-owner's start is ignored, with an error in the
    trace.
  - Transfer in flight (from the start instant on): an owner's start is a sender violation (ignored, error in the
    trace). Another party's start is ignored with an error in the trace, unless the net's spec says otherwise (SPI and
    MDIO: the transfer in flight resolves as `Contention`).
  - Busy without a transfer in flight (the contention tail of B2 and the abort tail of B8, each until `idle`; nets
    without `idle` until their `end`): every start is ignored, with an error in the trace.
  - A start into a busy bus that the starter cannot yet see (per net: CAN after the frame's start instant through the
    `sof` instant; I2C after the start instant of another controller's Start step through the instant of its `end`)
    counts as a lost arbitration, not as an error. The starter receives `lost` at the next bit (CAN) or quantum (I2C)
    boundary of the transfer in flight after the start instant, with no error trace. A late start drives no pin
    view. The starter owns nothing and retries at `idle` like any loser.

  Pending senders start in reaction to `idle`; in the same instant they compete. A party attached while the bus is
  busy receives no delivery of the transfer in flight and starts after `idle` like any pending sender.
- **B5 Transfer.** The pin view runs from the start instant (B2). Parts that depend on replies (I2C ACK and read data,
  SPI MISO, MDIO read data, CAN ACK slot) are driven from the instant the reply is collected. At the end time point,
  the net delivers `end` to all parties, then `idle` after the net's gap (where it has `idle`).
- **B6 Hold (I2C).** A net that observes a line (I2C: SCL) checks it at its hold points, the time points at which the
  line would be released. If the line is held there, the net pauses: it cuts the pin pattern and arms nothing until
  the observed net notifies the release. Replies emitted up to that notification count, because a target emits its
  reply and releases the line in one reaction. The transfer continues from the release instant, and its later time
  points shift by the hold.
- **B7 Observed link.** A net that observes a link or role state net (USB, Ethernet) aborts the transfer in flight as
  in B8 when it is notified of a change mid-transfer (per channel in stream nets).
- **B8 Abort.** An `Abort` from an owner truncates the transfer in flight, or releases an owned bus between transfers,
  before or after the request alike.
  - The net cuts the pin patterns in the abort instant. The lines continue at their idle level, and the pin net
    resolves the cut in that instant.
  - The net delivers `end` with the truncated result at the net's abort time point, then `idle`. The abort time point
    is per net: the first sampling point of the transfer after the abort instant; for CAN, after the error flag and
    the delimiter.
  - A sampling point in the abort instant counts as sampled. The truncated result follows from the start, the replies
    collected, and the bits whose sampling point lies at or before the abort instant, whatever the round of the
    `Abort`.
  - The net's timer delivers `end` at the abort time point, as an event of that instant after the instant's timers (a
    receiver's own sampling timer of that instant has already fired). Receivers apply it in that instant. Their
    value outputs commit at the end of the instant, so a bit sampled from the cut part is never visible.
  - Ownership ends with the abort. The bus is then busy without a transfer in flight until `idle` (B4), and a start
    in the instant of the party's own abort falls under that rule (ignored, trace).
  - An `Abort` from a non-owner, or on an idle bus, is ignored without a trace. Models therefore emit it
    unconditionally from their reset and power reactions (see
    [power and reset](../architecture/power-and-reset.md)), and endpoints emit it from their unplug input
    ([guarantee 9](interface-nets.md#guarantees)).
  - Targets need no abort: their collected replies stay counted, and their state drives (for example a held SCL)
    follow their state.
- **B9 Determinism.** No outcome depends on `PartyId` order (wiring order) or on the order in which contributions arrive
  within an instant. Decisions are made at later time points over the collected set. On contention, the net delivers
  no `request`, or it chooses the winner from the contributions' values only.
- **B10 Snapshot.** The collected starts and replies, the transfer in flight (owners, resolved value, hold state), the
  armed timers, and the pin-view runs are net state ([guarantee 6](interface-nets.md#guarantees)).

### Stream nets
Stream nets carry UART characters and Ethernet frames. They have no replies, no arbitration, no ownership, and no
`idle`. Each party's starts form its own channel (full duplex).
- Deliveries happen at the time points the net's spec defines, never in the start instant (B1). UART delivers the
  character at its start-bit middle, where the receiver validates the start bit. Ethernet delivers the frame at its
  end.
- A start before the end of the party's own previous transfer (start plus duration; a start exactly at the end is
  accepted), or in the instant of its own abort, is a sender violation (ignored, error in the trace).
- Withdrawal follows B2, and B7, B8 (by the channel's sender), and B10 apply per channel.

### State nets
State nets carry Pin, Ethernet link, USB roles, and UART flow control. The net model gets a party's changed drive at
the commit of its instant. The net delivers each party its value at once: for Pin and links, the resolved value itself, as net
change per instant. A crossed two-party net delivers each party the other's drive (UART: `cts` is the partner's
`rts`). While no partner is connected, it delivers the interface's declared default (UART: `cts = false`).

## Guarantees
- No outcome depends on party order or on the order of contributions within an instant (B9).
- No party learns of a contribution in the instant it is made (B1).

## Decisions
- A start into a busy bus that the starter cannot see yet counts as a lost arbitration, not an error. Why: the
  starter cannot yet see the busy bus.
- Ties, owners, and loss detection go by values, never by timing or party order. Why: results must not depend on
  wiring order.
- `Abort` from a non-owner is ignored without a trace. Why: models can emit it unconditionally from their reset and
  power reactions.
