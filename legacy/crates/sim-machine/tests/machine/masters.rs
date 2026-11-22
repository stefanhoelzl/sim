//! Bus masters reaching peripheral windows (engine.md "Details and edge cases"): a model's
//! accesses through its `Bus` and the core's exception stacking reach other slots' windows like the CPU's
//! accesses, at the access time, through the middleware of the window's range and its bus-clock gating, with the
//! attributes the master gives them (the machine sets master and debugger flag); the target's outputs carry the
//! access time and end the running block; an access into a window whose handler runs, or through middleware
//! that runs, is a bus error; models do not reach the core's private window (the PPB is on the CPU's path only,
//! machine-description.md "Describe"). Only timer handlers and input reactions master the bus, never inside an access
//! (machine-description.md "Access path"): a register write starts a copy in a timer.

use sim_machine::{EngineConfig, Handle, Harness, Machine, Memory, TestPort, Warned};
use sim_periph::access::{MasterPort, Request};
use sim_periph::model::{Description, Reply};
use sim_periph::{SimDuration, Warning};

use crate::desc::{Held, TestBoard};
use crate::firmware::{DMA_WINDOW_NEXT, STACK_WINDOW_RET};
use crate::models::dma::Dma;
use crate::models::mailbox::Mailbox;
use crate::models::watch::Watch;
use crate::models::widening::{Widening, WideningWarning};
use crate::models::{
    ATTRS, DMAC_DELAY, DMAC_DST, DMAC_GO, DMAC_LEN, DMAC_SRC, DMAC_UNPRIV, DMAC_WIDTH, Script,
    Scripted, Seen,
};
use crate::support::*;

/// Where the bus-master tests place an alias of the mailbox behind a widening bridge.
const MBOX_ALIAS: u32 = 0x5000_1400;

/// The DMA controller, the mailbox (its interrupt on IRQ 1 and watched by a `Watch` on `a`) and a second DMA
/// controller.
struct Masters {
    dma: Handle<Dma>,
    dma2: Handle<Dma>,
    mbox: Handle<Mailbox>,
    watch: Handle<Watch>,
    /// The master port the first controller's handle names (`m.port(&dma.port(()))`).
    dma_port: MasterPort,
}

/// The test machine running `program` with [`Masters`] added, `writes` made by a probe when attached, and
/// `extra` (given the mailbox, for example, to place an alias of it at an output).
fn testbed_masters(
    program: u32,
    writes: Vec<(u32, u32)>,
    extra: impl FnOnce(&mut TestBoard, &Held<Mailbox>),
) -> (Testbed, Masters) {
    testbed_masters_with(program, EngineConfig::default(), writes, extra)
}

fn testbed_masters_with(
    program: u32,
    jit: EngineConfig,
    writes: Vec<(u32, u32)>,
    extra: impl FnOnce(&mut TestBoard, &Held<Mailbox>),
) -> (Testbed, Masters) {
    let mut parts = None;
    let r = testbed_with(program, jit, |d, _| {
        let dma = d.mapped("dma", Dma::default(), DMAC, 0x400);
        let dma2 = d.mapped("dma2", Dma::default(), DMAC2, 0x400);
        d.bus.input(dma.port(()));
        d.bus.input(dma2.port(()));
        let mbox = d.mapped("mbox", Mailbox::default(), MBOX, 0x400);
        let watch = d.part("watch", Watch::default());
        mbox.irq().to(d.cpu.irq(1));
        mbox.irq().to(watch.a());
        d.probe(Scripted::new(Script {
            writes,
            ..Script::default()
        }));
        extra(d, &mbox);
        parts = Some((dma, dma2, mbox, watch));
    });
    let (dma, dma2, mbox, watch) = parts.unwrap();
    let masters = Masters {
        dma: dma.handle(&r.m),
        dma2: dma2.handle(&r.m),
        mbox: mbox.handle(&r.m),
        watch: watch.handle(&r.m),
        dma_port: r.m.port(&dma.port(())).unwrap(),
    };
    (r, masters)
}

