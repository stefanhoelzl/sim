//! Every form of an access (specs/planned/memory-access/slow-path.md, "Tests that decide done"), its width, its
//! direction, and its alignment, by guest code on recording targets: the transfers a target sees and their instant, the
//! value, and the fault, aligned and at each misalignment, in Normal memory, in Device memory, and from Normal into
//! Device memory; the faults of the route and of a target; and a store that changes translated code.
//!
//! The transfers and the faults follow DDI0553 rB.z: an aligned access is one; an unaligned one to Device memory, and
//! one that must be aligned, is UNALIGNED [§E2.1.419 p.2088 lines 40-47]; another is made in ascending address order,
//! what comes before a fault done [§E2.1.302 p.2046 lines 20-24, 39-43] [§B7.6 p.228 RWCVX]. Device memory is address
//! bits 31:29 0b010 [§E2.1.101 p.1960-1961]. The instants are worked out by hand from the test's costs (main.rs,
//! `cost`) at 160 MHz, 6 250 ps a cycle.

use sim::memory::{Access, Bus, BusFault, CallbackRange, MemoryView, Shape, Target, View, Width};
use sim::time::{CycleAt, Instant};
use sim::{AccessKind, Fault, FaultKind};
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::stats;
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, CODE, RAM, clock, isa, run};

/// A form of an access, by an instruction that makes one: its halfwords, the second 0 for a 16-bit one, with r1 the
/// register it loads or stores and r2 its base.
#[derive(Clone, Copy, Debug)]
struct Form {
    code: [u16; 2],
    width: Width,
    access: AccessKind,
    natural: bool,
}

/// `LDRB r1, [r2]` (T1, §C2.4.81).
const LDRB: Form = Form {
    code: [0x7811, 0],
    width: Width::W8,
    access: AccessKind::Read,
    natural: false,
};
/// `STRB r1, [r2]` (T1, §C2.4.226).
const STRB: Form = Form {
    code: [0x7011, 0],
    access: AccessKind::Write,
    ..LDRB
};
/// `LDRH r1, [r2]` (T1, §C2.4.90).
const LDRH: Form = Form {
    code: [0x8811, 0],
    width: Width::W16,
    ..LDRB
};
/// `STRH r1, [r2]` (T1, §C2.4.233).
const STRH: Form = Form {
    code: [0x8011, 0],
    width: Width::W16,
    ..STRB
};
/// `LDR r1, [r2]` (T1, §C2.4.78).
const LDR: Form = Form {
    code: [0x6811, 0],
    width: Width::W32,
    ..LDRB
};
/// `STR r1, [r2]` (T1, §C2.4.224).
const STR: Form = Form {
    code: [0x6011, 0],
    width: Width::W32,
    ..STRB
};
/// `LDAH r1, [r2]` (T1, §C2.4.73).
const LDAH: Form = Form {
    code: [0xE8D2, 0x1F9F],
    natural: true,
    ..LDRH
};
/// `STLH r1, [r2]` (T1, §C2.4.221).
const STLH: Form = Form {
    code: [0xE8C2, 0x1F9F],
    natural: true,
    ..STRH
};
/// `LDA r1, [r2]` (T1, §C2.4.68).
const LDA: Form = Form {
    code: [0xE8D2, 0x1FAF],
    natural: true,
    ..LDR
};
/// `STL r1, [r2]` (T1, §C2.4.216).
const STL: Form = Form {
    code: [0xE8C2, 0x1FAF],
    natural: true,
    ..STR
};

/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;
const CHIP_CODE: u32 = 0x100;
const WINDOW: u32 = 0x100;
/// The recorder in Normal memory.
const NORMAL: u32 = 0x2000_0000;
/// The recorder at the start of Device memory.
const DEVICE: u32 = 0x4000_0000;
/// The recorders' bases: in Normal memory, at its end, and at the start of Device memory.
const BASES: [u32; 3] = [NORMAL, DEVICE - WINDOW, DEVICE];

