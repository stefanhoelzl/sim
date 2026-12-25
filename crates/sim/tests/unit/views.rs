//! A model's view (specs/architecture/memory.md, "Coverage of generic code"): one test model whose accesses reach every
//! arm of `sim::memory::read` and `::write`, through the bytes and through each kind of callback.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
use sim::time::Instant;

/// Its bytes: plain at 0, four callback ranges from 4, plain between two at 16 and past the last at 24.
pub(crate) const BYTES: usize = 28;

/// The ranges' indices.
const ECHO: usize = 0;
const OTHER: usize = 1;
const CLEAR: usize = 2;

/// A model of four callback ranges: `ECHO` reads 0xA5 and stores a write at the access; `OTHER`, write only, stores a
/// write at offset 0; `CLEAR` reads its word and clears it, and writes nothing; `REFUSE` refuses a read, and a write
/// after it stored the value at offset 16. `calls` counts the callbacks run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Regs {
    pub(crate) calls: u32,
}

impl MemoryView for Regs {
    const SIZE: u32 = 28;
    const BACKED: u32 = 28;
    const RANGES: &'static [CallbackRange] = &[
        CallbackRange {
            start: 4,
            end: 8,
            read: true,
            write: true,
        },
        CallbackRange {
            start: 8,
            end: 12,
            read: false,
            write: true,
        },
        CallbackRange {
            start: 12,
            end: 16,
            read: true,
            write: true,
        },
        CallbackRange {
            start: 20,
            end: 24,
            read: true,
            write: true,
        },
    ];

    fn read(&mut self, view: &mut View<'_>, range: usize, access: Access) -> Result<u32, BusFault> {
        self.calls += 1;
        match range {
            ECHO => Ok(0xA5),
            CLEAR => {
                let value = view.load(access.offset(), access.width())?;
                view.store(access.offset(), access.width(), 0)?;
                Ok(value)
            }
            _ => Err(BusFault::new()),
        }
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        range: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.calls += 1;
        match range {
            ECHO => view.store(access.offset(), access.width(), value),
            OTHER => view.store(0, Width::W32, value),
            CLEAR => Ok(()),
            _ => {
                view.store(16, Width::W32, value)?;
                Err(BusFault::new())
            }
        }
    }
}

/// The access of `width` at `offset`.
fn access(offset: u32, width: Width) -> Access<'static> {
    Access::new(offset, width, Instant::from_ps(0))
}

/// The bytes 0 to 27, each its offset.
fn counting() -> [u8; BYTES] {
    core::array::from_fn(|k| u8::try_from(k).expect("an offset below 28 fits a byte"))
}

/// A read and a write outside every callback range reach the bytes and run no callback: before the first range, between
/// two, past the last, and in a range whose callback is the other direction's.
#[test]
fn an_access_outside_every_callback_reaches_the_bytes() {
    let mut regs = Regs::default();
    for (offset, read) in [
        (0, 0x0302_0100),
        (16, 0x1312_1110),
        (24, 0x1B1A_1918),
        (8, 0x0B0A_0908),
    ] {
        let mut bytes = counting();
        let mut view = View::of(&mut bytes);
        assert_eq!(
            sim::memory::read(&mut regs, &mut view, access(offset, Width::W32)),
            Ok(read)
        );
        if offset != 8 {
            assert_eq!(
                sim::memory::write(&mut regs, &mut view, access(offset, Width::W16), 0xBEEF),
                Ok(())
            );
            assert_eq!(
                view.load(offset, Width::W32),
                Ok(read & 0xFFFF_0000 | 0xBEEF),
                "{offset}"
            );
        }
    }
    assert_eq!(regs.calls, 0);
}

/// A read callback answers the value and leaves the bytes; one that clears its register changes them.
#[test]
fn a_read_callback_answers_and_may_change_the_bytes() {
    let mut regs = Regs::default();
    let mut bytes = counting();
    let mut view = View::of(&mut bytes);
    assert_eq!(
        sim::memory::read(&mut regs, &mut view, access(4, Width::W32)),
        Ok(0xA5)
    );
    assert_eq!(view.bytes(), counting());
    assert_eq!(
        sim::memory::read(&mut regs, &mut view, access(12, Width::W16)),
        Ok(0x0D0C)
    );
    assert_eq!(view.load(12, Width::W32), Ok(0x0F0E_0000));
    assert_eq!(regs.calls, 2);
}