/// A DMA copy of `len` units from `src` to `dst` started `delay` ns after attach, by the controller at `base`.
fn copy_later(base: u32, (src, dst, len): (u32, u32, u32), delay: u32) -> Vec<(u32, u32)> {
    vec![
        (base + DMAC_SRC, src),
        (base + DMAC_DST, dst),
        (base + DMAC_LEN, len),
        (base + DMAC_DELAY, delay),
    ]
}

/// One access the mailbox saw ([`Seen`]), its master port as the part path the machine gives it.
type SeenBy<'m> = (u64, u32, Option<u32>, Option<&'m str>, bool);

/// The mailbox's log `log`, each master port as the part path `m` gives it.
fn by_part<'m>(m: &'m Machine, log: &[Seen]) -> Vec<SeenBy<'m>> {
    log.iter()
        .map(|&(t, offset, data, master, privileged)| {
            (t, offset, data, m.part_of(master), privileged)
        })
        .collect()
}

#[test]
fn a_copy_into_a_window_runs_at_the_access_time_and_its_outputs_end_the_block() {
    let (mut r, x) = testbed_masters(DMA_WINDOW, vec![], |_, _| {});
    let data = [0x11, 0x22, 0x33, 0x44_u32];
    let bytes: Vec<u8> = data.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert!(r.m.write_memory(SRAM + 0x1000, &bytes));
    r.m.run_for(us(1)).unwrap();
    let dma = r.m.model(x.dma);
    let [(t, refused)] = dma.log()[..] else {
        panic!("one copy: {:?}", dma.log())
    };
    assert_eq!(refused, None);
    let mbox = r.m.model(x.mbox);
    assert_eq!(mbox.words()[..4], data);
    let seen: Vec<Seen> = (0..4)
        .map(|i| (t, 4 * i, Some(data[i as usize]), x.dma_port, true))
        .collect();
    assert_eq!(
        mbox.log(),
        seen,
        "at the time of the CPU's store that started the copy, on the port `m.port(&dma.port(()))` names"
    );
    assert_eq!(
        r.m.model(x.watch).log().first(),
        Some(&(t + 1, true, false)),
        "the mailbox's interrupt output changes at the access time, its reader reacts one instant later"
    );
    assert_eq!(
        (r.word(C), r.word(D), r.word(E)),
        (DMA_WINDOW_NEXT, 0, 1),
        "the block ended at the store: the interrupt is taken before the next instruction"
    );
}

#[test]
fn a_copy_from_a_window_reads_it_at_the_access_time() {
    let mut writes: Vec<(u32, u32)> = (0..4).map(|i| (MBOX + 4 * i, 0xA0 + i)).collect();
    writes.extend(copy_later(DMAC, (MBOX, SRAM + 0x3000, 4), 1500));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.model(x.dma).log(), [(1_500_000, None)]);
    let copied: Vec<u32> = (0..4).map(|i| r.word(0x3000 + 4 * i)).collect();
    assert_eq!(copied, [0xA0, 0xA1, 0xA2, 0xA3]);
    let reads: Vec<Seen> = (0..4)
        .map(|i| (1_500_000, 4 * i, None, x.dma_port, true))
        .collect();
    assert_eq!(
        r.m.model(x.mbox).log()[4..],
        reads,
        "as the controller's port"
    );
}

/// The master port a target sees of a bus master's access names the master's part (`OD4-22`): each controller its
/// own.
#[test]
fn the_dma_master_has_its_part_path() {
    let mut writes = copy_later(DMAC, (SRAM + 0x300, MBOX, 1), 1000);
    writes.extend(copy_later(DMAC2, (SRAM + 0x300, MBOX + 4, 1), 1500));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    r.m.run_for(us(2)).unwrap();
    let parts: Vec<_> =
        r.m.model(x.mbox)
            .log()
            .iter()
            .map(|s| r.m.part_of(s.3))
            .collect();
    assert_eq!(
        parts,
        [Some("dma"), Some("dma2")],
        "one write of each controller"
    );
}

