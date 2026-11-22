//! The build of interconnects into one middleware list per pair of master port and target (memory-access.md
//! "Interconnects"): the agreed excerpt, reach, the default slave, overlap, aliases, nesting, and the build errors.

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

use super::*;
use crate::{Composite, Machine, Memory};

/// A master with the ports of the core's two AHB buses.
#[sim_regs_macro::model]
pub mod master {
    use sim_periph::middleware::MasterPorts;
    use sim_regs_macro::PortIndex;

    /// Its ports.
    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "a port or position type of a model private to its test is `pub`, as the handles name it"
    )]
    pub enum CorePort {
        /// The code bus.
        CAhb,
        /// The system bus.
        SAhb,
    }

    /// The master.
    pub struct Master {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = CorePort;
    }
}

/// A DMA with two master ports.
#[sim_regs_macro::model]
pub mod dma {
    use sim_periph::middleware::MasterPorts;
    use sim_regs_macro::PortIndex;

    /// Its ports.
    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "a port or position type of a model private to its test is `pub`, as the handles name it"
    )]
    pub enum DmaPort {
        /// The first.
        P0,
        /// The second.
        P1,
    }

    /// The DMA.
    pub struct Dma {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = DmaPort;
    }
}

/// A cache: middleware at two positions and a master with one refill port.
#[sim_regs_macro::model]
pub mod cache {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::{MasterPorts, MemoryAccessMiddleware};
    use sim_regs_macro::PortIndex;

    /// Where it sits.
    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "a port or position type of a model private to its test is `pub`, as the handles name it"
    )]
    pub enum CachePosition {
        /// On the code bus's input.
        Code,
        /// In front of the flash.
        FlashObserver,
    }

    /// The cache.
    pub struct Cache {}

    struct Model {}

    impl Model {
        #[position]
        pub fn code(&self) -> CachePosition {
            CachePosition::Code
        }

        #[position]
        pub fn flash_observer(&self) -> CachePosition {
            CachePosition::FlashObserver
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = CachePosition;
    }

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// Middleware at one position, of the memory system `Neutral`.
#[sim_regs_macro::model]
pub mod guard {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The guard.
    pub struct Guard {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();
    }
}

/// A second memory system with the neutral attributes and error.
#[derive(Debug)]
#[expect(
    unreachable_pub,
    reason = "a model private to its test names it in its `pub` handle"
)]
pub enum Other {}

impl MemorySystem for Other {
    type Attrs = NeutralAttrs;
    type Error = BusError;
}

/// Middleware of the memory system [`Other`].
#[sim_regs_macro::model]
pub mod other_guard {
    use sim_periph::middleware::MemoryAccessMiddleware;

    use super::Other;

    /// The guard.
    pub struct OtherGuard {}

    struct Model {}

    impl MemoryAccessMiddleware<Other> for Model {
        type Position = ();
    }
}

/// A target without middleware.
#[sim_regs_macro::model]
pub mod timer {
    use sim_periph::State;

    /// The timer.
    pub struct Timer {}

    struct Model {
        count: State<u32>,
    }
}

use cache::Cache;
use dma::{Dma, DmaPort};
use guard::Guard;
use master::{CorePort, Master};
use other_guard::OtherGuard;
use timer::Timer;

const FLASH: Range<u32> = 0x0800_0000..0x0810_0000;
const SRAM1: Range<u32> = 0x2000_0000..0x2003_0000;
const APB1: Range<u32> = 0x4000_0000..0x4001_0000;
const USART2: Range<u32> = 0x4000_4400..0x4000_4800;
const TIM6: Range<u32> = 0x4000_1000..0x4000_1400;

/// The master port `handle` names.
fn port<P: PortIndex>(handle: PortHandle<P>) -> MasterRef {
    match sealed::BusInputSource::source(handle) {
        Source::Port(port) => port,
        Source::Interconnect(_) => unreachable!("a port handle is a master port"),
    }
}

/// The target `target` names.
fn target<T: BusTarget>(target: &T) -> Ref {
    match sealed::BusTarget::to(target) {
        To::Part(r) | To::Interconnect(r) => r,
    }
}

