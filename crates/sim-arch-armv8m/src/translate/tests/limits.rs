//! The limits an access compares with (specs/architecture/access-site.md, "The limits of a chip that lists an
//! interceptor"): on such a chip a word of the context, for each memory, direction, and width, and one for a frame, and
//! no immediate at all; on every other the immediates, a read's its range's end and a write's the write limit. Nothing
//! else of the code differs.

use dynasmrt::{DynasmApi as _, dynasm};
use sim::{BlockKey, BlockOut, Layout, MapRange, Translate as _};

use super::{
    CODE, Colds, Emitter, FLASH_MEMORY, Flags, HostReg, RAM_MEMORY, Recorder, SP, Site, arch, chip,
    holds, layout, options, x64,
};
use crate::translate::decode;
use crate::translate::exception::EXCEPTION_KEY;
use crate::translate::fp::SAVE_KEY;
use crate::unpredictable::undefined;
use crate::{Armv8m, Fpu};

/// Where the test layout's limits lie: past the indirect table, at a 32-bit displacement.
const AT: i32 = 0x1_0100;

/// The write limits of the RAM that the block was given: distinct, each below the RAM's end.
const WRITES: [u32; 3] = [0x0123, 0x0122, 0x0120];

/// The bytes of a frame, and the address of the return block of a return to Thread mode on the main stack.
const FRAME: u32 = 32;
const RETURN: BlockKey = BlockKey {
    pc: 0xFFFF_FFB8,
    word: 1 << 8,
};

/// The test layout, its limits in the context.
fn listed() -> Layout {
    Layout {
        limits: Some(AT),
        ..layout()
    }
}

/// The displacement of the limit of memory `k`, for a write where `write`, of the limit `size`: 0 to 2 a width's, 3 a
/// frame's.
fn word(k: i32, write: bool, size: i32) -> i32 {
    AT + 4 * (8 * k + 4 * i32::from(write) + size)
}

/// The code of the instruction `hw` alone, in `layout`, the RAM's write limits given.
fn alone(hw: [u16; 2], layout: Layout) -> Vec<u8> {
    let Ok(instance) = decode(hw[0], hw[1]) else {
        panic!("{hw:04x?} decodes");
    };
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut out = BlockOut::new(layout);
    out.set_write_limits(&[WRITES]);
    let mut cold = Colds::new();
    let mut x = Emitter::new(&mut out, &mut cold, key, options(undefined));
    let site = Site {
        pc: CODE,
        next: CODE + 4,
        live: Flags::NONE,
        cost: 1,
        ..Site::default()
    };
    x.instruction(instance.word(), instance.emit(), &instance.effects(), &site);
    x.end(CODE + 4, 1);
    let code = x.into_out().finish();
    code.expect("the instruction's code assembles").collect()
}

/// `lea ecx, [address - base]`.
fn offset(memory: MapRange, address: HostReg) -> Vec<u8> {
    let (base, address) = (memory.base.wrapping_neg().cast_signed(), address.id());
    if address == HostReg::Rax.id() {
        x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [rax + base]))
    } else {
        x64(|a| dynasm!(a ; .arch x64 ; lea ecx, [Rq(address) + base]))
    }
}

/// The test of the offset against the context's word at `at`, `cmp ecx, [rsp + at]`, and the opcode of `jae` rel32.
fn by_word(memory: MapRange, address: HostReg, at: i32) -> Vec<u8> {
    let compare = x64(|a| dynasm!(a ; .arch x64 ; cmp ecx, DWORD [rsp + at]));
    [offset(memory, address), compare, vec![0x0F, 0x83]].concat()
}

/// The test against the immediate `limit`, `cmp ecx, limit`, and the opcode of `jae`, or of `ja`, rel32.
fn by_immediate(memory: MapRange, address: HostReg, (limit, jump): (u32, u8)) -> Vec<u8> {
    let limit = limit.cast_signed();
    let compare = x64(|a| dynasm!(a ; .arch x64 ; cmp ecx, DWORD limit));
    [offset(memory, address), compare, vec![0x0F, jump]].concat()
}