#[test]
fn a_bus_masters_accesses_carry_its_privilege_as_its_own_master() {
    // The DMA controller makes its copy unprivileged and claims to be a debugger: the mailbox sees
    // unprivileged accesses of master `dma`, the device's ATTRS register (privileged | debug << 1) reads 0.
    let mut writes = vec![(DMAC + DMAC_UNPRIV, 1)];
    writes.extend(copy_later(DMAC, (DEV + ATTRS, MBOX, 1), 1000));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.model(x.dma).log(), [(1_000_000, None)]);
    assert_eq!(
        by_part(&r.m, r.m.model(x.mbox).log()),
        [(1_000_000, 0, Some(0), Some("dma"), false)]
    );
}

/// `NVIC_IPR0-7` in the core's own window: writable and read back by privileged software [DDI0553 rB.z
/// §D1.2.185 p.1769], so a frame stacked there would go through if the window were reachable.
const NVIC_IPR0: u32 = 0xE000_E400;

#[test]
fn bus_masters_do_not_reach_the_cores_private_window() {
    // The PPB is on the CPU's path only (machine-description.md "Describe"): a copy into or out of it is refused at the
    // PPB address, though the core is in its slot.
    let mut writes = copy_later(DMAC, (SRAM + 0x300, NVIC_IPR0, 1), 1000);
    writes.extend(copy_later(DMAC2, (NVIC_IPR0, SRAM + 0x300, 1), 1000));
    writes.push((NVIC_IPR0, 0x40));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    assert!(r.m.write_memory(SRAM + 0x300, &0x80_u32.to_le_bytes()));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.model(x.dma).log(), [(1_000_000, Some(NVIC_IPR0))]);
    assert_eq!(r.m.model(x.dma2).log(), [(1_000_000, Some(NVIC_IPR0))]);
    assert_eq!(r.word(0x300), 0x80, "nothing copied out");
}

#[test]
fn an_access_into_the_masters_own_window_is_a_bus_error() {
    let own = copy_later(DMAC, (SRAM, DMAC + DMAC_WIDTH, 1), 1000);
    let (mut r, x) = testbed_masters(0, own, |_, _| {});
    r.m.run_for(us(2)).unwrap();
    assert_eq!(
        r.m.model(x.dma).log(),
        [(1_000_000, Some(DMAC + DMAC_WIDTH))],
        "refused: its own handler runs"
    );
}

#[test]
fn a_copy_started_by_a_bus_masters_write_runs_after_the_masters_handler() {
    // `dma` copies a word into the GO register of `dma2`. A register write never masters the bus
    // (machine-description.md "Access path"): `dma2`'s copy runs in its own handler after the one
    // of `dma`, in the same instant, so its write into the window of `dma` goes through.
    let mut writes = copy_later(DMAC2, (SRAM + 0x100, DMAC + DMAC_LEN, 1), 0);
    writes.pop();
    writes.extend(copy_later(DMAC, (SRAM + 0x200, DMAC2 + DMAC_GO, 1), 1000));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    assert!(r.m.write_memory(SRAM + 0x100, &7_u32.to_le_bytes()));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(
        r.m.model(x.dma).log(),
        [(1_000_000, None)],
        "its write started dma2"
    );
    assert_eq!(
        r.m.model(x.dma2).log(),
        [(1_000_000, None)],
        "not refused: the handler of dma has ended"
    );
    assert_eq!(
        r.m.model(x.dma).len(),
        7,
        "dma2 wrote the LEN register of dma"
    );
    assert_eq!(r.m.model(x.mbox).log(), &[] as &[Seen]);
}

