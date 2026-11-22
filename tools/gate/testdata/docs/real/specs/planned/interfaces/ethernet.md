# Ethernet and MDIO interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [interface nets](../interface-nets.md), [bus behavior](../bus-behavior.md)

The Ethernet interface is a link between two parties: MAC and PHY components such as an SPI Ethernet controller,
a TAP bridge, switches, simulated network devices, test partners, and observers. The MDIO (management data
input/output) bus is the management bus between a station manager (a MAC) and PHYs. The U585 has no MAC;
Ethernet on U585 boards comes from external chips. This page is the contract for model authors who write an
Ethernet or MDIO party. No crate implements these nets yet; this page defines their behavior.

## Before you start
- [Bus behavior](../bus-behavior.md): the common bus behavior (B1 to B10), the state nets, and the stream nets that the rules below refer to.
- [Interface nets](../interface-nets.md#instants-and-time-points): the `Net` trait and the time points.
- [Pin interface](../../../docs/reference/interfaces/pin.md): the MDC and MDIO pin nets.

## Types
Ethernet has two nets with two parties (`MAX_PARTIES` = 2): the **frame net** (`EthernetNet`), a stream bus net
(full duplex, delivering at the frame's end), and the **link net** (`EthernetLinkNet`), a state net. MDIO has one
net, the **MDIO net** (`MdioNet`), a bus net that follows the common bus behavior, with any number of parties
(`MAX_PARTIES` = any).
```rust
pub enum Speed { M10, M100, G1 }
pub struct Abilities { pub speeds: SpeedSet, pub full_duplex: bool, pub autoneg: bool }
pub enum Link { Down, Up { speed: Speed, full_duplex: bool } }

pub struct Frame {
    pub data: Payload,      // destination MAC .. payload (no preamble, no FCS bytes); framework Payload
    pub fcs_ok: bool,       // false: corrupted (injected) or truncated (Abort); the receiver counts/drops per its configuration
}

pub type EthernetDrive = BusDrive<Frame, core::convert::Infallible>;   // EthernetNet::Contribution
pub struct EthernetNet { /* observed link net (bit time), per channel: frame in flight */ }
                            // Delivery = Frame (one kind: the `end` input)
pub struct EthernetLinkNet; // state net: Contribution = Abilities (`offer`), Delivery = Link (to both)

#[interface(nets = (EthernetNet, EthernetLinkNet))]
pub struct Ethernet {
    #[out(Event)] drive: EthernetDrive,         // Start(Frame): frame starts now; Abort: sender reset mid-frame
    #[in(Event)]  end:   Frame,                 // the partner's frame at its end
    #[out(State)] offer: Abilities,   // this side's abilities (unpowered / no driver: offers nothing)
    #[in(State)]  link:  Link,        // resolved over both offers (auto-negotiation result)
}

pub enum MdioOp {
    Read    { phy: u8, reg: u8 },                       // Clause 22
    Write   { phy: u8, reg: u8, data: u16 },
    Address { port: u8, dev: u8, addr: u16 },           // Clause 45
    Read45  { port: u8, dev: u8, post_increment: bool },
    Write45 { port: u8, dev: u8, data: u16 },
}
pub struct MdioFrame { pub op: MdioOp, pub preamble: bool, pub bit_time: BitTime }   // exact MDC period; carried by `BusDrive::Start`
pub enum MdioResolved {
    Frame   { op: MdioOp, data: Sampled<u16> },   // read data; undriven (writes, no PHY replied): the net's idle 0xFFFF
    Aborted { op: MdioOp },                       // the manager aborted: PHYs discard the frame
    Contention,                                   // several starts in one instant, or a start during a frame
}

pub type MdioDrive = BusDrive<MdioFrame, u16>;                  // MdioNet::Contribution (reply: read data)
pub enum MdioDelivery { Request(MdioFrame), End(MdioResolved) } // MdioNet::Delivery
pub struct MdioNet { /* idle data level (default 0xFFFF), collected starts, frame in flight (time points,
                        replies), pin-view runs */ }

#[interface(net = MdioNet)]
pub struct Mdio {
    #[out(Event)] drive:   MdioDrive,     // manager: Start(MdioFrame) | Abort; PHY: Reply(u16)
    #[in(Event)]  request: MdioFrame,     // the manager's frame after its register address bits (PHYs reply to reads)
    #[in(Event)]  end:     MdioResolved,  // the resolved frame at its end
}
```

## Time points
- **Ethernet frame**, per channel, starting in the instant of its `Start` (t0): `end` goes to the partner at
  t0 + duration (rule 1). After an abort, the truncated frame follows one bit time later (rule 3).
- **MDIO frame**, starting in the instant of its `Start` (t0), with bits at `bit_time`. Bit k occupies
  [t0 + k × `bit_time`, t0 + (k + 1) × `bit_time`). MDC (the management clock) is low in the first half of the
  bit and high in the second. The receiver samples MDIO at the MDC rising edge t0 + (k + 1/2) × `bit_time`, the
  sampling edge.

```text
 t0
 ├─ preamble (32) ─┼─ ST, OP, addresses (14) ─┼─ TA (2) ─┼─ data (16) ─┤     (sizes in bits)
                                              │          │             │
                                              │          │             └ `end` (t0 + 64 bits)
                                              │          └ reply deadline (t0 + 48 bits)
                                              └ `request` (t0 + 46 bits)
 Without `preamble`, the frame starts at ST: `request` at 14 bits, `end` at 32 bits.
```

- **Request** at the end of the preamble, ST, OP, and the two address fields (14 bits): t0 + 46 bits, or 14 bits
  without preamble. The net decides over the starts collected in t0 (contention) and delivers `request`.
- **Reply deadline** at the end of the turnaround, 2 bits later. Read-data replies count until then. There is no
  timer: the net classifies replies by their time stamp (common bus behavior B3) and resolves them at `end`.
- **End** at the frame end: 64 bits, or 32 without preamble.
- **Abort**: `Aborted` at the next MDC rising edge after the abort instant (rule 5).

## Rules
1. Ethernet carries MAC frames between 2 parties, full duplex (each side's frames are its own channel). The
   frame net delivers a frame to the partner, not to the sender, at the frame's end (`end`). The duration is
   (preamble + frame + FCS) × the bit time of the resolved link (an exact `BitTime` from `Speed`; the frame net
   observes the link net with notification). There is no reply and no back-pressure. A start before the end of
   the sender's own frame in flight is a sender violation (stream nets). With the link `Down` the net drops a
   frame, with a trace.
2. The link net resolves both `offer`s: the highest common speed, and full duplex if both offer it. The link is
   `Down` without a partner or a common mode. It delivers the `Link` to both parties alike (state nets).
   Plug and unplug are partner attach and detach: an unplugging endpoint aborts its frame in flight and withdraws
   its `offer` in that instant, and the link change aborts the other direction (rule 3). Link flapping is error
   injection.
3. Abort (common bus behavior B8, per channel): a sender that is reset or powered off mid-frame emits `Abort`.
   The net cuts the frame in the abort instant, and the partner receives the frame bytes sent before the abort
   (from the elapsed time) with `fcs_ok: false` one bit time after the abort, as a runt or FCS error on silicon.
   A link change mid-frame aborts the frame too, in each direction (the net observes the link and is notified in
   the instant of the change, B7). An `Abort` in the start's own instant withdraws the frame (B2).
4. The following are party behavior, not interface: inter-frame gap and frame spacing, minimum and maximum size,
   padding, receive filtering and drops, PAUSE frames, and VLAN handling.
5. MDIO has one manager and several PHYs on a bus. The MDIO net delivers `request` and `end` to all parties.
   - The PHYs get the frame after the register address bits (`request`) and filter addresses. Read data counts
     until the end of the turnaround (B3).
   - No reply gives `data.driven: None`, and the manager reads the idle level (0xFFFF by default). Several
     replies give the AND and an error in the trace.
   - The duration is 64 bits (32 with preamble suppression) × `bit_time`. There is no `idle`: the bus is free
     right after `end`.
   - There is no arbitration (one manager). Several starts in one instant are contention, decided at the request
     time point (B2): no `request`, `end` with `Contention` after the longest duration, and an error in the trace.
     Until then further starts are ignored with a trace (B4). A start by another party in a later instant during a
     frame corrupts it: the frame in flight resolves as `Contention` at its end, as in SPI.
   - Abort (B8): a manager reset mid-frame gives `Aborted` at the next MDC rising edge after the abort instant. A
     rising edge in the abort instant counts as sampled. `end` is an event of that instant after its timers, and
     the parties apply it in that instant. An `Abort` in the start's own instant withdraws the frame.
6. Pin view: none for the Ethernet media. The MDIO net drives MDC and MDIO as full bits in `PinPattern`s from the
   start instant, with read data from the instant the reply is collected. See [Pin interface](../../../docs/reference/interfaces/pin.md) for "Pin
   view".
7. A PHY component's registers (BMCR, BMSR, ANAR, and others) and their coupling to `offer` and `link` are PHY
   behavior.
8. Partners can inject errors: `fcs_ok: false`, dropped frames, link flapping, and missing or wrong MDIO
   replies.

## Example
The sketch shows the shape of a MAC-side party and a PHY; it is not compiled.
```rust,ignore
// SPI Ethernet controller (for example a W5500) towards the network
self.eth_drive.emit(BusDrive::Start(Frame { data: self.take_tx_buffer(), fcs_ok: true }));
#[on(self.eth_end)] fn eth_end(&mut self, req: &InputRequest<Frame>) {
    let f = req.value(); if f.fcs_ok && self.accepts(f) { self.store_rx(f) }
}
#[on(self.eth_link)] fn eth_link(&mut self, _req: &InputRequest<()>) { /* PHYCFGR link/speed/duplex bits */ }
// PHY component on MDIO
#[on(self.mdio_request)] fn mdio_request(&mut self, req: &InputRequest<MdioFrame>) {
    let f = req.value();
    if let MdioOp::Read { phy, reg } = f.op { if phy == self.addr { self.mdio_drive.emit(BusDrive::Reply(self.reg(reg))) } }
}
```

## Limits
The interface has no half-duplex collisions (CSMA/CD), no physical layer signaling (no media pin view), no
Energy Efficient Ethernet, no PTP timestamps (a MAC that has them adds them), and no bit-banged MDIO driving a
PHY model (an adapter on pin nets).

## Next steps
- [Pin interface](../../../docs/reference/interfaces/pin.md): the MDC and MDIO pin nets.
- [SPI interface](spi.md): the bus of an SPI Ethernet controller.
- [Interface reference](README.md): the other interfaces.
