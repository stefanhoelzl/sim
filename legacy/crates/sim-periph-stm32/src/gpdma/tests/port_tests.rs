//! The GPDMA's master ports and the attributes of its accesses on a harness that attaches both ports to its
//! interconnect: a source read leaves on the port `SAP` names and a destination write on the one `DAP` names
//! (GPDMA-084-master-ports; RM0456 r7 §17.8.10 pp.743-744); each access is privileged with `PRIVx` = 1
//! (GPDMA-018-privileged-channels; RM0456 r7 §17.8.2 p.735) and nonsecure, as `SECx`, `SSEC` and `DSEC` read 0 with
//! TZEN = 0 (GPDMA-013-seccfgr-tzen0, GPDMA-025-tr1-fields; RM0456 r7 §3.5.5 Table 11 pp.162-163).

use super::*;
use crate::gpdma::GpdmaPort;
use crate::gpdma::cfg::{DTEF, TCF};
use sim_periph::access::MasterPort;
use std::ops::Range;

/// The spy's model.
type SpyModel = <spy::Spy as sim_periph::model::Description>::Model;

/// The spy's one register, `REG` at 0.
macro_rules! spy_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}
/// A spy: acting middleware that keeps the master port, privilege and security of every access through it, and
/// refuses the unprivileged ones while `strict` is set (a write of its `REG` other than 0).
#[sim_regs_macro::model(regs = spy_regs)]
pub(super) mod spy {
    use sim_periph::access::{BusError, MasterPort, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::{FieldWrite, State};

    /// The spy.
    pub struct Spy {}

    struct Model {
        seen: State<Vec<(MasterPort, bool, bool)>>,
        strict: State<bool>,
    }

    impl Model {
        #[write(REG.V)]
        fn set(&mut self, req: FieldWrite<SpyReg, u32>) {
            *self.strict = req.written() != 0;
        }

        /// Whether it refuses the unprivileged accesses.
        pub(crate) fn strict(&self) -> bool {
            *self.strict
        }

        /// Each access seen: its master port, whether privileged, whether secure.
        pub(crate) fn seen(&self) -> Vec<(MasterPort, bool, bool)> {
            self.seen.clone()
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            let attrs = req.attrs();
            self.seen
                .push((req.master(), attrs.is_privileged(), attrs.secure()));
            if *self.strict && !attrs.is_privileged() {
                Route::answer(Reply::err(BusError::Denied))
            } else {
                Route::pass()
            }
        }
    }
}

/// Where the spy's register sits.
const SPY: u32 = 0x5000_0000;
/// The memory the spy watches, a second memory after the first one at [`SRAM`].
const WATCHED: Range<u32> = SRAM + 0x1_0000..SRAM + SRAM_SIZE;

/// A GPDMA on a 4 MHz clock with a test memory at [`SRAM`] and one at [`WATCHED`] behind the spy; the master ports of
/// the GPDMA's two ports and of the test core.
struct Ports {
    h: Harness,
    p0: MasterPort,
    p1: MasterPort,
}

impl Ports {
    fn new() -> Self {
        let gpdma = Gpdma::default();
        let (clock, handles) = (
            gpdma.clock(),
            [GpdmaPort::P0, GpdmaPort::P1].map(|p| gpdma.port(p)),
        );
        let spy = spy::Spy::default();
        let front = spy.middleware();
        let mut h = Harness::default()
            .at(BASE, gpdma)
            .at(SRAM, Memory::new(WATCHED.start - SRAM))
            .at(WATCHED.start, Memory::new(WATCHED.end - WATCHED.start))
            .at(SPY, spy)
            .with(WATCHED, front)
            .build()
            .expect("the harness builds");
        h.clock(&clock, Freq::hz(4_000_000).ok());
        let [p0, p1] = handles.map(|p| h.port_of(&p).expect("a port of the placed GPDMA"));
        Self { h, p0, p1 }
    }

    /// Starts channel `x` copying `bytes` bytes from `sar` to `dar` with the extra `CxTR1` bits `ports`, by software
    /// request.
    fn copy(&mut self, x: u32, ports: u32, (sar, dar, bytes): (u32, u32, u32)) {
        for (off, value) in [
            (0x40, tr1(2, 2) | ports),
            (0x44, SWREQ),
            (0x48, bytes),
            (0x4C, sar),
            (0x50, dar),
            (0x14, EN),
        ] {
            let write = self.h.access(Request::write(ch(x, off), value));
            assert_eq!(write, Reply::ok(0), "{:#x}", ch(x, off));
        }
    }

    /// The master port of each access to `range`, reads and writes apart.
    fn masters(&self, range: Range<u32>) -> (Vec<MasterPort>, Vec<MasterPort>) {
        let accessed = self.h.accesses(range);
        let of = |write: bool| {
            let made = accessed.iter().filter(|a| a.value.is_some() == write);
            made.map(|a| a.master).collect()
        };
        (of(false), of(true))
    }