impl Paths {
    /// The list master port `port` reaches `addr` through, `None` for the default slave.
    fn list(&self, port: MasterRef, addr: u32) -> Option<&List> {
        let (_, decode) = self.ports.iter().find(|(p, _)| *p == port)?;
        let (_, list) = decode.iter().find(|(r, _)| r.contains(&addr))?;
        Some(&self.lists[*list])
    }

    /// The decoded ranges of master port `port`.
    fn ranges(&self, port: MasterRef) -> Vec<Range<u32>> {
        let decode = self.ports.iter().find(|(p, _)| *p == port);
        decode.map_or_else(Vec::new, |(_, d)| {
            d.iter().map(|(r, _)| r.clone()).collect()
        })
    }
}

/// The paths of the interconnects `interconnects` in a description of the parts `parts` and the interconnects.
fn build(parts: &[&PartState], interconnects: &[(&str, &Rc<State>)]) -> Result<Paths, BuildError> {
    let mut ids: Vec<(PartId, &str)> = parts.iter().map(|p| (p.id(), "part")).collect();
    ids.extend(interconnects.iter().map(|(n, s)| (s.id(), *n)));
    paths(&Graph {
        interconnects: interconnects.iter().map(|(n, s)| (*n, &***s)).collect(),
        parts: ids,
    })
}

/// A clock source for `.clocked_by`.
fn hclk() -> FixedClock {
    FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build()
}

/// The parts of the agreed excerpt (memory-access.md "Interconnects") with test models.
struct Excerpt {
    cpu: Master,
    gpdma: Dma,
    icache: Cache,
    ramcfg: Guard,
    gtzc1: Guard,
    usart2: Timer,
    flash: MemoryBlock,
    sram1: MemoryBlock,
}

impl Excerpt {
    /// The parts, described as the excerpt is; the paths of its interconnects.
    fn build() -> (Self, Paths) {
        let x = Self {
            cpu: Master::default(),
            gpdma: Dma::default(),
            icache: Cache::default(),
            ramcfg: Guard::default(),
            gtzc1: Guard::default(),
            usart2: Timer::default(),
            flash: MemoryBlock::new(Memory::flash(0x10_0000)),
            sram1: MemoryBlock::new(Memory::ram(0x3_0000)),
        };
        let paths = x.describe();
        (x, paths)
    }

    fn describe(&self) -> Paths {
        let Self {
            cpu,
            gpdma,
            icache,
            ramcfg,
            gtzc1,
            usart2,
            flash,
            sram1,
        } = self;
        let rcc = hclk();
        let matrix = BusMatrix::new();
        let c_ahb = matrix.input(cpu.port(CorePort::CAhb)).with(icache.code());
        let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
        let dma0 = matrix.input(gpdma.port(DmaPort::P0));
        let dma1 = matrix.input(gpdma.port(DmaPort::P1));
        let refill = matrix.input(icache.port(()));
        matrix
            .output(FLASH)
            .with(icache.flash_observer())
            .to(flash)
            .clocked_by(rcc.clock())
            .from([c_ahb, refill, dma0, dma1]);
        matrix
            .output(SRAM1)
            .with(ramcfg.middleware())
            .to(sram1)
            .clocked_by(rcc.clock())
            .from([c_ahb, s_ahb, refill, dma0, dma1]);
        let apb1 = Bus::new();
        matrix.output(APB1).to(&apb1).from([s_ahb, dma0, dma1]);
        apb1.output(USART2)
            .with(gtzc1.middleware())
            .to(usart2)
            .clocked_by(rcc.clock());

        let models = [cpu.part(), gpdma.part(), icache.part(), ramcfg.part()];
        let others = [gtzc1.part(), usart2.part(), rcc.part()];
        let mut parts: Vec<&PartState> = models.iter().chain(&others).map(|p| &***p).collect();
        parts.extend([flash.part(), sram1.part()]);
        let interconnects = [("matrix", matrix.state()), ("apb1", apb1.state())];
        build(&parts, &interconnects).unwrap()
    }
}

