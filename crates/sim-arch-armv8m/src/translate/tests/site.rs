//! The access site (specs/architecture/access-site.md, "The site"; specs/planned/memory-access/fast-path.md at
//! 53b89502d, "The listing check"): the first memory an access may take tested inline, the next ones in its cold path,
//! then the engine's access; a read against its range's end and a write against the block's write limit, each an
//! immediate; the memory's host address from its context word, at an 8-bit displacement where it fits, and its bytes at
//! `[rdx + rcx]`; a store only the read-write memories; an access that may be unaligned no memory of Device memory; and
//! with no memory, the cold path alone. The memories are the test layout's ([`super::layout`]), a RAM and a flash, or a
//! map of the test's own.

use dynasmrt::{DynasmApi as _, dynasm};
use sim::memory::MapAccess;
use sim::{BlockKey, BlockOut, Layout, MapRange};

use super::{
    CODE, Colds, Emitter, FLASH_MEMORY, Flags, RAM_MEMORY, Site, emit_at, layout, options, x64,
};
use crate::translate::decode;
use crate::unpredictable::undefined;

/// `LDR r1, [r2]` (T1, §C2.4.78), `STR r1, [r2]` (T1, §C2.4.224), `LDRH r1, [r2]` (T1, §C2.4.90), `LDRSB r1, [r2, r3]`
/// (T1, §C2.4.98), `LDRB r1, [r2]` (T1, §C2.4.81), `LDA r1, [r2]` (T1, §C2.4.68), `STRB r1, [r2]` (T1, §C2.4.226),
/// `STRH r1, [r2]` (T1, §C2.4.228), each with its second halfword.
const LDR: [u16; 2] = [0x6811, 0];
const STR: [u16; 2] = [0x6011, 0];
const LDRH: [u16; 2] = [0x8811, 0];
const LDRSB: [u16; 2] = [0x56D1, 0];
const LDRB: [u16; 2] = [0x7811, 0];
const LDA: [u16; 2] = [0xE8D2, 0x1FAF];
const STRB: [u16; 2] = [0x7011, 0];
const STRH: [u16; 2] = [0x8011, 0];

/// A read-write memory of Device memory.
const DEVICE_MEMORY: MapRange = MapRange {
    base: 0x4000_0000,
    ..RAM_MEMORY
};

/// The write limits per width (a byte, a halfword, a word) of the RAM the tests set: distinct, each below the RAM's
/// end.
const LIMITS: [u32; 3] = [0x0123, 0x0122, 0x0120];

/// The code of the instruction `hw` alone at the block's start, outside an IT block, in `layout`, no write limit set.
fn code_in(hw: [u16; 2], layout: Layout) -> Vec<u8> {
    let Ok(instance) = decode(hw[0], hw[1]) else {
        panic!("{:04x} {:04x} decodes", hw[0], hw[1]);
    };
    emit_at(&instance, Flags::NONE, 0, layout).1
}

/// The code of the instruction `hw` as [`code_in`]'s, the memories' write limits `limits` set before it.
fn code_with_limits(hw: [u16; 2], layout: Layout, limits: &[[u32; 3]]) -> Vec<u8> {
    let Ok(instance) = decode(hw[0], hw[1]) else {
        panic!("{:04x} {:04x} decodes", hw[0], hw[1]);
    };
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut out = BlockOut::new(layout);
    out.set_write_limits(limits);
    let mut cold = Colds::new();
    let mut x = Emitter::new(&mut out, &mut cold, key, options(undefined));
    let site = Site {
        pc: CODE,
        next: CODE + 4,
        live: Flags::NONE,
        cycles: 0,
        cost: 1,
        refill: 2,
        exception: 3,
    };
    x.instruction(instance.word(), instance.emit(), &instance.effects(), &site);
    x.end(CODE + 4, 1);
    x.into_out()
        .finish()
        .expect("the instruction's code assembles")
        .collect()
}

/// The layout of the tests with the memories `map`.
fn with_map(map: &[MapRange]) -> Layout {
    Layout {
        map: map.to_vec(),
        ..layout()
    }
}

/// Where `needle` first occurs in `code`.
fn find(code: &[u8], needle: &[u8]) -> Option<usize> {
    code.windows(needle.len()).position(|w| w == needle)
}

/// The bytes of an access of the limit `w` (0 a byte, 1 a halfword, 2 a word).
const fn bytes(w: usize) -> u32 {
    1 << w
}

