//! `BlockOut::call_state` and `BlockOut::call_value`: the calls of a function of an architecture's state and of a function
//! of values, from the bytes the block holds. Here and not beside the block's own unit tests, since the first call names its architecture, and an implementation of the unsafe
//! trait `Translate` is only `sim-arch-armv8m`'s (specs/architecture/coding-guidelines.md, "unsafe").

use sim::{AccessTable, Arg, BlockOut, FpForm, Layout, MapReg};
use sim_arch_armv8m::{Armv8m, Armv8mState};

/// A function of the state that a block calls.
extern "C" fn called(_: &mut Armv8mState, _: u32) {}

/// The layout of a context no test enters, with the map's registers `saved` that a call doesn't keep.
fn layout(saved: Vec<MapReg>) -> Layout {
    Layout {
        pc: 8,
        reason: 12,
        patch: 16,
        table: 64,
        table_mask: 0xFF,
        exit: 0x8000,
        access: AccessTable::new([0x9000; 10]),
        changed_exit: 24,
        reads_change: false,
        ends_runs: false,
        word: 28,
        resume: 32,
        saved,
        map: Vec::new(),
        routines: None,
        fp: FpForm::Fma,
        limits: None,
    }
}

/// The code of the call of [`called`] with `arg`, `saved` the map's registers that a call doesn't keep.
fn call(saved: Vec<MapReg>, arg: u32) -> Vec<u8> {
    let mut out = BlockOut::new(layout(saved));
    out.call_state::<Armv8m>(called, arg);
    out.finish()
        .expect("the block of one call finishes")
        .collect()
}

/// The call itself, by the Intel SDM (325462-093, vol. 2): `mov rdi, r14`, the state's register (REX.WR 89 /r); `mov
/// esi, imm32` (B8 +rd id); `mov rax, imm64` (REX.W B8 io), the function's own address; `call rax` (FF /2).
fn body(arg: u32) -> Vec<u8> {
    let function: extern "C" fn(&mut Armv8mState, u32) = called;
    let address = (function as *const ()).addr() as u64;
    [
        &[0x4C, 0x89, 0xF7, 0xBE][..],
        &arg.to_le_bytes(),
        &[0x48, 0xB8],
        &address.to_le_bytes(),
        &[0xFF, 0xD0],
    ]
    .concat()
}

/// A function of values that a block calls.
extern "C" fn valued(a: u32, b: u32, c: u32, d: u32) -> u64 {
    u64::from(a ^ b) << 32 | u64::from(c ^ d)
}

/// The code of the call of [`valued`] with `args`, `saved` the map's registers that a call doesn't keep.
fn value_call(saved: Vec<MapReg>, args: [Arg; 4]) -> Vec<u8> {
    let mut out = BlockOut::new(layout(saved));
    out.call_value(valued, args);
    out.finish()
        .expect("the block of one call finishes")
        .collect()
}

/// `mov rax, imm64` of the address of [`valued`]; `call rax`.
fn value_body() -> Vec<u8> {
    let function: extern "C" fn(u32, u32, u32, u32) -> u64 = valued;
    let address = (function as *const ()).addr() as u64;
    [&[0x48, 0xB8][..], &address.to_le_bytes(), &[0xFF, 0xD0]].concat()
}

/// The arguments go to edi, esi, edx, and ecx, those of System V: a field of the state by `mov r32, [r14 + disp32]`
/// (REX.B 8B /r, `mod` 10), a constant by `mov r32, imm32` (B8 +rd id), each kind in each place.
#[test]
fn a_call_of_a_value_function_passes_fields_and_constants() {
    const FIELD: [u8; 4] = [0xBE, 0xB6, 0x96, 0x8E]; // ModRM: edi, esi, edx, ecx of [r14 + disp32]
    const CONSTANT: [u8; 4] = [0xBF, 0xBE, 0xBA, 0xB9]; // B8 + 7, 6, 2, 1
    let (field, constant) = (BlockOut::field(0x1234), 0xFEDC_BA98_u32);
    for pattern in 0..16_u32 {
        let is_field = |k: usize| pattern >> k & 1 == 1;
        let args = core::array::from_fn(|k| {
            if is_field(k) {
                Arg::Field(field)
            } else {
                Arg::Imm(constant)
            }
        });
        let mut expected = Vec::new();
        for k in 0..4 {
            if is_field(k) {
                expected.extend([0x41, 0x8B, FIELD[k]]);
                expected.extend(field.to_le_bytes());
            } else {
                expected.push(CONSTANT[k]);
                expected.extend(constant.to_le_bytes());
            }
        }
        expected.extend(value_body());
        assert_eq!(value_call(Vec::new(), args), expected, "{pattern:04b}");
    }
}

/// The map's registers are saved and the stack is aligned as around the call of a state function.
#[test]
fn a_call_of_a_value_function_saves_the_map_and_keeps_the_stack_aligned() {
    for saved in [
        vec![MapReg::RSI],
        vec![MapReg::RSI, MapReg::RDI],
        vec![MapReg::RSI, MapReg::RDI, MapReg::R8],
    ] {
        let around = |code: Vec<u8>, inner: &[u8]| {
            let at = code
                .windows(inner.len())
                .position(|window| window == inner)
                .expect("the call lies in the code");
            (code[..at].to_vec(), code[at + inner.len()..].to_vec())
        };
        let args = [Arg::Imm(7); 4];
        let inner = value_call(Vec::new(), args);
        assert_eq!(
            around(value_call(saved.clone(), args), &inner),
            around(call(saved.clone(), 5), &body(5)),
            "{saved:?}"
        );
    }
}

/// The function gets the state's address in rdi and the whole argument in esi, and the code calls its address.
#[test]
fn a_call_of_a_state_function_passes_the_state_and_the_argument() {
    for arg in [0, 1, 0x7FFF_FFFF, 0xFFFF_FFB8] {
        assert_eq!(call(Vec::new(), arg), body(arg), "{arg:#x}");
    }
}

/// The map's registers that a call doesn't keep are pushed before it (50 +r, after REX.B for r8 to r15 and an empty REX
/// for the others) and popped after it in the reverse order (58 +r). An odd number of them adds 8 bytes, `lea rsp, [rsp - 8]`, so that the stack is
/// aligned to 16 at the call, and drops them after it, `lea rsp, [rsp + 8]`; an even number adds none.
#[test]
fn a_call_of_a_state_function_saves_the_map_and_keeps_the_stack_aligned() {
    let pad = [0x48, 0x8D, 0x64, 0x24, 0xF8];
    let drop = [0x48, 0x8D, 0x64, 0x24, 0x08];
    for (saved, before, after) in [
        (
            vec![MapReg::RSI],
            [&[0x40, 0x56][..], &pad].concat(),
            [&drop[..], &[0x40, 0x5E]].concat(),
        ),
        (
            vec![MapReg::RSI, MapReg::RDI],
            vec![0x40, 0x56, 0x40, 0x57],
            vec![0x40, 0x5F, 0x40, 0x5E],
        ),
        (
            vec![MapReg::RSI, MapReg::RDI, MapReg::R8],
            [&[0x40, 0x56, 0x40, 0x57, 0x41, 0x50][..], &pad].concat(),
            [&drop[..], &[0x41, 0x58, 0x40, 0x5F, 0x40, 0x5E]].concat(),
        ),
    ] {
        let expected = [before, body(5), after].concat();
        assert_eq!(call(saved.clone(), 5), expected, "{saved:?}");
    }
}
