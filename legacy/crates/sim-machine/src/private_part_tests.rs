//! The core's private part and its external PPB (memory-access.md "Interconnects"): the CPU's accesses on no port of
//! the core, the internal PPB, reach the core's own window through the CPU's place index like the ports' places,
//! keyed by the attributes the window's rule read; the external PPB leaves the core on `CorePort::Eppb`, and the
//! internal PPB never does.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::{BusError, Freq, Size};
use sim_periph_generic::FixedClock;

use super::core_places_tests::spy::{self, Spy};
use crate::{Bus, BusMatrix, Composite, Machine, Memory, MemoryBlock, Recorder};

/// The flash the core boots from, on C-AHB [PM0264 r8 §2.3.1 p.21].
const FLASH: u32 = 0x0800_0000;
/// SRAM, the first address S-AHB serves.
const SRAM: u32 = 0x2000_0000;
/// The external PPB's first word: `0xE0044000-0xE00FFFFF` "appear as APB transactions on the EPPB interface"
/// [100230 r1p0-08 §2.4 p.24-25].
const EPPB: u32 = 0xE004_4000;
/// `CPUID` in the internal PPB, a read-only register of the core's window [DDI0553 rB.z §D1.2.29].
const CPUID: u32 = 0xE000_ED00;
/// `SYST_CVR`, a register of the core's window whose access rule reads the privilege (`privileged_only`: every
/// register but `STIR` is privileged-only, DDI0553 rB.z §B8.2 p.267).
const SYST_CVR: u32 = 0xE000_E018;
/// The ITM's first word, an offset of the core's window without a register, and the internal PPB's last word.
const ITM: u32 = 0xE000_0000;
const INTERNAL_LAST: u32 = 0xE004_3FFC;

/// A core whose C-AHB and S-AHB a matrix attaches (the flash, SRAM), and whose external PPB interface a bus of its
/// own attaches, with a spy on its input and a page of RAM at the external PPB's start.
#[derive(Composite)]
struct WithEppb {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    sram: MemoryBlock,
    matrix: BusMatrix,
    eppb_ram: MemoryBlock,
    spy: Spy,
    eppb: Bus,
}

/// [`WithEppb`], built with a counting recorder.
fn with_eppb() -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (flash, sram) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        MemoryBlock::new(Memory::ram(0x1000)),
    );
    let matrix = BusMatrix::new();
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    matrix.output(SRAM..SRAM + 0x1000).to(&sram).from([s_ahb]);
    let (eppb, spy, eppb_ram) = (
        Bus::new(),
        Spy::default(),
        MemoryBlock::new(Memory::ram(0x1000)),
    );
    eppb.input(cpu.port(CorePort::Eppb)).with(spy.middleware());
    eppb.output(EPPB..EPPB + 0x1000).to(&eppb_ram);
    let board = WithEppb {
        cpu,
        hclk,
        flash,
        sram,
        matrix,
        eppb_ram,
        spy,
        eppb,
    };
    let mut options = crate::BuildOptions::new();
    options.profiler(Recorder::counting());
    Machine::build_with(&board, options).unwrap()
}

/// The CPU's load of a word at `addr` on its slow path in a run, privileged or not: the answer.
fn load(m: &mut Machine, addr: u32, privileged: bool) -> Result<u32, BusError> {
    let access = crate::system::CpuAccess {
        addr,
        size: Size::Word,
        data: None,
        privileged,
        kind: sim_types::AccessKind::Data,
        at: 0,
    };
    let answered =
        m.with_cx(|sys, cx| sys.cpu_access::<crate::profiling::CountingHooks>(cx, access));
    sim_periph::__private::completion(answered.0).0
}

/// The CPU's accesses the place index served so far.
fn hits(m: &Machine) -> u64 {
    m.sys.chains().shortcut_hits
}

/// The core's private part has its places in the CPU's place index, beside the ports' (SP4-ROUTE improvement 1): a
/// privileged load of `CPUID` keeps a place on its first access, and its entry arms as a port's does
/// (`an_entry_arms_on_a_place_s_third_access`), so the fourth load is a hit, and the later loads take no walk.
#[test]
fn the_ppb_has_its_place_in_the_cpu_s_index() {
    let mut m = with_eppb();
    let mut seen = Vec::new();
    let cpuid = CortexMSpec::CORTEX_M33.cpuid();
    for _ in 0..5 {
        assert_eq!(load(&mut m, CPUID, true), Ok(cpuid));
        seen.push(hits(&m));
    }
    assert_eq!(seen, [0, 0, 0, 1, 2]);
    let walks = m.sys.chains().walks;
    assert_eq!(load(&mut m, CPUID, true), Ok(cpuid));
    assert_eq!(m.sys.chains().walks, walks, "a hit takes no walk");
}