/// A read's test of `memory` for an access of the limit `w`: `lea ecx, [rax - base]; cmp ecx, len - bytes` with an
/// imm32, and the opcode of `ja` rel32 (0F 87).
fn read_test(memory: MapRange, w: usize) -> Vec<u8> {
    let base = memory.base.wrapping_neg().cast_signed();
    let last = (memory.len - bytes(w)).cast_signed();
    let mut code = x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + base] ; cmp ecx, DWORD last));
    code.extend([0x0F, 0x87]);
    code
}

/// A write's test of `memory` against `limit`: `lea ecx, [rax - base]; cmp ecx, limit` with an imm32, and the opcode of
/// `jae` rel32 (0F 83).
fn write_test(memory: MapRange, limit: u32) -> Vec<u8> {
    let base = memory.base.wrapping_neg().cast_signed();
    let limit = limit.cast_signed();
    let mut code = x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + base] ; cmp ecx, DWORD limit));
    code.extend([0x0F, 0x83]);
    code
}

/// `memory`'s host address into `rdx` from its context word at an 8-bit displacement, then the access `access` writes
/// at `[rdx + rcx]`.
fn load_of(memory: MapRange, access: fn(&mut super::X64)) -> Vec<u8> {
    let host =
        i8::try_from(memory.host).expect("the test layout's host words lie at 8-bit displacements");
    x64(|a| {
        dynasm!(a ; .arch x64 ; mov rdx, QWORD [BYTE rsp + host]);
        access(a);
    })
}

/// `mov eax, [rdx + rcx]`.
fn word(a: &mut super::X64) {
    dynasm!(a ; .arch x64 ; mov eax, DWORD [rdx + rcx]);
}

/// The call of the engine's access: the address moved into esi past the saved registers' pushes.
fn call() -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; push r11 ; mov esi, eax))
}

/// A load tests the RAM inline, its word read at the RAM's host address, then in its cold path the flash, then calls
/// the engine's access.
#[test]
fn a_load_tests_the_first_memory_inline_and_the_next_in_its_cold_path() {
    let code = code_in(LDR, layout());
    let at = |needle: &[u8]| find(&code, needle).unwrap_or(usize::MAX);
    let order = [
        at(&read_test(RAM_MEMORY, 2)),
        at(&load_of(RAM_MEMORY, word)),
        at(&read_test(FLASH_MEMORY, 2)),
        at(&load_of(FLASH_MEMORY, word)),
        at(&call()),
    ];
    assert!(
        order.is_sorted() && order[4] < code.len(),
        "{order:?}: {code:02x?}"
    );
}

/// A read compares against its range's end, `len - bytes`, an immediate of each width.
#[test]
fn a_read_compares_against_its_range_s_end_each_width() {
    for (hw, w) in [(LDRB, 0), (LDRH, 1), (LDR, 2)] {
        let code = code_in(hw, layout());
        assert!(
            find(&code, &read_test(RAM_MEMORY, w)).is_some(),
            "{hw:04x?}: {code:02x?}"
        );
    }
}

/// A store tests the RAM against the write limit the block was given, of its width, an immediate, and writes edx at
/// the RAM's host address; it tests no read-only memory. With no limit given, its limit is 0: no store is served.
#[test]
fn a_store_tests_the_read_write_memories_alone_against_the_block_s_write_limit() {
    let store = x64(
        |a| dynasm!(a ; .arch x64 ; mov rax, QWORD [BYTE rsp + 0x10] ; mov DWORD [rax + rcx], edx),
    );
    let flash = FLASH_MEMORY.base.wrapping_neg().cast_signed();
    let lea = x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + flash]));
    for (hw, w) in [(STRB, 0), (STRH, 1), (STR, 2)] {
        let code = code_with_limits(hw, layout(), &[LIMITS]);
        let found = (
            find(&code, &write_test(RAM_MEMORY, LIMITS[w])),
            find(&code, &lea),
        );
        assert!(matches!(found, (Some(_), None)), "{hw:04x?}: {code:02x?}");
    }
    let code = code_with_limits(STR, layout(), &[LIMITS]);
    let found = (
        find(&code, &write_test(RAM_MEMORY, LIMITS[2])),
        find(&code, &store),
    );
    assert!(
        matches!(found, (Some(test), Some(store)) if test < store),
        "{code:02x?}"
    );
    let unset = code_in(STR, layout());
    assert!(
        find(&unset, &write_test(RAM_MEMORY, 0)).is_some(),
        "{unset:02x?}"
    );
}

