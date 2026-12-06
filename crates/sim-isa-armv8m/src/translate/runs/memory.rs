//! Byte and halfword accesses at the edges of the RAM and the flash, LDRD and STRD faulting on their second word, and
//! TBB and TBH with their tables in the flash and in the RAM. The RAM's bytes are their offsets' low bytes plus 0x80;
//! the flash's last bytes 0xF1 to 0xFF (`super::memory`).

use sim::RunEnd;
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::memory::{Flash, Ram};

use super::{B_SELF, CODE, CODE_SIZE, Field, RAM, RAM_SIZE, core, core_on, first_block, read};
use crate::translate::tests::{Memories, flash, ram};

/// `LDRB r0, [r1]`, `LDRH r0, [r1]` [DDI0553 rB.z §C2.4.81 p.675, §C2.4.90 p.690], `LDRSB r0, [r1, r2]`,
/// `LDRSH r0, [r1, r2]` [DDI0553 rB.z §C2.4.96 p.702, §C2.4.100 p.709], with r2 0.
const LDRB: u16 = 0x7808;
const LDRH: u16 = 0x8808;
const LDRSB: u16 = 0x5688;
const LDRSH: u16 = 0x5E88;
/// `STRB r0, [r1]`, `STRH r0, [r1]` [DDI0553 rB.z §C2.4.226 p.916, §C2.4.233 p.930].
const STRB: u16 = 0x7008;
const STRH: u16 = 0x8008;

/// The end of a run of `load` at the address `at`, and r0 after it, which starts 0x1234.
fn loaded(load: u16, at: u32) -> (RunEnd, u32) {
    let regs = [
        (access!(r[0]), 0x1234),
        (access!(r[1]), at),
        (access!(r[2]), 0),
    ];
    let mut core = core(&[load, B_SELF], &regs);
    let end = first_block(&mut core);
    (end, core.state.r[0])
}

/// A fault of a read at `addr` at the program's first instruction.
const fn read_fault(addr: u32) -> RunEnd {
    RunEnd::Fault {
        pc: CODE,
        fault: Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Read,
        },
    }
}

/// The last byte and halfword of the RAM and the flash load; one byte further, the access leaves the region and
/// faults, r0 unchanged. Below the RAM nothing is mapped. A halfword at a region's last byte faults too.
#[test]
fn a_byte_or_halfword_at_the_edge_of_a_region_loads_and_one_past_faults() {
    let (ram_end, code_end) = (RAM + RAM_SIZE, CODE + CODE_SIZE);
    let done = RunEnd::BudgetSpent;
    for (load, at, expected) in [
        (LDRB, RAM, (done, 0x80)),
        (LDRB, ram_end - 1, (done, 0x7F)),
        (LDRB, ram_end, (read_fault(ram_end), 0x1234)),
        (LDRB, RAM - 1, (read_fault(RAM - 1), 0x1234)),
        (LDRH, ram_end - 2, (done, 0x7F7E)),
        (LDRH, ram_end - 1, (read_fault(ram_end - 1), 0x1234)),
        (LDRSB, ram_end - 1, (done, 0x7F)),
        (LDRSB, RAM + 0x7F, (done, 0xFFFF_FFFF)),
        (LDRSH, ram_end - 2, (done, 0x7F7E)),
        (LDRSH, RAM + 0x7E, (done, 0xFFFF_FFFE)),
        (LDRSH, ram_end - 1, (read_fault(ram_end - 1), 0x1234)),
        (LDRB, code_end - 1, (done, 0xFF)),
        (LDRB, code_end, (read_fault(code_end), 0x1234)),
        (LDRH, code_end - 2, (done, 0xFFFE)),
        (LDRH, code_end - 1, (read_fault(code_end - 1), 0x1234)),
        (LDRSH, code_end - 2, (done, 0xFFFF_FFFE)),
        (LDRSB, code_end - 1, (done, 0xFFFF_FFFF)),
    ] {
        assert_eq!(loaded(load, at), expected, "{load:#06x} at {at:#010x}");
    }
}