const JA: u8 = 0x87;
const JAE: u8 = 0x83;

/// Each width's load and store of an address in r2 (T1, §C2.4.81, .226, .90, .228, .78, .224), with the index of its
/// width: a load tests the RAM and, in its cold path, the flash, a store the RAM alone.
#[test]
fn an_access_compares_with_the_word_of_its_memory_direction_and_width() {
    let forms = [(0x7811, 0x7011), (0x8811, 0x8011), (0x6811, 0x6011)];
    let rax = HostReg::Rax;
    for (size, (load, store)) in (0..).zip(forms) {
        let (loads, stores) = (alone([load, 0], listed()), alone([store, 0], listed()));
        for (k, memory) in [(0, RAM_MEMORY), (1, FLASH_MEMORY)] {
            let test = by_word(memory, rax, word(k, false, size));
            assert!(
                holds(&loads, &test),
                "size {size}, memory {k}: {loads:02x?}"
            );
        }
        assert!(holds(
            &stores,
            &by_word(RAM_MEMORY, rax, word(0, true, size))
        ));
        assert!(!holds(&stores, &offset(FLASH_MEMORY, rax)), "{stores:02x?}");
        // No immediate is left of either.
        let index = usize::try_from(size).expect("a width's index");
        let end = RAM_MEMORY.len - (1 << size);
        let last = by_immediate(RAM_MEMORY, rax, (end, JA));
        let limit = by_immediate(RAM_MEMORY, rax, (WRITES[index], JAE));
        assert!(!holds(&loads, &last) && !holds(&stores, &limit));
        let (loads, stores) = (alone([load, 0], layout()), alone([store, 0], layout()));
        assert!(
            holds(&loads, &last) && holds(&stores, &limit),
            "the immediates"
        );
    }
}

/// `LDM.W r2, {r0, r1}` (T2, §C2.4.72) keeps its words in a stage of 64 bytes below the context: the word lies that much
/// farther from the stack pointer.
#[test]
fn an_access_in_a_stage_reaches_its_word_past_the_stage() {
    let code = alone([0xE892, 0x0003], listed());
    let test = by_word(RAM_MEMORY, HostReg::Rax, word(0, false, 2) + 64);
    assert!(holds(&code, &test), "{code:02x?}");
}

/// The code of the block at `key`, the RAM's write limits given.
fn block(key: BlockKey, layout: Layout) -> Vec<u8> {
    block_of(&arch(), key, layout)
}

/// As [`block`], of the architecture `arch`.
fn block_of(arch: &Armv8m, key: BlockKey, layout: Layout) -> Vec<u8> {
    let space = chip(Vec::new(), Vec::new());
    let mut out = BlockOut::new(layout);
    out.set_write_limits(&[WRITES]);
    let done = arch.translate(&mut Recorder::new(&space), key, &mut out);
    done.expect("the block translates");
    out.finish().expect("the block's code assembles").collect()
}

/// The entry's stores compare the frame's first byte with its word for writes, the return's loads with that for reads;
/// without the context's limits both with an immediate: the word's write limit less the frame's other words, and the RAM's
/// last offset that leaves room for the frame, plus 1.
#[test]
fn a_frame_compares_with_its_own_word() {
    let write = (WRITES[2] - (FRAME - 4), JAE);
    let read = (RAM_MEMORY.len - FRAME + 1, JAE);
    for (key, writes, immediate) in [(EXCEPTION_KEY, true, write), (RETURN, false, read)] {
        let (by_word, by_immediate) = (
            by_word(RAM_MEMORY, SP, word(0, writes, 3)),
            by_immediate(RAM_MEMORY, SP, immediate),
        );
        let listed = block(key, listed());
        assert!(holds(&listed, &by_word), "{key:?}: {listed:02x?}");
        assert!(!holds(&listed, &by_immediate), "{key:?}: {listed:02x?}");
        let other = block(key, layout());
        assert!(holds(&other, &by_immediate), "{key:?}: {other:02x?}");
        assert!(!holds(&other, &by_word), "{key:?}: {other:02x?}");
    }
}