/// What the recorders saw: the address of the access, its width and its instant, and a write's value.
type Seen = (u32, Width, Instant, Option<u32>);

/// The test chip: the code in a flash at `CODE`, and the three recorders; the address at which one faults, if any.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    code: Flash<CHIP_CODE>,
    seen: Vec<Seen>,
    faults_at: Option<u32>,
}

/// The byte a recorder answers at `addr`.
const fn byte(addr: u32) -> u32 {
    0x90 + (addr & 0xF)
}

impl Chip {
    fn record(&mut self, addr: u32, access: Access, value: Option<u32>) -> Result<(), BusFault> {
        let seen = (addr, access.width(), access.instant(), value);
        self.seen.push(seen);
        if self.faults_at == Some(addr) {
            Err(BusFault::new())
        } else {
            Ok(())
        }
    }

    /// A read of recorder `K`: the bytes of [`byte`], little-endian, with ones above the width, which the path drops.
    fn read<const K: usize>(
        &mut self,
        view: &mut View<'_>,
        access: Access,
    ) -> Result<u32, BusFault> {
        sim::memory::read(&mut Recorder::<K>(self), view, access)
    }

    fn write<const K: usize>(
        &mut self,
        view: &mut View<'_>,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        sim::memory::write(&mut Recorder::<K>(self), view, access, value)
    }
}

/// Recorder `K` over the chip's state: one callback range both ways over its window, no bytes.
struct Recorder<'a, const K: usize>(&'a mut Chip);

impl<const K: usize> MemoryView for Recorder<'_, K> {
    const SIZE: u32 = WINDOW;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: WINDOW,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let addr = BASES[K] + access.offset();
        let bytes = access.width().bytes();
        let above = u32::MAX.checked_shl(8 * bytes).unwrap_or(0);
        let value = (0..bytes).fold(above, |value, k| value | byte(addr + k) << (8 * k));
        self.0.record(addr, access, None).map(|()| value)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.0
            .record(BASES[K] + access.offset(), access, Some(value))
    }
}

/// The target of recorder `K`.
const fn recorder<const K: usize>() -> Target<Chip> {
    Target {
        base: BASES[K],
        shape: Shape::of::<Recorder<'static, K>>(),
        read: Chip::read::<K>,
        write: Chip::write::<K>,
    }
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: CODE,
        shape: Shape::of::<Flash<CHIP_CODE>>(),
        read: |c, view, access| sim::memory::read(&mut c.code, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.code, view, access, value),
    },
    recorder::<0>(),
    recorder::<1>(),
    recorder::<2>(),
];

/// Executable RAM, the code of the stores into it.
const CODE_IN_RAM: &[Target<Ram<WINDOW>>] = &[Target {
    base: RAM,
    shape: Shape::of::<Ram<WINDOW>>(),
    read: sim::memory::read,
    write: sim::memory::write,
}];

/// Sorted and apart, checked at compile time, of the test chips: each base and size a multiple of 4.
#[test]
fn the_chips_descriptions_are_sorted_and_their_ends_are_even() {
    let sorted = CHIP
        .windows(2)
        .all(|w| w[0].base + w[0].shape.size() <= w[1].base);
    assert!(sorted);
    let windows = CHIP.iter().map(|t| (t.base, t.shape.size()));
    for (base, size) in windows.chain(CODE_IN_RAM.iter().map(|t| (t.base, t.shape.size()))) {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's and each
/// recorder's, and the code's RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<CHIP_CODE>>(),
            Shape::of::<Recorder<'static, 0>>(),
            Shape::of::<Recorder<'static, 1>>(),
            Shape::of::<Recorder<'static, 2>>()
        ]
    );
    assert_eq!(CODE_IN_RAM[0].shape, Shape::of::<Ram<WINDOW>>());
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// The chip of the code's RAM.
struct CodeInRam;