#[test]
fn the_agreed_excerpt_builds_its_lists() {
    let (x, paths) = Excerpt::build();
    let Excerpt {
        cpu,
        gpdma,
        icache,
        ramcfg,
        gtzc1,
        usart2,
        flash,
        sram1,
    } = &x;
    let code = port(cpu.port(CorePort::CAhb));
    let flash_list = List {
        steps: vec![Step::of(icache.code()), Step::of(icache.flash_observer())],
        target: target(flash),
        name: "part".to_owned(),
        base: FLASH.start,
    };
    assert_eq!(
        paths.list(code, FLASH.start),
        Some(&flash_list),
        "C-AHB to flash: ICACHE at code, ICACHE at flash_observer, then flash"
    );
    let usart_list = List {
        steps: vec![Step::of(gtzc1.middleware())],
        target: target(usart2),
        name: "part".to_owned(),
        base: USART2.start,
    };
    assert_eq!(
        paths.list(port(gpdma.port(DmaPort::P0)), USART2.start + 4),
        Some(&usart_list),
        "GPDMA port 0 to USART2: GTZC1 at apb1, then USART2"
    );
    let sram_list = List {
        steps: vec![Step::of(ramcfg.middleware())],
        target: target(sram1),
        name: "part".to_owned(),
        base: SRAM1.start,
    };
    let system = port(cpu.port(CorePort::SAhb));
    assert_eq!(paths.list(system, SRAM1.start), Some(&sram_list));
    assert_eq!(
        paths.lists.len(),
        5,
        "C-AHB's flash and SRAM lists carry ICACHE at code; the other ports share one list per target"
    );
}

#[test]
fn the_agreed_excerpt_reaches_what_from_lists() {
    let (x, paths) = Excerpt::build();
    let (code, system) = (
        port(x.cpu.port(CorePort::CAhb)),
        port(x.cpu.port(CorePort::SAhb)),
    );
    assert_eq!(
        paths.list(system, FLASH.start),
        None,
        "S-AHB never reaches FLASH"
    );
    assert_eq!(
        paths.list(code, USART2.start),
        None,
        "C-AHB doesn't reach APB1"
    );
    assert_eq!(paths.ranges(code), [FLASH, SRAM1]);
    assert_eq!(paths.ranges(system), [SRAM1, USART2]);
    assert_eq!(paths.ranges(port(x.icache.port(()))), [FLASH, SRAM1]);
    assert_eq!(
        paths.ranges(port(x.gpdma.port(DmaPort::P1))),
        [FLASH, SRAM1, USART2]
    );
}