/// The last byte and halfword of the RAM store the low bytes of r0, `0x1234_5678`, and nothing else; one byte
/// further, the store writes the halfword's first byte, the RAM's last, then faults at its second.
#[test]
fn a_byte_or_halfword_store_at_the_edge_of_the_ram_stores_and_one_past_faults() {
    let ram_end = RAM + RAM_SIZE;
    for (store, at, width, stored) in [
        (STRB, ram_end - 1, Width::W8, 0x78),
        (STRH, ram_end - 2, Width::W16, 0x5678),
    ] {
        let mut core = core(
            &[store, B_SELF],
            &[(access!(r[0]), 0x1234_5678), (access!(r[1]), at)],
        );
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
        let memory = core.bus();
        assert_eq!(read(memory, at, width), Ok(stored));
        assert_eq!(
            read(memory, at - 1, Width::W8),
            Ok((at - 1 - RAM + 0x80) & 0xFF)
        );
    }
    let at = ram_end - 1;
    let mut core = core(
        &[STRH, B_SELF],
        &[(access!(r[0]), 0x1234_5678), (access!(r[1]), at)],
    );
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: at,
        access: AccessKind::Write,
    };
    assert_eq!(first_block(&mut core), RunEnd::Fault { pc: CODE, fault });
    // The first byte of the halfword is the RAM's last, stored before the second faults.
    assert_eq!(read(core.bus(), at, Width::W8), Ok(0x78));
}

/// `LDRD r0, r1, [r2]` and `STRD r0, r1, [r2]` [DDI0553 rB.z §C2.4.85 p.683, §C2.4.229 p.922].
const LDRD: [u16; 2] = [0xE9D2, 0x0100];
const STRD: [u16; 2] = [0xE9C2, 0x0100];

/// LDRD of the RAM's last two words loads both; one word further, its second word faults and it writes no
/// register, charging nothing.
#[test]
fn ldrd_loads_two_words_and_its_second_faulting_writes_no_register() {
    let regs = [
        (access!(r[0]), 1),
        (access!(r[1]), 2),
        (access!(r[2]), RAM + RAM_SIZE - 8),
    ];
    let mut core = core(&[LDRD[0], LDRD[1], B_SELF], &regs);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(
        (core.state.r[0], core.state.r[1]),
        (0x7B7A_7978, 0x7F7E_7D7C)
    );
    // LDRD 7, B 20 and its refill 100.
    assert_eq!(core.budget.now().get(), 127);
    let at = RAM + RAM_SIZE - 4;
    let mut core = self::core(
        &[LDRD[0], LDRD[1], B_SELF],
        &[(access!(r[0]), 1), (access!(r[1]), 2), (access!(r[2]), at)],
    );
    assert_eq!(first_block(&mut core), read_fault(at + 4));
    assert_eq!((core.state.r[0], core.state.r[1]), (1, 2));
    assert_eq!((core.state.pc, core.budget.now().get()), (CODE, 0));
}

/// STRD whose second word faults has stored its first, as a store multiple does: the stores before the fault stay.
#[test]
fn strd_whose_second_word_faults_keeps_its_first() {
    let at = RAM + RAM_SIZE - 4;
    let regs = [
        (access!(r[0]), 0x1111_1111),
        (access!(r[1]), 0x2222_2222),
        (access!(r[2]), at),
    ];
    let mut core = core(&[STRD[0], STRD[1], B_SELF], &regs);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: at + 4,
        access: AccessKind::Write,
    };
    assert_eq!(first_block(&mut core), RunEnd::Fault { pc: CODE, fault });
    let memory = core.bus();
    assert_eq!(read(memory, at, Width::W32), Ok(0x1111_1111));
    assert_eq!((core.state.pc, core.budget.now().get()), (CODE, 0));
}

/// The base of the second RAM of [`WithSecond`]: a window beside the flash and the RAM.
const SECOND: u32 = 0x3000_0000;