impl sim::memory::Chip for CodeInRam {
    type State = Ram<WINDOW>;
    const TARGETS: &'static [Target<Ram<WINDOW>>] = CODE_IN_RAM;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(
    each_access_takes_its_window_s_route = CHIP,
    each_access_takes_its_route_to_the_code_s_ram = CODE_IN_RAM,
);

/// The bytes of `code`, zero after it, `size` of them.
fn bytes(code: &[u16], size: u32) -> Vec<u8> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(size as usize, 0);
    bytes
}

/// A core in Thumb state at `pc` of `bus`, r1 `value` and r2 `addr`.
fn core<C: sim::memory::Chip>(bus: Bus<C>, pc: u32, value: u32, addr: u32) -> Core<Armv8m, Bus<C>> {
    let mut state = Armv8mState {
        t: 1,
        pc,
        ..Armv8mState::default()
    };
    (state.r[1], state.r[2]) = (value, addr);
    Core::new(
        isa(48),
        state,
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// The halfwords of `form`'s instruction.
fn instruction(form: Form) -> impl Iterator<Item = u16> {
    form.code.into_iter().take_while(|&h| h != 0)
}

/// The program of `form`: `MOVS r0, #1` (T1, §C2.4.119), Alu 1, so that the access is at cycle 1; the access; `B .`.
fn program(form: Form) -> Vec<u16> {
    [0x2001]
        .into_iter()
        .chain(instruction(form))
        .chain([B_SELF])
        .collect()
}

/// The naturally aligned transfers of the access of `width` at `addr`, in ascending order: one of an aligned access,
/// else its bytes and halfwords.
fn split(addr: u32, width: Width) -> Vec<(u32, Width)> {
    match (width, addr % 4) {
        (Width::W8, _) | (Width::W16, 0 | 2) | (Width::W32, 0) => vec![(addr, width)],
        (Width::W16, _) => vec![(addr, Width::W8), (addr + 1, Width::W8)],
        (_, 2) => vec![(addr, Width::W16), (addr + 2, Width::W16)],
        _ => vec![
            (addr, Width::W8),
            (addr + 1, Width::W16),
            (addr + 3, Width::W8),
        ],
    }
}

/// Whether one recorder holds the transfer of `width` at `addr`.
fn held(addr: u32, width: Width) -> bool {
    BASES
        .iter()
        .any(|&base| base <= addr && addr + width.bytes() <= base + WINDOW)
}

/// What the access of `form` at `addr` gives: the transfers the recorders see, and the fault that ends it, if any.
/// `faults_at` is the address at which a recorder answers a bus fault.
fn expected(
    form: Form,
    addr: u32,
    faults_at: Option<u32>,
) -> (Vec<(u32, Width)>, Option<FaultKind>) {
    let unaligned = !addr.is_multiple_of(form.width.bytes());
    if form.natural && unaligned {
        return (Vec::new(), Some(FaultKind::Unaligned));
    }
    let mut seen = Vec::new();
    for (at, width) in split(addr, form.width) {
        if unaligned && at >> 29 == 0b010 {
            return (seen, Some(FaultKind::Unaligned));
        }
        if !held(at, width) {
            return (seen, Some(FaultKind::Bus));
        }
        seen.push((at, width));
        if faults_at == Some(at) {
            return (seen, Some(FaultKind::Bus));
        }
    }
    (seen, None)
}

/// r1 before the access, and what a store writes of it.
const VALUE: u32 = 0xA1B2_C3D4;

/// The run of `form` at `addr`, with a recorder that faults at `faults_at`: the transfers at cycle 1's edge, each with
/// its bytes of the value, the value loaded, zero-extended, or the fault at the access's address.
fn check_access(
    translator: &mut Translator<Armv8m, Chip>,
    form: Form,
    addr: u32,
    faults_at: Option<u32>,
) {
    let label = format!("{form:?} {addr:#x}");
    let chip = Chip {
        code: Flash,
        seen: Vec::new(),
        faults_at,
    };
    let mut bus = Bus::new(chip);
    bus.view_mut(CODE)
        .expect("the code region has a view")
        .copy_from_slice(&bytes(&program(form), CHIP_CODE));
    let mut core = core(bus, CODE, VALUE, addr);
    let end = run(translator, &mut core, 200);
    let (transfers, fault) = expected(form, addr, faults_at);
    let write = form.access == AccessKind::Write;
    let seen: Vec<Seen> = transfers
        .iter()
        .map(|&(at, width)| {
            let bits = VALUE >> (8 * (at - addr)) & u32::MAX >> (32 - 8 * width.bytes());
            let instant = Instant::from_ps(PERIOD);
            (at, width, instant, write.then_some(bits))
        })
        .collect();
    assert_eq!(core.bus().state().seen, seen, "{label}");
    let expected_end = fault.map_or(RunEnd::BudgetSpent, |kind| RunEnd::Fault {
        pc: CODE + 2,
        fault: Fault {
            kind,
            addr,
            access: form.access,
        },
    });
    assert_eq!(end, expected_end, "{label}");
    let loaded = (0..form.width.bytes()).fold(0, |value, k| value | byte(addr + k) << (8 * k));
    let kept = write || fault.is_some();
    assert_eq!(
        core.state.r[1],
        if kept { VALUE } else { loaded },
        "{label}"
    );
}

/// At every offset from a word boundary in Normal memory: aligned, and each misalignment.
fn check_normal(translator: &mut Translator<Armv8m, Chip>, form: Form) {
    for offset in 0..4 {
        check_access(translator, form, NORMAL + 0x20 + offset, None);
    }
}

/// At every offset from a word boundary in Device memory.
fn check_device(translator: &mut Translator<Armv8m, Chip>, form: Form) {
    for offset in 0..4 {
        check_access(translator, form, DEVICE + 0x20 + offset, None);
    }
}

/// At every offset of the last word before Device memory, into it or not.
fn check_into_device(translator: &mut Translator<Armv8m, Chip>, form: Form) {
    for addr in DEVICE - 4..DEVICE {
        check_access(translator, form, addr, None);
    }
}

/// At every address around the end of a window that no other follows: the route's bus fault, the transfers before it
/// done.
fn check_route_fault(translator: &mut Translator<Armv8m, Chip>, form: Form) {
    for base in [NORMAL, DEVICE] {
        for addr in base + WINDOW - 4..=base + WINDOW {
            check_access(translator, form, addr, None);
        }
    }
}

/// A target's bus fault at the first transfer, and at the last, the transfers before it done.
fn check_target_fault(translator: &mut Translator<Armv8m, Chip>, form: Form) {
    for offset in 0..4 {
        let addr = NORMAL + 0x10 + offset;
        for (at, _) in split(addr, form.width) {
            check_access(translator, form, addr, Some(at));
        }
    }
}

/// The store `form`, NOPs (T1, §C2.4.128) up to 8 bytes, `MOVS r0, #1` (T1, §C2.4.119), and `BKPT #0` (§C2.4.25): the
/// store writes the bytes of this code with `MOVS r0, #2` in it, at every address from which its bytes hold the byte
/// that changes and the form may be. The run stops after the store, and the new code runs.
fn check_code_change(form: Form) {
    let mut translator = Translator::new().expect("the translator builds");
    let mut program: Vec<u16> = instruction(form).collect();
    program.resize(4, 0xBF00);
    program.extend([0x2001, 0xBE00]);
    let mut changed = bytes(&program, WINDOW);
    changed[8] = 2;
    let size = form.width.bytes();
    for offset in (9 - size..=8).filter(|offset| !form.natural || offset % size == 0) {
        let at = offset as usize;
        let value = u32::from_le_bytes(
            changed[at..at + 4]
                .try_into()
                .expect("four bytes at the offset"),
        );
        let mut bus = Bus::<CodeInRam>::new(Ram);
        bus.view_mut(RAM)
            .expect("the RAM has a view")
            .copy_from_slice(&bytes(&program, WINDOW));
        let mut core = core(bus, RAM, value, RAM + offset);
        // A run with no time takes the core's key, so that a flush of the next run is a change of code.
        assert_eq!(run(&mut translator, &mut core, 0), RunEnd::BudgetSpent);
        let flushes = stats(&translator).flushes;
        let end = run(&mut translator, &mut core, 1000);
        let label = format!("{form:?} at {offset}");
        assert_eq!(end, RunEnd::Breakpoint { pc: RAM + 10 }, "{label}");
        assert_eq!(core.state.r[0], 2, "{label}");
        assert!(stats(&translator).flushes > flushes, "{label}");
        let ram = core.bus().view(RAM);
        assert_eq!(ram, Some(&changed[..]), "{label}");
    }
}

/// The check of a form in one setting.
type Check = fn(&mut Translator<Armv8m, Chip>, Form);

fn check(check: Check, form: Form) {
    check(&mut Translator::new().expect("the translator builds"), form);
}

mod transfers {
    use super::check;

    sim_test_support::test_each!(check; [
        normal = crate::forms::check_normal,
        device = crate::forms::check_device,
        into_device = crate::forms::check_into_device,
        route_fault = crate::forms::check_route_fault,
        target_fault = crate::forms::check_target_fault,
    ]; [
        ldrb = crate::forms::LDRB,
        strb = crate::forms::STRB,
        ldrh = crate::forms::LDRH,
        strh = crate::forms::STRH,
        ldr = crate::forms::LDR,
        str = crate::forms::STR,
        ldah = crate::forms::LDAH,
        stlh = crate::forms::STLH,
        lda = crate::forms::LDA,
        stl = crate::forms::STL,
    ]);
}

/// The store `form` into the chip's flash at the first instruction of its own program, translated so marked: the
/// flash answers and keeps its bytes, so the store ends with no fault, the code is unchanged, and the translator
/// flushes nothing (route.md, "Coverage": the covered store of the helper).
fn check_store_over_code_in_flash(form: Form) {
    let mut translator = Translator::new().expect("the translator builds");
    let program = bytes(&program(form), CHIP_CODE);
    let chip = Chip {
        code: Flash,
        seen: Vec::new(),
        faults_at: None,
    };
    let mut bus = Bus::<Chip>::new(chip);
    bus.view_mut(CODE)
        .expect("the code region has a view")
        .copy_from_slice(&program);
    let mut core = core(bus, CODE, VALUE, CODE);
    // A run with no time takes the core's key, so that a flush of the next run is a change of code.
    assert_eq!(run(&mut translator, &mut core, 0), RunEnd::BudgetSpent);
    let flushes = stats(&translator).flushes;
    assert_eq!(run(&mut translator, &mut core, 200), RunEnd::BudgetSpent);
    assert_eq!(stats(&translator).flushes, flushes, "{form:?}");
    assert_eq!(
        core.bus().view(CODE).expect("the code region has a view"),
        &program[..],
        "{form:?}"
    );
    assert_eq!(core.bus().state().seen, [], "{form:?}");
}

mod store_over_code_in_flash {
    use super::{STL, STLH, STR, STRB, STRH, check_store_over_code_in_flash};

    sim_test_support::test_each!(check_store_over_code_in_flash; [
        strb = STRB,
        strh = STRH,
        str = STR,
        stlh = STLH,
        stl = STL,
    ]);
}

mod code_change {
    use super::{STL, STLH, STR, STRB, STRH, check_code_change};

    sim_test_support::test_each!(check_code_change; [
        strb = STRB,
        strh = STRH,
        str = STR,
        stlh = STLH,
        stl = STL,
    ]);
}
