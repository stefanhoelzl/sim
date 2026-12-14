//! The core part: the windows, the regions of a pc, the pattern's words, and the input hash.

use super::*;

/// The regions of a pc: 0x1010 bytes below it rounded down to 4 and 0x2030 bytes from there, within the code
/// window; the data window; the stack window.
#[test]
fn the_regions_of_a_pc_lie_in_the_windows() {
    let code_end = layout::CODE + layout::CODE_SIZE;
    let windows = [
        (layout::DATA, layout::DATA + layout::DATA_SIZE),
        (layout::STACK, layout::STACK_TOP),
    ];
    let pc = layout::CODE + 0xA5AE;
    let [code, data, stack] = regions(pc);
    assert_eq!(code, (layout::CODE + 0x959C, layout::CODE + 0xB5CC));
    assert_eq!([data, stack], windows);
    assert_eq!(
        regions(layout::CODE + 2)[0],
        (layout::CODE, layout::CODE + 0x1020)
    );
    assert_eq!(regions(code_end - 2)[0], (code_end - 0x1014, code_end));
    assert_eq!(regions(0x10)[0], (layout::CODE, layout::CODE));
}

/// The windows of the memory map (`layout`): all three in SRAM1 (192 KiB from `0x2000_0000`), the stack after the data, the end at
/// `0x2001_D000`, and 32 KiB unmapped after the code window.
#[test]
fn the_layout_keeps_the_windows_in_sram1() {
    assert_eq!((layout::CODE, layout::CODE_SIZE), (0x2000_0000, 64 << 10));
    assert_eq!((layout::DATA, layout::DATA_SIZE), (0x2001_8000, 12 << 10));
    assert_eq!(
        (layout::STACK, layout::STACK_SIZE, layout::STACK_TOP),
        (layout::DATA + layout::DATA_SIZE, 8 << 10, 0x2001_D000)
    );
    assert_eq!(layout::DATA - (layout::CODE + layout::CODE_SIZE), 32 << 10);
}

/// A pattern's word is its four bytes, little-endian.
#[test]
fn a_patterns_word_is_its_bytes() {
    let p = Pattern {
        memory: Memory::Function(3),
        sp: true,
    };
    let a = layout::DATA + 0x104;
    let bytes = [p.byte(a), p.byte(a + 1), p.byte(a + 2), p.byte(a + 3)];
    assert_eq!(p.word(a), u32::from_le_bytes(bytes));
    assert_eq!(p.word(a) & 0x0303_0303, 0);
}

/// The input hash is FNV-1a of 64 bits: the empty line's is the offset basis, "a"'s the published value.
#[test]
fn the_input_hash_is_fnv_1a() {
    assert_eq!(input_hash(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(input_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_ne!(input_hash(b"T1 000|1c01"), input_hash(b"T1 000|1c02"));
}

/// A mode word's low byte names its mode, its options above it; another byte none.
#[test]
fn a_mode_word_gives_its_mode() {
    let modes = [(0, Mode::Halting), (1, Mode::Monitor), (2, Mode::Bkpt)];
    for (word, mode) in modes {
        assert_eq!(Mode::of(word | 1 << 8), Some(mode), "{word}");
    }
    assert_eq!(Mode::of(3), None);
}