    /// `CxSR` of channel `x`.
    fn sr(&mut self, x: u32) -> u32 {
        let read = self.h.access(Request::read(ch(x, 0x10)));
        read.into_result().expect("CxSR reads")
    }
}

/// `CxTR1.SAP` and `CxTR1.DAP`.
const SAP: u32 = 1 << 14;
const DAP: u32 = 1 << 30;

#[test]
fn a_channel_sap_picks_the_port() {
    let mut p = Ports::new();
    let (src0, dst0) = (SRAM, SRAM + 0x100);
    let (src1, dst1) = (SRAM + 0x200, SRAM + 0x300);
    p.copy(0, SAP, (src0, dst0, 8));
    p.copy(1, DAP, (src1, dst1, 8));
    p.h.advance_to(at(40));
    let (p0, p1) = (p.p0, p.p1);
    assert_ne!(p0, p1);
    assert_eq!(
        p.masters(src0..src0 + 8),
        (vec![p1; 2], vec![]),
        "channel 0 reads on port 1 (SAP)"
    );
    assert_eq!(
        p.masters(dst0..dst0 + 8),
        (vec![], vec![p0; 2]),
        "and writes on port 0"
    );
    assert_eq!(
        p.masters(src1..src1 + 8),
        (vec![p0; 2], vec![]),
        "channel 1 reads on port 0"
    );
    assert_eq!(
        p.masters(dst1..dst1 + 8),
        (vec![], vec![p1; 2]),
        "and writes on port 1 (DAP)"
    );
}

#[test]
fn gpdma_in_a_harness_issues_on_its_port() {
    let mut p = Ports::new();
    let dst = WATCHED.start;
    p.copy(0, 0, (SRAM, dst, 8));
    p.h.advance_to(at(40));
    let seen = p.h.inspect(|spy: &SpyModel| spy.seen());
    let p0 = p.p0;
    assert_eq!(
        seen,
        [(p0, false, false); 2],
        "each write through the spy, on port 0, unprivileged and nonsecure"
    );
    assert_eq!(p.sr(0) & TCF, TCF, "the block completed");
}

#[test]
fn channel_attributes_reach_the_middleware() {
    let mut p = Ports::new();
    let write = |p: &mut Ports, addr, value| {
        assert_eq!(
            p.h.access(Request::write(addr, value)),
            Reply::ok(0),
            "{addr:#x}"
        );
    };
    write(&mut p, SPY, 1);
    write(&mut p, BASE + 0x04, 0b1010);
    let w = WATCHED.start;
    p.copy(0, 0, (SRAM, w, 4));
    p.copy(1, 0, (SRAM + 0x100, w + 0x100, 4));
    p.copy(2, 0, (w + 0x200, SRAM + 0x200, 4));
    p.copy(3, 0, (w + 0x300, SRAM + 0x300, 4));
    p.h.advance_to(at(40));
    let seen = p.h.inspect(|spy: &SpyModel| spy.seen());
    let (unprivileged, privileged) = ((p.p0, false, false), (p.p0, true, false));
    let count = |of| seen.iter().filter(|&&s| s == of).count();
    assert_eq!(
        (seen.len(), count(unprivileged), count(privileged)),
        (4, 2, 2),
        "channels 0 and 2 unprivileged (PRIVx = 0), 1 and 3 privileged; every access nonsecure (TZEN = 0): {seen:?}"
    );
    let flags = [0, 1, 2, 3].map(|x| p.sr(x) & (DTEF | TCF));
    assert_eq!(
        flags,
        [DTEF, TCF, DTEF, TCF],
        "the spy refused channel 0's write and channel 2's read, and passed the privileged ones"
    );
}

/// Whether the GPDMA's grants cover the `len` bytes from `addr` (for a write if `write`), as the machine granted
/// them.
fn granted(p: &Ports, (addr, len): (u32, u32), write: bool) -> bool {
    p.h.inspect(|g: &Model| g.deferral.granted(addr, len, write))
}

#[test]
fn gpdma_covers_harness_memory_deferred_and_never_a_model_window() {
    let mut p = Ports::new();
    for (addr, value) in [(SRAM + 0xC, 0x77), (SRAM + 0x200, 0x5A)] {
        assert_eq!(p.h.access(Request::write(addr, value)), Reply::ok(0));
    }
    p.copy(0, 0, (SRAM, SRAM + 0x100, 16));
    p.copy(1, 0, (SRAM + 0x200, SPY, 4));
    let covered = [
        granted(&p, (SRAM, 16), false),
        granted(&p, (SRAM + 0x100, 16), true),
        granted(&p, (SRAM + 0x200, 4), false),
        granted(&p, (SPY, 4), true),
    ];
    assert_eq!(
        covered,
        [true, true, true, false],
        "the harness memory is granted, the spy's register window never"
    );
    p.h.advance_to(at(40));
    let read = |p: &mut Ports, addr| p.h.access(Request::read(addr));
    assert_eq!(
        read(&mut p, SRAM + 0x10C),
        Reply::ok(0x77),
        "the deferred copy"
    );
    let strict = p.h.inspect(|spy: &SpyModel| spy.strict());
    assert!(strict, "the write of 0x5A reached the spy's register");
}

#[test]
fn grants_exclude_memory_behind_middleware() {
    let mut p = Ports::new();
    p.copy(0, 0, (WATCHED.start, SRAM, 8));
    p.copy(1, 0, (SRAM + 0x100, WATCHED.start + 0x100, 8));
    let covered = [
        granted(&p, (WATCHED.start, 8), false),
        granted(&p, (SRAM, 8), true),
        granted(&p, (SRAM + 0x100, 8), false),
        granted(&p, (WATCHED.start + 0x100, 8), true),
    ];
    assert_eq!(
        covered,
        [false, true, true, false],
        "the bytes behind the spy are never granted, the plain memory is"
    );
}