#[test]
fn bus_master_accesses_are_adapted_by_the_middleware_of_the_windows_output() {
    // A byte copy into the mailbox lands on its byte lane at its direct window; through its alias at an output
    // behind a widening bridge the mailbox sees one word with the byte in every lane.
    let mut writes = vec![(DMAC + DMAC_WIDTH, 1)];
    writes.extend(copy_later(DMAC, (SRAM + 0x300, MBOX + 1, 1), 1000));
    let (mut r, x) = testbed_masters(0, writes, |_, _| {});
    assert!(r.m.write_memory(SRAM + 0x300, &[0xAB]));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.model(x.dma).log(), [(1_000_000, None)]);
    assert_eq!(
        by_part(&r.m, r.m.model(x.mbox).log()),
        [(1_000_000, 0, Some(0x0000_AB00), Some("dma"), true)],
        "the byte on lane 1 of WORD[0]"
    );
    let mut writes = vec![(DMAC + DMAC_WIDTH, 1)];
    writes.extend(copy_later(DMAC, (SRAM + 0x300, MBOX_ALIAS + 1, 1), 1000));
    let (mut r, x) = testbed_masters(0, writes, |d, mbox| {
        let widening = d.part("widening", Widening::default());
        (d.bus.output(MBOX_ALIAS..MBOX_ALIAS + 0x400))
            .with(widening.middleware())
            .to(&**mbox);
    });
    assert!(r.m.write_memory(SRAM + 0x300, &[0xAB]));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.model(x.dma).log(), [(1_000_000, None)]);
    assert_eq!(
        by_part(&r.m, r.m.model(x.mbox).log()),
        [(1_000_000, 0, Some(0xABAB_ABAB), Some("dma"), true)]
    );
    let widened = Warned {
        time: sim_periph::Instant::from_ps(1_000_000),
        slot: r.m.find::<Widening>("widening").unwrap().slot(),
        warning: Warning::from(WideningWarning::Widened),
    };
    assert_eq!(r.m.take_warnings().kept, [widened]);
}

/// `CFSR.STKERR` [DDI0553 rB.z §D1.2.7 p.1467-1469].
const STKERR: u32 = 1 << 12;

/// The mailbox log entries of the exception entry's stacking writes and the exception return's unstacking
/// reads (8 words each, in some order: not architected, [DDI0553 rB.z §B3.19 p.113]).
fn frame_accesses(log: &[Seen]) -> (Vec<Seen>, Vec<Seen>) {
    let sorted = |mut v: Vec<Seen>| {
        v.sort_by_key(|&(_, offset, ..)| offset);
        v
    };
    let (writes, reads): (Vec<Seen>, Vec<Seen>) = log.iter().partition(|s| s.2.is_some());
    (sorted(writes), sorted(reads))
}

#[test]
fn exception_stacking_into_a_window_reaches_it_like_any_access() {
    // Device memory changes nothing for the aligned word accesses of stacking [DDI0553 rB.z §E2.1.419
    // p.2087-2088]: the frame goes into the mailbox and comes back on the exception return.
    for unprivileged in [false, true] {
        let (mut r, x) = testbed_masters(STACK_WINDOW, vec![], |_, _| {});
        assert!(r.m.write_memory(SRAM + F, &(MBOX + 0x20).to_le_bytes()));
        assert!(r.m.write_memory(SRAM + G, &u32::from(unprivileged).to_le_bytes()));
        r.m.run_for(us(2)).unwrap();
        assert_eq!((r.word(A), r.word(IPSR_AT)), (1, 0), "returned, no fault");
        let mbox = r.m.model(x.mbox);
        assert_eq!(
            mbox.words()[6],
            STACK_WINDOW_RET,
            "the stacked return address"
        );
        let (writes, reads) = frame_accesses(mbox.log());
        let offsets = |v: &[Seen]| v.iter().map(|s| s.1).collect::<Vec<_>>();
        assert_eq!(offsets(&writes), (0..8).map(|i| 4 * i).collect::<Vec<_>>());
        assert_eq!(offsets(&reads), offsets(&writes));
        let cpu = |s: &Seen| r.m.part_of(s.3) == Some("cpu");
        assert!(
            writes
                .iter()
                .all(|s| (s.0, cpu(s), s.4) == (writes[0].0, true, !unprivileged)),
            "one instant, the CPU as master, the stacked context's privilege [DDI0553 rB.z §E2.1.394 \
             p.2076-2077]: {writes:?}"
        );
        assert!(
            reads
                .iter()
                .all(|s| (cpu(s), s.4) == (true, !unprivileged) && s.0 > writes[0].0),
            "unstacking with the privilege of the mode it returns to [DDI0553 rB.z §E2.1.330 p.2056]: \
             {reads:?}"
        );
    }
}