/// The test chip with a second RAM of 16 bytes, smaller than the RAM, at [`SECOND`].
#[derive(Clone, Debug, PartialEq)]
struct WithSecond {
    code: Flash<CODE_SIZE>,
    ram: Ram<RAM_SIZE>,
    second: Ram<16>,
}

impl Chip for WithSecond {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.code, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
        Target {
            base: SECOND,
            shape: Shape::of::<Ram<16>>(),
            read: |m, view, access| sim::memory::read(&mut m.second, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.second, view, access, value),
        },
    ];
}

/// The test chip with a flash of twice the RAM's size, larger than every RAM.
struct BigFlash;

impl Chip for BigFlash {
    type State = Memories<{ 2 * RAM_SIZE }>;
    const TARGETS: &'static [Target<Memories<{ 2 * RAM_SIZE }>>] =
        &[flash::<{ 2 * RAM_SIZE }>(), ram::<{ 2 * RAM_SIZE }>()];
}

/// `bus` with `program` at the flash's start.
fn with_program<C: Chip>(mut bus: Bus<C>, program: &[u16]) -> Bus<C> {
    let bytes: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    bus.view_mut(CODE).expect("the flash has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus
}

/// `LDRSB r0, [r1]` and `LDRSH r0, [r1]` (T1, F991 0000 and F9B1 0000) from a second RAM, smaller than the first: the
/// byte 0x80 and the halfword 0x8000, sign-extended, `0xFFFF_FF80` and `0xFFFF_8000` [DDI0553 rB.z §C2.4.94 p.698,
/// §C2.4.98 p.705].
#[test]
fn a_signed_load_from_another_read_write_region_sign_extends() {
    let mut bytes = [0; 16];
    (bytes[0], bytes[3]) = (0x80, 0x80);
    for (load, at, expected) in [
        ([0xF991, 0x0000], SECOND, 0xFFFF_FF80),
        ([0xF9B1, 0x0000], SECOND + 2, 0xFFFF_8000),
    ] {
        let program = [load[0], load[1], B_SELF];
        let state = WithSecond {
            code: Flash,
            ram: Ram,
            second: Ram,
        };
        let mut bus = with_program(Bus::<WithSecond>::new(state), &program);
        bus.view_mut(SECOND)
            .expect("the second RAM has a view")
            .copy_from_slice(&bytes);
        let mut core = core_on(bus, &[(access!(r[1]), at)]);
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{load:04x?}");
        assert_eq!(core.state.r[0], expected, "{load:04x?}");
    }
}

/// `STR r0, [r1]` (T1) [DDI0553 rB.z §C2.4.224 p.911] into a flash larger than every RAM completes and writes nothing:
/// the flash keeps its bytes under a write (sim-model-bench's `Flash`).
#[test]
fn a_store_into_a_flash_larger_than_the_ram_writes_nothing() {
    let program = [0x6008, B_SELF];
    let at = CODE + 2 * RAM_SIZE - 0x100;
    let state = Memories {
        code: Flash,
        ram: Ram,
    };
    let bus = with_program(Bus::<BigFlash>::new(state), &program);
    let mut core = core_on(bus, &[(access!(r[0]), 0x1234_5678), (access!(r[1]), at)]);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(read(core.bus(), at, Width::W32), Ok(0));
}

/// The core of `program` with the registers `regs`, each UNPREDICTABLE case executed: the Cortex-M33's resolution of
/// a writeback into a transfer register [100230 r1p0-08 §C.11 p.126-127].
fn executing(
    program: &[u16],
    regs: &[(Field, u32)],
) -> sim_engine::Core<crate::Armv8m, Bus<Memories>> {
    let mut core = core(program, regs);
    core.isa = super::isa_with(true, |_| crate::Resolution::Execute);
    core
}

/// LDRD with writeback into a transfer register, executed: the base takes the loaded value, not the offset address
/// [100230 r1p0-08 §C.11 p.126]. `LDRD r2, r3, [r2, #8]!` and `LDRD r2, r3, [r3, #8]!` [DDI0553 rB.z §C2.4.85
/// p.683] of the base `RAM + 0x100`: the words at `+0x108` and `+0x10C`, `0x8B8A_8988` and `0x8F8E_8D8C`.
#[test]
fn ldrd_with_writeback_into_a_transfer_register_loads_it() {
    let (first, second) = (0x8B8A_8988, 0x8F8E_8D8C);
    for (code, base) in [
        ([0xE9F2, 0x2302], access!(r[2])),
        ([0xE9F3, 0x2302], access!(r[3])),
    ] {
        let mut core = executing(&[code[0], code[1], B_SELF], &[(base, RAM + 0x100)]);
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{code:04x?}");
        assert_eq!((core.state.r[2], core.state.r[3]), (first, second));
        // LDRD 7, B 20 and its refill 100.
        assert_eq!(core.budget.now().get(), 127, "{code:04x?}");
    }
}

/// STRD with writeback into a transfer register, executed: the base stored with its initial value, then the
/// writeback [100230 r1p0-08 §C.11 p.127]. `STRD r2, r3, [r2, #8]!` [DDI0553 rB.z §C2.4.229 p.922] of the base
/// `RAM + 0x100`.
#[test]
fn strd_with_writeback_into_a_transfer_register_stores_its_initial_value() {
    let regs = [(access!(r[2]), RAM + 0x100), (access!(r[3]), 0x3333_3333)];
    let mut core = executing(&[0xE9E2, 0x2302, B_SELF], &regs);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    let memory = core.bus();
    assert_eq!(read(memory, RAM + 0x108, Width::W32), Ok(RAM + 0x100));
    assert_eq!(read(memory, RAM + 0x10C, Width::W32), Ok(0x3333_3333));
    assert_eq!(core.state.r[2], RAM + 0x108);
    // STRD 9, B 20 and its refill 100.
    assert_eq!(core.budget.now().get(), 129);
}

/// `TBB [pc, r0]`, `TBB [r1, r0]`, `TBH [pc, r0, LSL #1]`, `TBH [r1, r0, LSL #1]` [DDI0553 rB.z §C2.4.249 p.957]:
/// the pc is the instruction's address plus 4, the branch to it plus twice the table's entry.
const TBB_PC: [u16; 2] = [0xE8DF, 0xF000];
const TBB_R1: [u16; 2] = [0xE8D1, 0xF000];
const TBH_PC: [u16; 2] = [0xE8DF, 0xF010];
const TBH_R1: [u16; 2] = [0xE8D1, 0xF010];

/// The pc after the table branch `branch`, followed by the halfwords `table`, with r0 `index` and r1 `RAM + 0x20`.
fn branched(branch: [u16; 2], table: &[u16], index: u32) -> u32 {
    let mut program = vec![branch[0], branch[1]];
    program.extend(table);
    let mut core = core(
        &program,
        &[(access!(r[0]), index), (access!(r[1]), RAM + 0x20)],
    );
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    // The table branch 21 and the refill 100.
    assert_eq!(core.budget.now().get(), 121, "{branch:04x?}");
    core.state.pc
}

/// A table in the flash, after the instruction, and one in the RAM: TBB's entries are bytes, TBH's halfwords.
#[test]
fn a_table_branch_adds_twice_its_entry_to_the_pc() {
    // The bytes 2 and 3, little-endian; the halfwords 4 and 5.
    let (bytes, halfwords) = ([0x0302], [4, 5]);
    assert_eq!(branched(TBB_PC, &bytes, 0), CODE + 4 + 4);
    assert_eq!(branched(TBB_PC, &bytes, 1), CODE + 4 + 6);
    assert_eq!(branched(TBH_PC, &halfwords, 0), CODE + 4 + 8);
    assert_eq!(branched(TBH_PC, &halfwords, 1), CODE + 4 + 10);
    // The RAM's byte at 0x21 is 0xA1; its halfword at 0x22 is 0xA3A2.
    assert_eq!(branched(TBB_R1, &[], 1), CODE + 4 + 2 * 0xA1);
    assert_eq!(branched(TBH_R1, &[], 1), CODE + 4 + 2 * 0xA3A2);
}
