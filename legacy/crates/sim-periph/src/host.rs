//! What the owner of an [`Instance`](crate::Instance) (the machine, or a test's stand-in) lends it for one handler
//! (mmio.md "Concepts"): the handler's time and the owner's host, as [`Env`], generic over the host type so that
//! every host call inside the instance is static; the owner names its hosts as one family ([`Host`]). Two host
//! traits: a register access gets a [`RegisterHost`] (the order counter, deferral grants and the owner's
//! bookkeeping, no bus: a register access never masters the bus, machine-description.md "Access path"), the handlers
//! that may master the bus (timers, input reactions, catch-ups, the core's calls) a [`BusHost`]. Every handler entry
//! of an instance books itself through its host: [`RegisterHost::touch`] before it, [`RegisterHost::after`] with the
//! handler's [`HandlerEffects`] after one that can have changed the model.

use std::collections::BTreeMap;

use sim_types::{Addr, Instant, Size};

use crate::{Bus, BusError, Covered, EntryReaders, EntrySink, MasterAccess, SlotId};

/// What an owner lends an instance for one handler: the handler's time and the owner's host `R` (a
/// [`RegisterHost`] or a [`BusHost`]).
///
/// Not a model API: a model's action reaches its instant through its `fx: &mut Effects`
/// ([`crate::model::Effects`]).
#[derive(Debug)]
pub struct Env<'a, R> {
    /// The handler's time.
    pub now: Instant,
    /// The owner's state the handler reaches.
    pub host: &'a mut R,
}

/// What the owner books after a handler that can have changed the model.
///
/// Whether the instant has output values for its commit phase (value outputs that changed, stream items) and the
/// key of the model's earliest trigger or timeline-output change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlerEffects {
    /// The instant has output values.
    pub outputs: bool,
    /// The `(time, order)` key of the earliest scheduled trigger or timeline-output change.
    pub timer: Option<(Instant, u64)>,
}

/// The host a register access gets (and the base of [`BusHost`]).
///
/// The machine-wide order counter (equal-time expiries keep their start order), the deferral grants and
/// the owner's bookkeeping of the instance's handlers.
pub trait RegisterHost: EntrySink {
    /// The machine-wide sequence counter of timer starts.
    fn order(&mut self) -> &mut u64;

    /// Grants (`granted[i] = true`) or refuses each range `covered[i]` a deferred writer asks to cover
    /// (machine-description.md "Deferred writers") and puts the writer's dynamic layer in front of the granted bytes
    /// instead of the ones it covered before. A host without dynamic layers refuses every range: the writer stays
    /// exact.
    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        let _ = covered;
        granted.fill(false);
    }

    /// Before a handler of instance `slot` at `now` (a pure read included): the owner notes it.
    fn touch(&mut self, slot: SlotId, now: Instant);

    /// After a handler of instance `slot` that can have changed it (never after a pure read): the owner books
    /// its `effects`.
    fn after(&mut self, slot: SlotId, effects: HandlerEffects);

    /// The reads of the attempt of a register access that answered timed (a latency or a stall), recorded for the
    /// table of its slot ([`sim_types::track::attempt`]): they replace the ones handed before, and the master that
    /// takes the access's completion takes them. A host without held accesses drops them.
    fn attempt_reads(&mut self, reads: &[sim_types::track::Read]) {
        let _ = reads;
    }
}

/// The host of a handler that may master the bus (a timer, an input reaction, a catch-up, a call of the core).
pub trait BusHost: RegisterHost {
    /// The bus seen by the model as bus master.
    fn bus(&mut self) -> &mut dyn Bus;

    /// Whether a deferred writer's catch-up may make a run of its beats in one step
    /// ([`crate::CatchUpRequest::batch`]). A host that does not say so gets every beat made one by one.
    fn batch(&self) -> bool {
        false
    }
}

/// The host family of an owner of instances ([`crate::Instance`]).
///
/// The host it lends a register access (`Register`, without a bus) and the one it lends a handler that may master
/// the bus (`Bus`), each for one loan. The owner's table of instances outlives every loan, so it names the family,
/// not a host.
pub trait Host: 'static {
    /// The host of a register access.
    type Register<'a>: RegisterHost;
    /// The host of a handler that may master the bus.
    type Bus<'a>: BusHost;
}

/// A host without a machine, which a test that drives an instance directly lends it.
///
/// A fake bus ([`MemBus`]), the order counter, and whether a deferred writer gets the ranges it asks to cover. It
/// has no instants and books nothing: its owner reads the instance itself.
#[derive(Debug, Default)]
pub struct StandInHost {
    /// The fake bus.
    pub bus: MemBus,
    /// The order counter.
    pub order: u64,
    /// Every range a deferred writer asks to cover is granted (the fake bus is plain memory nobody else defers
    /// into); otherwise every one is refused.
    pub deferral: bool,
    /// A deferred writer's catch-up may make a run of its beats in one step ([`BusHost::batch`]).
    pub batch: bool,
}

impl RegisterHost for StandInHost {
    fn order(&mut self) -> &mut u64 {
        &mut self.order
    }

    fn defer(&mut self, _: &[Covered], granted: &mut [bool]) {
        granted.fill(self.deferral);
    }

    fn touch(&mut self, _: SlotId, _: Instant) {}

    fn after(&mut self, _: SlotId, _: HandlerEffects) {}
}

impl BusHost for StandInHost {
    fn bus(&mut self) -> &mut dyn Bus {
        &mut self.bus
    }

    fn batch(&self) -> bool {
        self.batch
    }
}

/// A stand-in owner has no engine cache: it ignores the flips.
impl EntrySink for StandInHost {
    fn flip(&mut self, _: &EntryReaders) {}
}

