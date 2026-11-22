//! The bulk copy of a bus master (`Bus::copy`, dma-batch.md "Memory side", "Interaction with code-write
//! detection") on the machine: the firmware of `copier_code` calls 16 functions in turn at a destination whose page
//! already holds translated code, while a model copies the 16 new functions there in one step.

use sim_machine::{EngineConfig, Handle, Interest, Tap};

use crate::support::*;

use bulk::Bulk;

/// The model's window (the copier's registers) and the time from the start to the copy.
const WINDOW: u32 = 0x4000_2000;
const DELAY_PS: u64 = 20_000_000;
/// The destination of the firmware's functions, as an offset in SRAM, and the log of their results.
const CODE: u32 = 0xC000;
const LOG: u32 = 0xA000;

/// Copies the words at `SRC` to `DST` in one step (`Bus::copy`) `DELAY_PS` after the length is written, and word
/// by word if the bus refuses.
#[sim_regs_macro::model(regs = crate::models::copier_regs, unmapped = Fault)]
mod bulk {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        Bus, FieldWrite, MasterAccess, SimDuration, Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::DELAY_PS;

    /// The bulk copier's description.
    pub struct Bulk {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// Whether the bus made the copy (`None`: not yet tried).
        made: State<Option<bool>>,
        go: Stamp,
    }

    impl Model {
        #[on(Step::events(&self.go))]
        fn go(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            let now = fx.instant();
            let (src, dst, len) = (*self.src.v, *self.dst.v, *self.len.v);
            let made = bus
                .on(())
                .copy(Addr::new(src), Addr::new(dst), 4 * len, now);
            *self.made = Some(made);
            if !made {
                for i in 0..len {
                    let at = |addr: u32| MasterAccess {
                        addr: Addr::new(addr + 4 * i),
                        size: Size::Word,
                        now,
                        attrs: NeutralAttrs::PRIVILEGED,
                    };
                    let word = bus.on(()).read(at(src)).unwrap_or(0xDEAD);
                    bus.on(()).write(at(dst), word).unwrap_or(());
                }
            }
        }

        /// Starts the copy of the written number of words.
        #[write(LEN.V)]
        fn len_written(&mut self, req: FieldWrite<BulkLen, u32>) {
            *self.len.v = req.written();
            self.go.record_after(SimDuration::from_ps(DELAY_PS));
        }
    }

    impl Model {
        /// Whether the bus made the copy (`None`: not yet tried).
        pub(crate) fn made(&self) -> Option<bool> {
            *self.made
        }

        /// The destination and the number of words, as the registers hold them.
        pub(crate) fn dst_len(&self) -> (u32, u32) {
            (*self.dst.v, *self.len.v)
        }
    }
}

/// The machine running `copier_code` with the old function (`movs r0, #0xFF; bx lr`) at the destination, called
/// once before the copy starts (`G`), so its page holds translated code.
fn testbed_with_translated_destination(tap: bool) -> (Testbed, Handle<Bulk>) {
    let mut held = None;
    let mut r = testbed_with(COPIER_CODE, EngineConfig::default(), |d, _| {
        let bulk = d.mapped("bulk", Bulk::default(), WINDOW, 0x400);
        d.bus.input(bulk.port(()));
        held = Some(bulk);
    });
    let words = (0..16)
        .map(|k| (CODE + 4 * k, 0x4770_20FFu32))
        .chain([(G, 1)]);
    for (off, word) in words {
        assert!(r.m.write_memory(SRAM + off, &word.to_le_bytes()));
    }
    if tap {
        r.m.add_tap(Tap {
            range: SRAM + CODE..SRAM + CODE + 64,
            interest: Interest::Accesses,
            master: None,
        });
    }
    let handle = held.unwrap().handle(&r.m);
    (r, handle)
}

/// The log of the 16 functions' results.
fn log(r: &Testbed) -> Vec<u32> {
    (0..16).map(|k| r.word(LOG + 4 * k)).collect()
}

/// The bytes the bulk copy writes into a page that holds translated code invalidate it as the single writes
/// would: the core calls the new functions, not the old ones. A tap on the destination makes the bus refuse the
/// copy (the Watch must see each access), and the word-by-word fallback leaves the same.
#[test]
fn a_bulk_copy_over_translated_code_runs_the_new_code() {
    let mut logs = Vec::new();
    for tap in [false, true] {
        let (mut r, bulk) = testbed_with_translated_destination(tap);
        r.m.run_for(ns(10_000)).unwrap();
        assert_eq!(log(&r), [0xFF; 16], "the old code runs before the copy");
        assert_eq!(r.m.model(bulk).made(), None);
        r.m.run_for(ns(40_000)).unwrap();
        assert_eq!(r.m.model(bulk).made(), Some(!tap), "tap {tap}");
        assert_eq!(
            r.m.model(bulk).dst_len(),
            (SRAM + CODE, 16),
            "the registers hold what the firmware wrote"
        );
        logs.push(log(&r));
    }
    let new: Vec<u32> = (0..16).collect();
    assert_eq!(logs, [new.clone(), new]);
}