/// The bytes of an FP context before its last word, FPSCR's.
const OTHERS: u32 = 0x40;

/// The save block's stores and the loads of a return with an FP frame test the offset of the context's last word, in one
/// memory with the first by the carry, against the word's limit of their direction, `add ecx, 64 ; jc ; cmp ecx, [rsp +
/// at] ; jae`; without the context's limits both test the first byte's with an immediate, as a basic frame's.
#[test]
fn an_fp_context_compares_its_last_word_with_the_word_s_limit() {
    let (base, others) = (RAM_MEMORY.base.wrapping_neg(), OTHERS);
    let (base, others) = (base.cast_signed(), others.cast_signed());
    let returning = BlockKey {
        pc: 0xFFFF_FFA8,
        ..RETURN
    };
    let arch = arch().with_fpu(Fpu::FPV5_SINGLE);
    let write = WRITES[2] - OTHERS;
    let read = RAM_MEMORY.len - (OTHERS + 4) + 1;
    for (key, writes, limit) in [(SAVE_KEY, true, write), (returning, false, read)] {
        let (at, limit) = (word(0, writes, 2), limit.cast_signed());
        let last = x64(|a| dynasm!(a ; .arch x64 ; add ecx, base ; add ecx, others));
        let by_word = x64(|a| dynasm!(a ; .arch x64 ; cmp ecx, DWORD [rsp + at]));
        let back = x64(|a| dynasm!(a ; .arch x64 ; sub ecx, others));
        let by_immediate = x64(|a| dynasm!(a ; .arch x64 ; add ecx, base ; cmp ecx, DWORD limit));
        let found = block_of(&arch, key, listed());
        // Each jump is a rel32, whose opcode alone is known.
        let start = found.windows(last.len()).position(|w| w == last);
        let after = &found[start.expect("the last word's offset") + last.len()..];
        let (carry, after) = (&after[..2], &after[6..]);
        assert_eq!(carry, [0x0F, 0x82], "{key:?}");
        assert!(after.starts_with(&[&by_word[..], &[0x0F, JAE]].concat()));
        assert!(after[by_word.len() + 6..].starts_with(&back), "{key:?}");
        assert!(!holds(&found, &by_immediate), "{key:?}: {found:02x?}");
        let other = block_of(&arch, key, layout());
        let test = [&by_immediate[..], &[0x0F, JAE]].concat();
        assert!(holds(&other, &test), "{key:?}: {other:02x?}");
        assert!(!holds(&other, &by_word), "{key:?}: {other:02x?}");
    }
}

/// On a chip whose one memory is read-only, a flash, the save block and an entry's frame have no memory to store in, in
/// the code: each word is the engine's access, which the flash refuses. A return loads both frames from it in place.
#[test]
fn a_read_only_memory_takes_a_context_s_loads_and_no_store() {
    let arch = arch().with_fpu(Fpu::FPV5_SINGLE);
    let only_flash = |layout: Layout| Layout {
        map: vec![FLASH_MEMORY],
        ..layout
    };
    let base = FLASH_MEMORY.base.wrapping_neg().cast_signed();
    let context = x64(|a| dynasm!(a ; .arch x64 ; add ecx, base));
    let frame = offset(FLASH_MEMORY, SP);
    let returning = BlockKey {
        pc: 0xFFFF_FFA8,
        ..RETURN
    };
    for layout in [listed(), layout()] {
        let save = block_of(&arch, SAVE_KEY, only_flash(layout.clone()));
        assert!(!holds(&save, &context), "{save:02x?}");
        let entry = block_of(&arch, EXCEPTION_KEY, only_flash(layout.clone()));
        assert!(!holds(&entry, &context), "{entry:02x?}");
        assert!(!holds(&entry, &frame), "{entry:02x?}");
        let loads = block_of(&arch, returning, only_flash(layout));
        assert!(holds(&loads, &context), "{loads:02x?}");
        assert!(holds(&loads, &frame), "{loads:02x?}");
    }
}
