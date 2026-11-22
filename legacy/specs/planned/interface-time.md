# Time, pacing, and host input

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-machine`, `sim-iface`
Read first: [external interfaces](external-interfaces.md), [interface nets](interface-nets.md),
[external interfaces as built](../architecture/external-interfaces.md)

How host input, wall-clock pacing, and the simulated protocol deadlines fit together, and what they cannot do. The
firmware side has the problem: its timeouts run on simulated time. With a speed-up, the answer of a wall-clock partner
appears late to the firmware (TCP retransmits, DHCP and ARP give up, USB suspend detection, modem timeouts). Host-side
limits are generous (USB control transfers 5 s, TCP RTO at least 200 ms).

```text
 host (wall clock)                       run loop (simulated time)
 ┌─────────────┐   host input            ┌───────────────────────────────┐
 │ tool, UI,   │ ─────────────────────►  │ synchronization point:        │
 │ bridge      │   picked up, stamped    │   stamp with simulated time,  │
 └─────────────┘   with simulated time   │   insert as event, log it     │
        ▲                                └───────────────┬───────────────┘
        │ output, written at once                        │ pacing: at most `x` times
        └────────────────────────────────────────────────┘ faster than wall time
```

## Concepts
- Pacing: `pacing: Option<SpeedLimit>` per machine. `Some(x)` limits simulated time to at most `x` times faster than
  wall time; `None` runs as fast as possible.
- `SpeedLimit`: a positive, finite float. `1.0` is real time.
- Host input: data that enters from the host at a synchronization point of the run loop.
- Input log: the record of host inputs. Replaying it reproduces the run exactly without the host.

## How it works
- Pacing is per machine. When the simulation is idle, it sleeps instead of jumping ahead beyond the limit. If the
  simulation cannot reach the limit, it runs slower; the achieved factor is available as a statistic. Pacing never
  changes simulation results for a given input log.
- Host input is picked up at synchronization points of the run loop, assigned that simulated time, inserted as an
  event, and written to the input log.
- Attach and detach are host inputs (see [external interfaces](external-interfaces.md#attach-and-detach-while-running)).
- Protocols with their own bus timing (USB start-of-frame every 1 ms) generate it in simulated time inside the
  bridge, never from the wall clock.
- The simulator shows no "live" marker on endpoints and no warnings. Choosing the pacing is the user's
  responsibility.

### Limits of bus nets
- Replies count from the `request` until the protocol's reply deadline in simulated time (see
  [bus behavior](bus-behavior.md), B3). The deadline is:
  - I2C ACK: the ACK bit's SCL rising edge; read data: the first sampling edge;
  - SPI: the first SCK edge;
  - USB: the handshake time;
  - MDIO: the end of the turnaround;
  - CAN: the end of the ACK slot.

  On I2C, replies also count while SCL is held at a hold point. A reply-capable partner must answer by the deadline.
- A host-backed party (a USB/IP device, or an I2C or SPI target backed by real hardware or a remote process) gets host
  input only at synchronization points of the run loop. In practice it cannot wait for the host within a deadline of
  a few bit times. It NAKs (USB: the host retries), stretches (I2C: it holds SCL at the hold point until the host input
  arrives at a synchronization point), or defers (SPI has no stretching: it answers from data prepared before the
  frame, for example the previous host answer). Stream links (UART, Ethernet) and senders (controllers, hosts,
  managers) have no such limit.
- A bridge (I2C mux or buffer, USB hub component) has the real bit time to forward. It receives the front `request` at
  its request time point and starts the transfer on the bus behind it then. The back bus decides at its own time
  points, so the back result is a whole transfer later than the front deadline. The bridge stretches where the
  protocol allows it (I2C: it holds the front SCL at the hold point, the ACK bit, or the first read sampling edge,
  until the back `end`; this is legitimate I2C stretching) or NAKs and answers the host's retry from the result (USB,
  as a high-speed hub's transaction translator does with split transactions).
- Devices that repeat bits electrically (an I2C switch such as a PCA9548 channel, a full-speed USB repeater hub) add no
  stretch or NAK on silicon, but do in the model, because a store-and-forward bridge cannot pass bits it has not been
  delivered. Such a device can be modeled exactly only by wiring its buses as one net.
- Lookahead: a bus contribution reaches other parties no earlier than the net's next protocol time point (at least
  one quantum later; UART: half a bit, the start-bit middle). Pin nets (wires) deliver in the instant, so boards wired
  by pins have zero lookahead. Multi-board setups therefore run in one scheduler, which is one machine.

## Details and edge cases
- Snapshots: nets hold collected contributions, in-flight transfers, and armed timers; record, replay, and restore
  include them ([guarantee 6](interface-nets.md#guarantees)).
- Built for host pins: `Machine::pin_set_at(pin, t, drive)` carries its own absolute time `t`, which must be later
  than `now()` (`PinError::Past` otherwise), so a run split cannot move it. The log is `Machine::host_inputs::<K>()`,
  the `HostInput { time, pin, drive }` records in call order, and applying it to a fresh machine of the same
  description replays the run.
- Built (A-machine-2 S3): `pin_set(pin, drive)` is taken at the next step of a run, and probe requests
  (`host_request`) are logged too. All host calls are entries of `Machine::input_log()` in call order.
  `Machine::replay(&log)` on a machine of the same description (or restored from a snapshot, for the suffix from its
  position) reproduces the run; `host_inputs::<K>()` is the typed view of the pin entries.

## Guarantees
- Replaying the input log reproduces the run exactly without the host.
- Pacing never changes simulation results for a given input log.

## Decisions
- Host input is stamped with simulated time at synchronization points and logged. Why: replay reproduces the run
  without the host.
- Bus protocols generate their own timing in simulated time, never from the wall clock. Why: results must not depend
  on wall time.
- No warnings for wall-clock endpoints. Why: choosing the pacing is the user's responsibility.
- Store-and-forward bridges stretch or NAK, and bit repeaters are not reproduced exactly. Why: a bridge cannot pass
  bits it has not been delivered.