/// A load of a halfword or a signed byte reads its width from the memory's bytes, filled as its instruction says, at
/// its width's limit.
#[test]
fn a_load_reads_its_width_filled_as_its_instruction_says() {
    fn halfword(a: &mut super::X64) {
        dynasm!(a ; .arch x64 ; movzx eax, WORD [rdx + rcx]);
    }
    fn signed_byte(a: &mut super::X64) {
        dynasm!(a ; .arch x64 ; movsx eax, BYTE [rdx + rcx]);
    }
    for (hw, w, read) in [(LDRH, 1, halfword as fn(&mut _)), (LDRSB, 0, signed_byte)] {
        let code = code_in(hw, layout());
        let test = find(&code, &read_test(RAM_MEMORY, w));
        let load = find(&code, &load_of(RAM_MEMORY, read));
        assert!(
            matches!((test, load), (Some(t), Some(l)) if t < l),
            "{hw:04x?}: {code:02x?}"
        );
    }
}

/// An access that may be unaligned, a word load, takes no memory of Device memory; one that must be aligned tests its
/// alignment first, `test eax, 3; jnz`, then takes it; a byte, always aligned, takes it.
#[test]
fn an_access_that_may_be_unaligned_takes_no_device_memory() {
    let layout = || with_map(&[DEVICE_MEMORY]);
    let tests = |hw, w| find(&code_in(hw, layout()), &read_test(DEVICE_MEMORY, w));
    assert_eq!(tests(LDR, 2), None);
    assert!(tests(LDRB, 0).is_some());
    let code = code_in(LDA, layout());
    let mut aligned = x64(|a| dynasm!(a ; .arch x64 ; test eax, 3));
    aligned.extend([0x0F, 0x85]);
    let found = (
        find(&code, &aligned),
        find(&code, &read_test(DEVICE_MEMORY, 2)),
    );
    assert!(matches!(found, (Some(a), Some(t)) if a < t), "{code:02x?}");
}

/// With no memory, an access tests none: no `ja` or `jae` at all, the call in the cold path.
#[test]
fn with_no_memory_an_access_tests_none() {
    for hw in [LDR, STR] {
        let code = code_in(hw, with_map(&[]));
        let tested = find(&code, &[0x0F, 0x83]).or_else(|| find(&code, &[0x0F, 0x87]));
        assert!(
            tested.is_none() && find(&code, &call()).is_some(),
            "{code:02x?}"
        );
    }
}

/// `call QWORD [rsp + at]` and the opcode of `jb` rel32 (0F 82).
fn routine_call(at: i32) -> Vec<u8> {
    let mut code = x64(|a| dynasm!(a ; .arch x64 ; call QWORD [rsp + at]));
    code.extend([0x0F, 0x82]);
    code
}

/// Where routines exist, a cold path calls its direction's and width's after the memories and before the engine's
/// access, and takes CF to its end; a load of a signed byte to its sign extension after the access's call. Where none
/// exist, it calls none.
#[test]
fn a_cold_path_calls_its_routine_where_routines_exist() {
    let routines = layout().routines.expect("the test layout has routines");
    for (hw, w) in [(LDR, 2), (STR, 2), (LDRSB, 0)] {
        let (at, test) = if hw == STR {
            (routines.write[w], write_test(RAM_MEMORY, LIMITS[w]))
        } else {
            (routines.read[w], read_test(RAM_MEMORY, w))
        };
        let code = code_with_limits(hw, layout(), &[LIMITS]);
        let found = (
            find(&code, &test),
            find(&code, &routine_call(at)),
            find(&code, &call()),
        );
        assert!(
            matches!(found, (Some(m), Some(r), Some(c)) if m < r && r < c),
            "{hw:04x?}: {code:02x?}"
        );
        let without = code_in(
            hw,
            Layout {
                routines: None,
                ..layout()
            },
        );
        assert_eq!(find(&without, &routine_call(at)), None, "{hw:04x?}");
    }
}

/// The test layout's memories: the RAM read-write, the flash read-only, each host word at an 8-bit displacement.
#[test]
fn the_test_layout_s_memories_are_a_ram_and_a_flash() {
    let accesses = layout().map.iter().map(|m| m.access).collect::<Vec<_>>();
    assert_eq!(accesses, [MapAccess::ReadWrite, MapAccess::Read]);
    assert!(layout().map.iter().all(|m| i8::try_from(m.host).is_ok()));
}