#[test]
fn an_unreached_address_answers_the_default_slave() {
    let (cpu, timer) = (Master::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(TIM6).to(&timer);
    let paths = build(&[cpu.part(), timer.part()], &[("matrix", matrix.state())]).unwrap();
    let s_ahb = port(cpu.port(CorePort::SAhb));
    assert!(paths.list(s_ahb, TIM6.start).is_some());
    assert_eq!(paths.list(s_ahb, TIM6.end), None, "no output decodes it");
    assert_eq!(paths.list(s_ahb, TIM6.start - 1), None);
    assert_eq!(
        paths.list(port(cpu.port(CorePort::CAhb)), TIM6.start),
        None,
        "a port on no input decodes nothing"
    );
}

#[test]
fn a_port_without_reach_shares_no_list() {
    let (dma, timer) = (Dma::default(), Timer::default());
    let matrix = BusMatrix::new();
    let p0 = matrix.input(dma.port(DmaPort::P0));
    matrix.input(dma.port(DmaPort::P1));
    matrix.output(TIM6).to(&timer).from([p0]);
    let paths = build(&[dma.part(), timer.part()], &[("matrix", matrix.state())]).unwrap();
    assert_eq!(
        paths.ranges(port(dma.port(DmaPort::P0))),
        [TIM6],
        "the port that reaches the target has its list"
    );
    assert_eq!(
        paths.ranges(port(dma.port(DmaPort::P1))),
        [],
        "the other has none: the default slave answers"
    );
    assert_eq!(paths.lists.len(), 1);
}

#[test]
fn lists_of_equal_steps_target_and_base_are_shared() {
    let (dma, timer, guard) = (Dma::default(), Timer::default(), Guard::default());
    let matrix = BusMatrix::new();
    matrix.input(dma.port(DmaPort::P0));
    matrix.input(dma.port(DmaPort::P1)).with(guard.middleware());
    matrix.output(TIM6).to(&timer);
    let parts = [dma.part(), timer.part(), guard.part()].map(|p| &**p);
    let paths = build(&parts, &[("matrix", matrix.state())]).unwrap();
    assert_eq!(
        paths.lists.len(),
        2,
        "the guard on one input makes its list differ"
    );

    let (dma, timer) = (Dma::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.input(dma.port(DmaPort::P0));
    matrix.input(dma.port(DmaPort::P1));
    matrix.output(TIM6).to(&timer);
    let paths = build(&[dma.part(), timer.part()], &[("matrix", matrix.state())]).unwrap();
    assert_eq!(
        paths.lists.len(),
        1,
        "equal steps, target, and base: one list"
    );
}

#[test]
fn overlapping_outputs_are_refused() {
    let (a, b) = (Timer::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.output(0x100..0x200).to(&a);
    matrix.output(0x1F0..0x300).to(&b);
    let error = build(&[a.part(), b.part()], &[("matrix", matrix.state())]).unwrap_err();
    assert_eq!(
        error,
        BuildError::OutputOverlap(0x100..0x200, 0x1F0..0x300),
        "even with no input"
    );
}

#[test]
fn a_port_on_two_interconnects_with_overlapping_outputs_is_refused() {
    let (cpu, a, b) = (Master::default(), Timer::default(), Timer::default());
    let (left, right) = (BusMatrix::new(), Bus::new());
    left.input(cpu.port(CorePort::SAhb));
    right.input(cpu.port(CorePort::SAhb));
    left.output(0x200..0x300).to(&a);
    right.output(0x100..0x280).to(&b);
    let parts = [cpu.part(), a.part(), b.part()].map(|p| &**p);
    let interconnects = [("left", left.state()), ("right", right.state())];
    let error = build(&parts, &interconnects).unwrap_err();
    assert_eq!(
        error,
        BuildError::OutputOverlap(0x100..0x280, 0x200..0x300),
        "in address order"
    );
}

#[test]
fn an_alias_is_reached_at_both_addresses() {
    let (cpu, timer) = (Master::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(0x1000..0x1400).to(&timer);
    matrix.output(0x5000..0x5400).to(&timer);
    let paths = build(&[cpu.part(), timer.part()], &[("matrix", matrix.state())]).unwrap();
    let s_ahb = port(cpu.port(CorePort::SAhb));
    let low = paths.list(s_ahb, 0x1004).unwrap();
    let high = paths.list(s_ahb, 0x5004).unwrap();
    assert_eq!((low.target, high.target), (target(&timer), target(&timer)));
    assert_eq!(
        (low.base, high.base),
        (0x1000, 0x5000),
        "each output's start is the target's offset 0"
    );
}

/// A clocked core.
fn core_and_clock() -> (CortexM, FixedClock) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let clock = hclk();
    clock.clock().to(cpu.processor_clock());
    (cpu, clock)
}

#[test]
fn an_output_without_clocked_by_builds() {
    /// The guide's step 9: a timer on APB1 with no bus clock named.
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        matrix: BusMatrix,
        apb1: Bus,
        tim6: Timer,
    }
    let (cpu, hclk) = core_and_clock();
    let (matrix, apb1, tim6) = (BusMatrix::new(), Bus::new(), Timer::default());
    matrix.output(APB1).to(&apb1).clocked_by(hclk.clock());
    apb1.output(TIM6).to(&tim6);
    let machine = Machine::build(&Board {
        cpu,
        hclk,
        matrix,
        apb1,
        tim6,
    });
    assert!(machine.is_ok(), "{:?}", machine.err());
}

#[test]
fn the_build_refuses_overlapping_outputs() {
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        apb1: Bus,
        a: Timer,
        b: Timer,
    }
    let (cpu, hclk) = core_and_clock();
    let (apb1, a, b) = (Bus::new(), Timer::default(), Timer::default());
    apb1.output(0x0..0x400).to(&a);
    apb1.output(0x200..0x600).to(&b);
    let error = Machine::build(&Board {
        cpu,
        hclk,
        apb1,
        a,
        b,
    });
    assert_eq!(
        error.err(),
        Some(BuildError::OutputOverlap(0x0..0x400, 0x200..0x600))
    );
}

#[test]
fn a_matrix_without_middleware_needs_no_annotation() {
    // `BusMatrix::new()` and `Bus::new()` are `BusMatrix<Neutral>` and `Bus<Neutral>`: this compiles as written,
    // with no type named anywhere.
    let matrix = BusMatrix::new();
    let apb1 = Bus::new();
    matrix.output(APB1).to(&apb1);
    drop((matrix, apb1));
    let (matrix, apb1) = (BusMatrix::default(), Bus::default());
    matrix.output(APB1).to(&apb1);
    drop((matrix, apb1));
}

#[test]
fn middleware_of_two_memory_systems_share_a_bus() {
    let (cpu, timer) = (Master::default(), Timer::default());
    let (neutral, other) = (Guard::default(), OtherGuard::default());
    let apb1 = Bus::new();
    apb1.input(cpu.port(CorePort::SAhb))
        .with(other.middleware());
    apb1.output(TIM6).with(neutral.middleware()).to(&timer);
    let parts = [cpu.part(), timer.part(), neutral.part(), other.part()].map(|p| &**p);
    let paths = build(&parts, &[("apb1", apb1.state())]).unwrap();
    let list = paths
        .list(port(cpu.port(CorePort::SAhb)), TIM6.start)
        .unwrap();
    assert_eq!(
        list.steps,
        [Step::of(other.middleware()), Step::of(neutral.middleware())],
        "both, in path order"
    );
}

#[test]
fn a_nested_interconnect_decodes_inside_its_output_and_enters_through_its_input() {
    let (cpu, dma, guard) = (Master::default(), Dma::default(), Guard::default());
    let (a, b, c) = (Timer::default(), Timer::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    let apb1 = Bus::new();
    apb1.input(dma.port(DmaPort::P0));
    let upstream = apb1.input(&matrix).with(guard.middleware());
    matrix.output(0x1000..0x2000).to(&apb1);
    apb1.output(0x0800..0x1400).to(&a).from([upstream]);
    apb1.output(0x1800..0x1C00).to(&b);
    apb1.output(0x3000..0x3400).to(&c);
    let parts = [
        cpu.part(),
        dma.part(),
        guard.part(),
        a.part(),
        b.part(),
        c.part(),
    ];
    let interconnects = [("matrix", matrix.state()), ("apb1", apb1.state())];
    let paths = build(&parts.map(|p| &**p), &interconnects).unwrap();
    let s_ahb = port(cpu.port(CorePort::SAhb));
    assert_eq!(
        paths.ranges(s_ahb),
        [0x1000..0x1400, 0x1800..0x1C00],
        "inside the matrix's output only"
    );
    let list = paths.list(s_ahb, 0x1000).unwrap();
    assert_eq!(
        list.steps,
        [Step::of(guard.middleware())],
        "the upstream input's"
    );
    assert_eq!(
        list.base, 0x0800,
        "the target's offset 0 stays its output's start"
    );
    assert_eq!(
        paths.ranges(port(dma.port(DmaPort::P0))),
        [0x1800..0x1C00, 0x3000..0x3400],
        "the direct input doesn't reach `a`"
    );
}

#[test]
fn an_interconnect_entered_from_one_no_input_names_reaches_only_outputs_without_from() {
    const B: Range<u32> = 0x400..0x800;
    let (cpu, dma, a, b) = (
        Master::default(),
        Dma::default(),
        Timer::default(),
        Timer::default(),
    );
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    let apb1 = Bus::new();
    let direct = apb1.input(dma.port(DmaPort::P0));
    matrix.output(0x0..0x1000).to(&apb1);
    apb1.output(0x0..0x400).to(&a).from([direct]);
    apb1.output(B).to(&b);
    let parts = [cpu.part(), dma.part(), a.part(), b.part()].map(|p| &**p);
    let interconnects = [("matrix", matrix.state()), ("apb1", apb1.state())];
    let paths = build(&parts, &interconnects).unwrap();
    assert_eq!(paths.ranges(port(cpu.port(CorePort::SAhb))), [B]);
}

#[test]
fn interconnects_that_lead_to_each_other_are_refused() {
    let cpu = Master::default();
    let (matrix, apb1) = (BusMatrix::new(), Bus::new());
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(0x0..0x1000).to(&apb1);
    apb1.output(0x0..0x1000).to(&matrix);
    let interconnects = [("matrix", matrix.state()), ("apb1", apb1.state())];
    let error = build(&[cpu.part()], &interconnects).unwrap_err();
    assert_eq!(error, BuildError::InterconnectCycle("matrix".to_owned()));
}

#[test]
fn an_output_that_lists_another_interconnects_input_is_refused() {
    let (cpu, timer) = (Master::default(), Timer::default());
    let (matrix, apb1) = (BusMatrix::new(), Bus::new());
    let foreign = matrix.input(cpu.port(CorePort::SAhb));
    apb1.output(TIM6).to(&timer).from([foreign]);
    let interconnects = [("matrix", matrix.state()), ("apb1", apb1.state())];
    let error = build(&[cpu.part(), timer.part()], &interconnects).unwrap_err();
    assert_eq!(error, BuildError::ForeignInput("apb1".to_owned()));
}

#[test]
fn every_part_an_interconnect_names_is_part_of_the_description() {
    let unreachable = |part| BuildError::Unreachable {
        from: "matrix".to_owned(),
        part,
    };
    let (cpu, timer, guard, rcc) = (
        Master::default(),
        Timer::default(),
        Guard::default(),
        hclk(),
    );
    let all = [cpu.part(), timer.part(), guard.part(), rcc.part()].map(|p| &**p);
    let without = |part: &PartState| -> Vec<&PartState> {
        all.iter()
            .copied()
            .filter(|p| p.id() != part.id())
            .collect()
    };
    let matrix = BusMatrix::new();
    matrix
        .input(cpu.port(CorePort::SAhb))
        .with(guard.middleware());
    matrix.output(TIM6).to(&timer).clocked_by(rcc.clock());
    let built = |parts: &[&PartState]| build(parts, &[("matrix", matrix.state())]);
    assert!(built(&all).is_ok());
    let cases = [
        (cpu.part(), type_name::<Master>(), "a master port"),
        (guard.part(), type_name::<Guard>(), "a middleware"),
        (rcc.part(), type_name::<FixedClock>(), "a bus clock"),
        (timer.part(), type_name::<Timer>(), "a target"),
    ];
    for (part, kind, what) in cases {
        assert_eq!(
            built(&without(part)).unwrap_err(),
            unreachable(kind),
            "{what}"
        );
    }

    let (matrix, apb1) = (BusMatrix::new(), Bus::new());
    matrix.output(APB1).to(&apb1);
    let error = build(&[], &[("matrix", matrix.state())]).unwrap_err();
    assert_eq!(
        error,
        unreachable(type_name::<Bus>()),
        "a nested interconnect"
    );

    let (upstream, matrix, timer) = (Bus::new(), BusMatrix::new(), Timer::default());
    upstream.output(APB1).to(&matrix);
    matrix.input(&upstream);
    matrix.output(TIM6).to(&timer);
    let error = build(&[timer.part()], &[("matrix", matrix.state())]).unwrap_err();
    assert_eq!(
        error,
        unreachable(type_name::<Bus>()),
        "an upstream interconnect"
    );
}

#[test]
fn two_inputs_from_one_source_are_refused() {
    let duplicate = BuildError::DuplicateInput("matrix".to_owned());
    let (cpu, timer) = (Master::default(), Timer::default());
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(TIM6).to(&timer);
    let error = build(&[cpu.part(), timer.part()], &[("matrix", matrix.state())]);
    assert_eq!(error.unwrap_err(), duplicate, "one master port twice");

    let (upstream, matrix) = (Bus::new(), BusMatrix::new());
    upstream.output(APB1).to(&matrix);
    matrix.input(&upstream);
    matrix.input(&upstream);
    let interconnects = [("upstream", upstream.state()), ("matrix", matrix.state())];
    let error = build(&[], &interconnects).unwrap_err();
    assert_eq!(error, duplicate, "one interconnect twice");
}

#[test]
fn an_input_from_an_interconnect_that_leads_elsewhere_is_refused() {
    let (cpu, timer) = (Master::default(), Timer::default());
    let (upstream, apb1) = (BusMatrix::new(), Bus::new());
    upstream.input(cpu.port(CorePort::SAhb));
    upstream.output(TIM6).to(&timer);
    apb1.input(&upstream);
    let interconnects = [("upstream", upstream.state()), ("apb1", apb1.state())];
    let error = build(&[cpu.part(), timer.part()], &interconnects).unwrap_err();
    assert_eq!(error, BuildError::OrphanInput("apb1".to_owned()));
}

#[test]
fn handles_show_their_place() {
    let (matrix, apb1, cpu) = (BusMatrix::new(), Bus::new(), Master::default());
    let input = matrix.input(cpu.port(CorePort::SAhb));
    assert_eq!(format!("{input:?}"), "BusInput { index: 0 }");
    let output = matrix.output(0x10..0x20);
    assert_eq!(format!("{output:?}"), "BusOutput { range: 16..32, .. }");
    assert_eq!(
        format!("{:?}", output.to(&apb1)),
        "BusOutputTo { index: 0 }"
    );
    assert_eq!(format!("{matrix:?}"), "BusMatrix { inputs: 1, outputs: 1 }");
    assert_eq!(format!("{apb1:?}"), "Bus { inputs: 0, outputs: 0 }");
    let upstream = matrix.input(&apb1);
    assert_eq!(format!("{upstream:?}"), "BusInput { index: 1 }");
}

/// A master that issues through the kept `bus` parameter (`ModelDef::BUS_MASTER`), with one master port: the test
/// model of the interim rule that such a master's ports count as attached, which needs the parameter
/// (`DV3-test-model-bus`).
#[sim_regs_macro::model]
pub mod mover {
    use sim_periph::middleware::MasterPorts;
    use sim_periph::{Bus, Level, Sampled, State};

    /// The mover.
    pub struct Mover {}

    struct Model {
        pub line: Sampled<Level>,
        moves: State<u32>,
    }

    impl Model {
        #[on(line)]
        fn moved(&mut self, bus: &mut dyn Bus) {
            let _ = bus;
            *self.moves += 1;
        }
    }

    impl MasterPorts for Model {
        type Port = ();
    }
}

#[test]
fn unconnected_lists_an_unattached_bus_master_port() {
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        matrix: BusMatrix,
        dma: Dma,
        cache: Cache,
        mover: mover::Mover,
    }
    let (cpu, hclk) = core_and_clock();
    let (matrix, dma, cache, mover) = (
        BusMatrix::new(),
        Dma::default(),
        Cache::default(),
        mover::Mover::default(),
    );
    matrix.input(dma.port(DmaPort::P0));
    let board = Board {
        cpu,
        hclk,
        matrix,
        dma,
        cache,
        mover,
    };
    let machine = Machine::build(&board).unwrap();
    let ours = ["dma", "cache", "mover"];
    let listed: Vec<_> = (machine.unconnected().iter())
        .filter(|(part, _)| ours.contains(&part.as_str()))
        .map(|(part, port)| (part.as_str(), *port))
        .collect();
    assert_eq!(
        listed,
        [
            ("dma", "P1"),
            ("cache", ""),
            ("mover", "line"),
            ("mover", "")
        ],
        "the attached port isn't listed, a `()` port is listed by its part's name alone, and the port of a master \
         that issues through the kept `bus` is listed as any port"
    );
}

/// A master with three numbered master ports.
#[sim_regs_macro::model]
pub mod lanes {
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::PortNumber;

    /// The master.
    pub struct Lanes {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = PortNumber<0, 2>;
    }
}

#[test]
fn a_numbered_master_port_group_is_listed_once() {
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        matrix: BusMatrix,
        open: lanes::Lanes,
        attached: lanes::Lanes,
    }
    let (cpu, hclk) = core_and_clock();
    let (matrix, open, attached) = (
        BusMatrix::new(),
        lanes::Lanes::default(),
        lanes::Lanes::default(),
    );
    let lane = |n| sim_periph::model::PortNumber::<0, 2>::from_index(n).unwrap();
    matrix.input(open.port(lane(0)));
    for n in 0..3 {
        matrix.input(attached.port(lane(n)));
    }
    let board = Board {
        cpu,
        hclk,
        matrix,
        open,
        attached,
    };
    let machine = Machine::build(&board).unwrap();
    let listed: Vec<_> = (machine.unconnected().iter())
        .filter(|(part, _)| part == "open" || part == "attached")
        .map(|(part, port)| (part.as_str(), *port))
        .collect();
    assert_eq!(
        listed,
        [("open", "")],
        "two open ports of one group: one entry; every port attached: none"
    );
}
