//! The access site (specs/planned/memory-access/fast-path.md, "The site", "The listing check"): the first memory an
//! access may take tested inline, the next ones in its cold path, then the engine's access; a store only the read-write
//! memories; an access that may be unaligned no memory of Device memory; and with no memory, the cold path alone. The
//! memories are the test layout's ([`super::layout`]), a RAM and a flash, or a map of the test's own.

use dynasmrt::{DynasmApi as _, dynasm};
use sim::memory::MapAccess;
use sim::{Layout, MapRange};

use super::{FLASH_MEMORY, Flags, RAM_MEMORY, REGION, emit_at, layout, x64};
use crate::translate::decode;

/// `LDR r1, [r2]` (T1, §C2.4.78), `STR r1, [r2]` (T1, §C2.4.224), `LDRH r1, [r2]` (T1, §C2.4.90), `LDRSB r1, [r2, r3]`
/// (T1, §C2.4.98), `LDRB r1, [r2]` (T1, §C2.4.81), `LDA r1, [r2]` (T1, §C2.4.68), each with its second halfword.
const LDR: [u16; 2] = [0x6811, 0];
const STR: [u16; 2] = [0x6011, 0];
const LDRH: [u16; 2] = [0x8811, 0];
const LDRSB: [u16; 2] = [0x56D1, 0];
const LDRB: [u16; 2] = [0x7811, 0];
const LDA: [u16; 2] = [0xE8D2, 0x1FAF];

/// A read-write memory of Device memory.
const DEVICE_MEMORY: MapRange = MapRange {
    base: 0x4000_0000,
    ..RAM_MEMORY
};

/// The code of the instruction `hw` alone at the block's start, outside an IT block, in `layout`.
fn code_in(hw: [u16; 2], layout: Layout) -> Vec<u8> {
    let Ok(instance) = decode(hw[0], hw[1]) else {
        panic!("{:04x} {:04x} decodes", hw[0], hw[1]);
    };
    emit_at(&instance, Flags::NONE, 0, layout).1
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

/// The test of `memory` for an access of the limit `w` (0 a byte, 1 a halfword, 2 a word), a write's if `write`: `lea
/// ecx, [rax - base]; cmp ecx, [rsp + limit]` and the opcode of `jae` rel32 (0F 83).
fn test_of(memory: MapRange, w: usize, write: bool) -> Vec<u8> {
    let base = memory.base.wrapping_neg().cast_signed();
    let limit = if write {
        memory.write_limit[w]
    } else {
        memory.read_limit[w]
    };
    let mut code =
        x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + base] ; cmp ecx, DWORD [rsp + limit]));
    code.extend([0x0F, 0x83]);
    code
}

/// The region's address into `rdx` and a load from `memory`'s bytes that `read` writes, at its offset.
fn load_of(memory: MapRange, read: fn(&mut super::X64, i32)) -> Vec<u8> {
    let at = memory.at.cast_signed();
    x64(|a| {
        dynasm!(a ; .arch x64 ; mov rdx, QWORD [rsp + REGION]);
        read(a, at);
    })
}

/// `mov eax, [rdx + rcx + at]`.
fn word(a: &mut super::X64, at: i32) {
    dynasm!(a ; .arch x64 ; mov eax, DWORD [rdx + rcx + at]);
}

/// The call of the engine's access: the address moved into esi past the saved registers' pushes.
fn call() -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; push r11 ; mov esi, eax))
}

/// A load tests the RAM inline, its word read at the RAM's offset, then in its cold path the flash, then calls the
/// engine's access.
#[test]
fn a_load_tests_the_first_memory_inline_and_the_next_in_its_cold_path() {
    let code = code_in(LDR, layout());
    let at = |needle: &[u8]| find(&code, needle).unwrap_or(usize::MAX);
    let order = [
        at(&test_of(RAM_MEMORY, 2, false)),
        at(&load_of(RAM_MEMORY, word)),
        at(&test_of(FLASH_MEMORY, 2, false)),
        at(&load_of(FLASH_MEMORY, word)),
        at(&call()),
    ];
    assert!(
        order.is_sorted() && order[4] < code.len(),
        "{order:?}: {code:02x?}"
    );
}

/// A store tests the RAM, its write limit, and writes edx at the RAM's offset; it tests no read-only memory.
#[test]
fn a_store_tests_the_read_write_memories_alone() {
    let code = code_in(STR, layout());
    let at = RAM_MEMORY.at.cast_signed();
    let store = x64(
        |a| dynasm!(a ; .arch x64 ; mov rax, QWORD [rsp + REGION] ; mov DWORD [rax + rcx + at], edx),
    );
    let flash = FLASH_MEMORY.base.wrapping_neg().cast_signed();
    let lea = x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + flash]));
    let found = (
        find(&code, &test_of(RAM_MEMORY, 2, true)),
        find(&code, &store),
        find(&code, &lea),
    );
    assert!(
        matches!(found, (Some(test), Some(store), None) if test < store),
        "{code:02x?}"
    );
}

/// A load of a halfword or a signed byte reads its width from the memory's bytes, filled as its instruction says, at
/// its width's limit.
#[test]
fn a_load_reads_its_width_filled_as_its_instruction_says() {
    fn halfword(a: &mut super::X64, at: i32) {
        dynasm!(a ; .arch x64 ; movzx eax, WORD [rdx + rcx + at]);
    }
    fn signed_byte(a: &mut super::X64, at: i32) {
        dynasm!(a ; .arch x64 ; movsx eax, BYTE [rdx + rcx + at]);
    }
    for (hw, w, read) in [
        (LDRH, 1, halfword as fn(&mut _, _)),
        (LDRSB, 0, signed_byte),
    ] {
        let code = code_in(hw, layout());
        let test = find(&code, &test_of(RAM_MEMORY, w, false));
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
    let tests = |hw, w| find(&code_in(hw, layout()), &test_of(DEVICE_MEMORY, w, false));
    assert_eq!(tests(LDR, 2), None);
    assert!(tests(LDRB, 0).is_some());
    let code = code_in(LDA, layout());
    let mut aligned = x64(|a| dynasm!(a ; .arch x64 ; test eax, 3));
    aligned.extend([0x0F, 0x85]);
    let found = (
        find(&code, &aligned),
        find(&code, &test_of(DEVICE_MEMORY, 2, false)),
    );
    assert!(matches!(found, (Some(a), Some(t)) if a < t), "{code:02x?}");
}

/// With no memory, an access tests none: no `jae` at all, the call in the cold path.
#[test]
fn with_no_memory_an_access_tests_none() {
    for hw in [LDR, STR] {
        let code = code_in(hw, with_map(&[]));
        let jae = find(&code, &[0x0F, 0x83]);
        assert!(
            jae.is_none() && find(&code, &call()).is_some(),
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
        let at = if hw == STR {
            routines.write[w]
        } else {
            routines.read[w]
        };
        let code = code_in(hw, layout());
        let found = (
            find(&code, &test_of(RAM_MEMORY, w, hw == STR)),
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

/// The test layout's memories: the RAM read-write, the flash read-only.
#[test]
fn the_test_layout_s_memories_are_a_ram_and_a_flash() {
    let accesses = layout().map.iter().map(|m| m.access).collect::<Vec<_>>();
    assert_eq!(accesses, [MapAccess::ReadWrite, MapAccess::Read]);
}