#[test]
fn exception_stacking_into_a_refusing_window_is_a_stacking_bus_fault() {
    let (mut r, _) = testbed_masters(STACK_WINDOW, vec![], |_, _| {});
    assert!(r.m.write_memory(SRAM + F, &(DEV + 0x120).to_le_bytes()));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.word(IPSR_AT), 3, "HardFault");
    assert_eq!(r.word(CFSR_AT) & STKERR, STKERR);
    assert_eq!(r.device().scratch_word(), 0);
}

#[test]
fn exception_stacking_into_the_cores_own_window_is_a_stacking_bus_fault() {
    // Stacking that hits PPB addresses is CONSTRAINED UNPREDICTABLE: a BusFault or the access is done
    // [DDI0553 rB.z §B8.2 p.267]. The machine refuses it: the core's handler (`on_exit`) runs, so the core is
    // out of the slot table.
    let (mut r, _) = testbed_masters(STACK_WINDOW, vec![], |_, _| {});
    assert!(r.m.write_memory(SRAM + F, &(NVIC_IPR0 + 0x20).to_le_bytes()));
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.word(IPSR_AT), 3, "HardFault");
    assert_eq!(r.word(CFSR_AT) & STKERR, STKERR);
    assert_eq!(r.word(A), 0, "never returned");
}

/// The whole state of a run of the DMA window program, the device's periodic copy going into the mailbox.
fn window_fingerprint(jit: EngineConfig, slices: &[u64]) -> String {
    let (mut r, x) = testbed_masters_with(
        DMA_WINDOW,
        jit,
        vec![(DEV + crate::models::DMA_DST, MBOX)],
        |_, _| {},
    );
    for &ps in slices {
        r.m.run_for(SimDuration::from_ps(ps)).unwrap();
    }
    let watch = r.m.model(x.watch);
    let models = [
        r.m.model(x.dma).cells(),
        r.m.model(x.mbox).cells(),
        format!("{:?} {:?}", watch.log(), watch.a_level()),
    ];
    format!("{} | {}", r.fingerprint(), models.join(" | "))
}

#[test]
fn splitting_a_run_or_cutting_blocks_changes_nothing_with_dma_into_a_window() {
    const TOTAL_PS: u64 = 3_000_000;
    let whole = window_fingerprint(EngineConfig::default(), &[TOTAL_PS]);
    let (r, x) = {
        let (mut r, x) = testbed_masters(
            DMA_WINDOW,
            vec![(DEV + crate::models::DMA_DST, MBOX)],
            |_, _| {},
        );
        r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
        (r, x)
    };
    assert!(
        r.word(E) >= 3 && r.m.model(x.mbox).log().len() >= 4 + 2 * 16,
        "busy: {} mailbox interrupts, {} accesses",
        r.word(E),
        r.m.model(x.mbox).log().len()
    );
    for ps in [1, 9_999, 10_001, 7_000, 997_000] {
        let slices: Vec<u64> = (0..TOTAL_PS.div_ceil(ps))
            .map(|i| ps.min(TOTAL_PS - i * ps))
            .collect();
        assert!(
            window_fingerprint(EngineConfig::default(), &slices) == whole,
            "slices of {ps} ps differ"
        );
    }
    for max_block_instrs in [1, 7, 32] {
        for (specialize, chain, mode) in [
            (false, true, EngineConfig::compile_first()),
            (true, false, EngineConfig::compile_first()),
            (true, true, EngineConfig::interpret_only()),
            (true, true, EngineConfig::production()),
        ] {
            let jit = mode
                .with_max_block_instrs(max_block_instrs)
                .with_specialize(specialize)
                .with_chain(chain);
            assert!(
                window_fingerprint(jit, &[TOTAL_PS]) == whole,
                "{max_block_instrs} instructions per block, specialization {specialize}, chaining {chain}, \
                 {mode:?}"
            );
        }
    }
}