/// A place of the core's private part whose rule read the privilege (`privileged_only` on `SYST_CVR`) enters the
/// index keyed by the privilege bit (4.13b1s's R1 mask): the privileged loads arm the entry and hit; an unprivileged
/// load misses, takes the full path, and is refused (DDI0553 rB.z §B8.2 p.267: privileged access only); the
/// privileged entry hits again after it.
#[test]
fn a_ppb_place_hits_only_with_its_privilege() {
    let mut m = with_eppb();
    for _ in 0..4 {
        assert!(load(&mut m, SYST_CVR, true).is_ok());
    }
    assert_eq!(hits(&m), 1, "the fourth privileged load hits");
    let walks = m.sys.chains().walks;
    assert_eq!(load(&mut m, SYST_CVR, false), Err(BusError::Denied));
    assert_eq!(hits(&m), 1, "the unprivileged load is no hit");
    assert_eq!(m.sys.chains().walks, walks + 1, "it took the full path");
    assert!(load(&mut m, SYST_CVR, true).is_ok());
    assert_eq!(hits(&m), 2, "the privileged entry hits again");
}

/// The internal PPB never reaches the core's external PPB interface: loads of the ITM's first word, `CPUID`,
/// `SYST_CVR`, and the internal PPB's last word pass no step of the EPPB's input, and a load of the external PPB's
/// first word does, issued on `CorePort::Eppb` [100230 r1p0-08 §2.4 p.24-25].
#[test]
fn the_internal_ppb_never_reaches_eppb() {
    let mut m = with_eppb();
    for addr in [ITM, CPUID, SYST_CVR, INTERNAL_LAST] {
        let _answer = load(&mut m, addr, true);
    }
    assert!(spy::seen(&m, "spy").is_empty(), "no internal PPB access");
    assert!(m.write_memory(EPPB, &7u32.to_le_bytes()));
    assert_eq!(load(&mut m, EPPB, true), Ok(7));
    let port = sim_periph::access::MasterPort::from_parts(0, 2);
    assert_eq!(spy::seen(&m, "spy"), [(port, false, EPPB)]);
}

/// The external PPB starts at `0xE004_4000` [100230 r1p0-08 §2.4 p.24-25]: the word below it, `0xE004_3FFC`, answers
/// inside the core (its private part has no register there, so its chain's default slave answers), and the EPPB's
/// input sees nothing of it; the word at `0xE004_4000` reaches `CorePort::Eppb`.
#[test]
fn the_external_ppb_starts_at_0xe004_4000() {
    let mut m = with_eppb();
    assert!(m.write_memory(EPPB, &9u32.to_le_bytes()));
    assert_eq!(load(&mut m, EPPB - 4, true), Err(BusError::Unmapped));
    assert!(
        spy::seen(&m, "spy").is_empty(),
        "the word below stays inside the core"
    );
    assert_eq!(load(&mut m, EPPB, true), Ok(9));
    let port = sim_periph::access::MasterPort::from_parts(0, 2);
    assert_eq!(spy::seen(&m, "spy"), [(port, false, EPPB)]);
}

/// A core with only C-AHB attached.
#[derive(Composite)]
struct CodeOnly {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    matrix: BusMatrix,
}

/// An access to the external PPB with `CorePort::Eppb` unattached answers as one on another unconnected port does,
/// S-AHB's here: `BusError::Unmapped`; both ports are listed as unconnected (`DP4-core-eppb`).
#[test]
fn an_external_ppb_access_with_eppb_unattached_answers_as_an_unconnected_port_does() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let matrix = BusMatrix::new();
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    let board = CodeOnly {
        cpu,
        hclk,
        flash,
        matrix,
    };
    let mut m = Machine::build(&board).unwrap();
    let ports: Vec<_> = (m.unconnected().iter())
        .filter(|(part, _)| part == "cpu")
        .map(|(_, port)| *port)
        .filter(|port| ["SAhb", "Eppb"].contains(port))
        .collect();
    assert_eq!(ports, ["SAhb", "Eppb"]);
    assert_eq!(load(&mut m, EPPB, true), Err(BusError::Unmapped));
    assert_eq!(load(&mut m, SRAM, true), Err(BusError::Unmapped));
}

/// The core's private port is the port after its declared ones (`CorePort`'s C-AHB, S-AHB, and external PPB, so port
/// 3): the port rule names it for an internal PPB address, and only its decode leads there, to the core's own window;
/// an address on a declared port stays on that port.
#[test]
fn the_private_port_is_the_one_after_the_core_s_declared_ports() {
    let m = with_eppb();
    let port = |index| sim_periph::access::MasterPort::from_parts(0, index);
    let topo = &m.sys.topo;
    assert_eq!(topo.core_port(CPUID), port(3));
    assert_eq!(topo.core_port(SRAM), port(1));
    let leads = |addr| (0..=3).map(move |i| topo.chains.leads.lead_of(port(i), addr).is_some());
    assert_eq!(
        leads(CPUID).collect::<Vec<_>>(),
        [false, false, false, true]
    );
    assert_eq!(leads(EPPB).collect::<Vec<_>>(), [false, false, true, false]);
}