/// A stand-in owner lends the same host for every handler.
impl Host for StandInHost {
    type Register<'a> = Self;
    type Bus<'a> = Self;
}

/// A stand-in host for unit tests that records what an instance books through it: the touches and the effects
/// booked after handlers, with their slot and time.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Booking {
    pub(crate) host: StandInHost,
    pub(crate) touched: Vec<(SlotId, u64)>,
    pub(crate) booked: Vec<(SlotId, HandlerEffects)>,
    /// The cache entries handed over to be flipped, as one union.
    pub(crate) flipped: EntryReaders,
}

#[cfg(test)]
impl Booking {
    /// The loan of a handler at `ps`.
    pub(crate) fn env(&mut self, ps: u64) -> Env<'_, Self> {
        Env {
            now: Instant::from_ps(ps),
            host: self,
        }
    }
}

#[cfg(test)]
impl EntrySink for Booking {
    fn flip(&mut self, entries: &EntryReaders) {
        self.flipped.union_with(entries);
    }
}

#[cfg(test)]
impl RegisterHost for Booking {
    fn order(&mut self) -> &mut u64 {
        self.host.order()
    }

    fn touch(&mut self, slot: SlotId, now: Instant) {
        self.touched.push((slot, now.as_ps()));
    }

    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        self.booked.push((slot, effects));
    }
}

#[cfg(test)]
impl BusHost for Booking {
    fn bus(&mut self) -> &mut dyn Bus {
        self.host.bus()
    }
}

/// A byte-addressed fake bus, the bus of [`StandInHost`] for bus-master (DMA) tests, which run a master without a
/// machine. Unwritten bytes read as 0, every address is mapped on every master port (`bus.on(port)`), and privilege
/// is not checked.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct MemBus {
    bytes: BTreeMap<u32, u8>,
    accesses: Vec<(Instant, Addr, Size, Option<u32>)>,
    ports: Vec<usize>,
}

impl MemBus {
    /// Recorded accesses: `(time, address, size, Some(written value) | None for reads)`.
    #[must_use]
    pub fn accesses(&self) -> &[(Instant, Addr, Size, Option<u32>)] {
        &self.accesses
    }

    /// The index of the master port of each recorded access ([`MemBus::accesses`]), in the same order.
    #[must_use]
    pub fn ports(&self) -> &[usize] {
        &self.ports
    }
}

impl Bus for MemBus {
    fn read(&mut self, port: usize, access: MasterAccess) -> Result<u32, BusError> {
        let MasterAccess {
            addr, size, now, ..
        } = access;
        self.accesses.push((now, addr, size, None));
        self.ports.push(port);
        Ok((0..size.bytes()).fold(0, |v, i| {
            v | u32::from(*self.bytes.get(&addr.wrapping_add(i).get()).unwrap_or(&0)) << (8 * i)
        }))
    }

    fn write(&mut self, port: usize, access: MasterAccess, value: u32) -> Result<(), BusError> {
        let MasterAccess {
            addr, size, now, ..
        } = access;
        self.accesses.push((now, addr, size, Some(value)));
        self.ports.push(port);
        for i in 0..size.bytes() {
            self.bytes.insert(
                addr.wrapping_add(i).get(),
                (value >> (8 * i)).to_le_bytes()[0],
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_in_host_books_nothing_and_decides_deferral_by_its_flag() {
        let mut host = StandInHost::default();
        host.touch(SlotId::new(1), Instant::ZERO);
        let read = sim_types::track::Read {
            table: sim_types::track::Table::Machine,
            cell: 1,
        };
        host.attempt_reads(&[read]);
        host.after(
            SlotId::new(1),
            HandlerEffects {
                outputs: true,
                timer: None,
            },
        );
        let ranges = [Covered::source(0..4)];
        let mut granted = [true];
        host.defer(&ranges, &mut granted);
        assert_eq!(granted, [false], "refused by default");
        host.deferral = true;
        host.defer(&ranges, &mut granted);
        assert_eq!(granted, [true]);
        *host.order() += 2;
        assert_eq!(host.order, 2);
    }

    #[test]
    fn the_fake_bus_keeps_bytes_and_the_port_of_each_access() {
        type Ports = crate::model::PortNumber<0, 2>;
        let port = |n| Ports::try_from(n).unwrap();
        let access = |addr| MasterAccess {
            addr: Addr::new(addr),
            size: Size::Half,
            now: Instant::from_ps(3),
            attrs: crate::access::NeutralAttrs::PRIVILEGED,
        };
        let mut mem = MemBus::default();
        let bus: &mut dyn Bus = &mut mem;
        assert_eq!(bus.on(port(2)).write(access(0x101), 0xABCD), Ok(()));
        assert_eq!(bus.on(port(1)).read(access(0x101)), Ok(0xABCD));
        assert_eq!(bus.on(port(0)).read(access(0x102)), Ok(0xAB));
        let (at, size) = (Instant::from_ps(3), Size::Half);
        assert_eq!(
            mem.accesses(),
            [
                (at, Addr::new(0x101), size, Some(0xABCD)),
                (at, Addr::new(0x101), size, None),
                (at, Addr::new(0x102), size, None)
            ]
        );
        assert_eq!(mem.ports(), [2, 1, 0], "every port reaches the same bytes");
    }

    #[test]
    fn a_booking_host_records_the_touches_of_its_env() {
        let mut host = Booking::default();
        let env = host.env(7);
        env.host.touch(SlotId::new(2), env.now);
        assert_eq!(host.touched, [(SlotId::new(2), 7)]);
        *host.order() += 1;
        assert_eq!(host.host.order, 1, "the stand-in host's counter");
    }
}