/// A DMA controller placed at `DMAC` in a harness with a memory at `SRAM`, and the master port its handle names
/// there.
fn harnessed() -> (Harness, MasterPort) {
    let dma = Dma::default();
    let handle = dma.port(());
    let h = Harness::default()
        .at(DMAC, dma)
        .at(SRAM, Memory::new(0x1000))
        .build()
        .unwrap();
    let port = h.port_of(&handle).unwrap();
    (h, port)
}

/// Starts a copy of one word from `src` to `dst` by the harness's DMA controller 1 ns later, and runs past it.
fn copy_one(h: &mut Harness, (src, dst): (u32, u32)) {
    for (off, value) in [
        (DMAC_SRC, src),
        (DMAC_DST, dst),
        (DMAC_LEN, 1),
        (DMAC_DELAY, 1),
    ] {
        assert_eq!(h.access(Request::write(DMAC + off, value)), Reply::ok(0));
    }
    h.advance(SimDuration::from_ps(2000));
    // A register read of the controller is an entry of it: its copy due before runs first.
    assert_eq!(h.access(Request::read(DMAC + DMAC_LEN)), Reply::ok(1));
}

/// The copies of the harness's DMA controller: (instant in ps, the first refused address).
fn dma_log(h: &Harness) -> Vec<(u64, Option<u32>)> {
    h.inspect(|dma: &<Dma as Description>::Model| dma.log().to_vec())
}

/// The issued case of a placed bus master: each access of the DMA controller in a harness leaves on the port its
/// handle names, as the memory records it, not on the test core's.
#[test]
fn the_dma_master_equals_its_handle_port() {
    let (mut h, port) = harnessed();
    assert_eq!(h.access(Request::write(SRAM, 0x5A)), Reply::ok(0));
    copy_one(&mut h, (SRAM, SRAM + 0x100));
    assert_eq!(
        dma_log(&h),
        [(1000, None)],
        "one copy at 1 ns, nothing refused"
    );
    let masters: Vec<_> = h
        .accesses(SRAM..SRAM + 0x104)
        .iter()
        .map(|a| a.master)
        .collect();
    let core = h.port(TestPort::P0);
    assert_eq!(
        masters,
        [core, port, port],
        "the test core's write, then the DMA's read and write"
    );
    assert_ne!(core, port);
    assert_eq!(h.access(Request::read(SRAM + 0x100)), Reply::ok(0x5A));
}

/// `slot-lent`: a bus master's access into its own window, whose slot is out of the table while its action runs, is
/// refused at the interconnect.
#[test]
fn a_lent_slot_is_refused_at_the_interconnect() {
    let (mut h, _) = harnessed();
    copy_one(&mut h, (DMAC + DMAC_LEN, SRAM));
    copy_one(&mut h, (SRAM, DMAC + DMAC_SRC));
    assert_eq!(
        dma_log(&h),
        [(1000, Some(DMAC + DMAC_LEN)), (3000, Some(DMAC + DMAC_SRC))],
        "the read from and the write into its own window are refused"
    );
}