/// A write callback writes through the view what it takes in: at the access, masked to its width; at another register;
/// or nothing.
#[test]
fn a_write_callback_writes_through_the_view() {
    let mut regs = Regs::default();
    let mut bytes = counting();
    let mut view = View::of(&mut bytes);
    assert_eq!(
        sim::memory::write(&mut regs, &mut view, access(5, Width::W8), 0x1234),
        Ok(())
    );
    assert_eq!(view.load(4, Width::W32), Ok(0x0706_3404));
    assert_eq!(
        sim::memory::write(&mut regs, &mut view, access(8, Width::W32), 0xCAFE_F00D),
        Ok(())
    );
    assert_eq!(view.load(0, Width::W32), Ok(0xCAFE_F00D));
    assert_eq!(view.load(8, Width::W32), Ok(0x0B0A_0908));
    let before: [u8; BYTES] = view.bytes().try_into().expect("the view holds BYTES bytes");
    assert_eq!(
        sim::memory::write(&mut regs, &mut view, access(12, Width::W32), u32::MAX),
        Ok(())
    );
    assert_eq!(view.bytes(), before);
    assert_eq!(regs.calls, 3);
}

/// A callback's fault is the access's; a write callback has written what it wrote before it refused.
#[test]
fn a_callback_s_fault_is_the_access_s() {
    let mut regs = Regs::default();
    let mut bytes = counting();
    let mut view = View::of(&mut bytes);
    assert_eq!(
        sim::memory::read(&mut regs, &mut view, access(20, Width::W32)),
        Err(BusFault::new())
    );
    assert_eq!(
        sim::memory::write(&mut regs, &mut view, access(20, Width::W32), 7),
        Err(BusFault::new())
    );
    assert_eq!(view.load(16, Width::W32), Ok(7));
    assert_eq!(regs.calls, 2);
}

/// An access past the bytes with no callback of its direction is a bus fault, which writes nothing.
#[test]
fn an_access_past_the_bytes_faults() {
    let mut regs = Regs::default();
    let mut bytes = counting();
    let mut view = View::of(&mut bytes);
    let past = access(u32::try_from(BYTES).expect("BYTES fits a u32"), Width::W8);
    assert_eq!(
        sim::memory::read(&mut regs, &mut view, past),
        Err(BusFault::new())
    );
    assert_eq!(
        sim::memory::write(&mut regs, &mut view, past, 1),
        Err(BusFault::new())
    );
    assert_eq!(view.bytes(), counting());
    assert_eq!(regs.calls, 0);
}

/// The view's loads and stores of each width in the bus's byte lanes, and its faults where the bytes end before the
/// value does, a store then writing nothing.
#[test]
fn a_view_loads_and_stores_each_width() {
    let mut bytes = [0; 8];
    let mut view = View::of(&mut bytes);
    view.store(0, Width::W32, 0x4433_2211)
        .expect("a word store at 0 fits the view");
    view.store(4, Width::W16, 0x6655)
        .expect("a halfword store at 4 fits the view");
    view.store(6, Width::W8, 0x77)
        .expect("a byte store at 6 fits the view");
    assert_eq!(view.bytes(), [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0]);
    assert_eq!(
        [Width::W8, Width::W16, Width::W32].map(|w| view.load(4, w)),
        [Ok(0x55), Ok(0x6655), Ok(0x0077_6655)]
    );
    for (offset, width) in [
        (8, Width::W8),
        (7, Width::W16),
        (6, Width::W32),
        (u32::MAX, Width::W8),
    ] {
        assert_eq!(
            view.load(offset, width),
            Err(BusFault::new()),
            "{offset} {width:?}"
        );
        assert_eq!(
            view.store(offset, width, u32::MAX),
            Err(BusFault::new()),
            "{offset} {width:?}"
        );
    }
    assert_eq!(view.bytes()[7], 0);
}
