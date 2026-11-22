//! The slow-path adapters preserve the registers they promise: a callee that clobbers every register a call
//! may clobber, called through an adapter by code that holds values in all of them. The adapters of the code
//! generation (Cranelift's `preserve_all`) preserve the general-purpose and the vector registers, the int-only
//! ones (`int_adapters`) the general-purpose ones (A-adapter-int-only).
#![cfg(all(target_arch = "x86_64", unix))]

use std::arch::asm;

use cranelift_codegen::ir::InstBuilder;
use cranelift_codegen::ir::types;

use super::frame::{Adapters, SlowPath, frame_offsets as fo};
use super::int_adapters::addresses;
use super::tests::build;
use super::{Frame, Runtime, clobber_caller_saved};

/// Values of the registers a call may clobber: the 9 general-purpose ones (`rax`, `rcx`, `rdx`, `rsi`,
/// `rdi`, `r8`-`r11`) and `xmm0`-`xmm15`; the offsets are those the harness assembly uses.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Regs {
    gpr: [u64; 9],
    xmm: [[u8; 16]; 16],
}

/// A frame as far as the adapters are concerned: the trampoline addresses and the result slot. Larger than
/// `Frame`.
#[repr(C, align(16))]
struct FakeFrame([u64; 64]);

const SENTINEL: u64 = 0x5E47_1E00_5E47_1E00;

impl FakeFrame {
    fn new(trampoline: extern "C" fn(usize, usize, usize, usize, usize) -> u64) -> Box<Self> {
        assert!(size_of::<Frame>() <= size_of::<Self>());
        let mut frame = Box::new(Self([0; 64]));
        for offset in [
            fo::LOAD_TRAMPOLINE,
            fo::STORE_TRAMPOLINE,
            fo::HELPER_TRAMPOLINE,
        ] {
            frame.0[usize::try_from(offset).unwrap() / 8] = trampoline as usize as u64;
        }
        frame.0[usize::try_from(fo::VALUE).unwrap() / 8] = SENTINEL;
        frame
    }

    fn value(&self) -> u64 {
        self.0[usize::try_from(fo::VALUE).unwrap() / 8]
    }
}

thread_local! {
    /// The fifth argument the trampoline saw (garbage for a slow path with four).
    static FIFTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A trampoline that returns the xor of its first four integer arguments, records the fifth and clobbers every
/// register it may.
extern "C" fn clobbering_trampoline(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
    fifth: usize,
) -> u64 {
    FIFTH.set(fifth);
    let result = (first ^ second ^ third ^ fourth) as u64;
    clobber_caller_saved();
    result
}

/// The registers before a call: a distinct pattern in each, the frame address in `rdi` (the first argument).
fn pattern(frame: &FakeFrame) -> Regs {
    let mut gpr: [u64; 9] = std::array::from_fn(|i| 0x0101_0101_0101_0101 * (i as u64 + 1));
    gpr[4] = std::ptr::from_ref(frame) as u64;
    Regs {
        gpr,
        xmm: std::array::from_fn(|i| {
            std::array::from_fn(|j| u8::try_from(i * 16 + j).unwrap() ^ 0x5A)
        }),
    }
}

/// Loads `regs` into the registers, calls `adapter` and stores the registers it returned with into `regs`.
fn call(adapter: usize, regs: &mut Regs) {
    // SAFETY: `adapter` is the address of a slow-path adapter (generated code or the assembly of
    // `int_adapters`) of a live runtime; the frame in `rdi` is a `FakeFrame` whose trampoline slots hold
    // `clobbering_trampoline`. The assembly keeps its working registers (`r12`-`r14`, callee-saved) across the
    // call, aligns the stack for it and skips the red zone; the call clobbers only what `clobber_abi("C")`
    // declares. `regs` is a live `Regs`, the loads and stores stay inside it (72 + 16 * 16 bytes).
    unsafe {
        asm!(
            "mov r12, rsp",
            "and rsp, -16",
            "sub rsp, 128",
            "movdqu xmm0, [r13 + 72]", "movdqu xmm1, [r13 + 88]", "movdqu xmm2, [r13 + 104]",
            "movdqu xmm3, [r13 + 120]", "movdqu xmm4, [r13 + 136]", "movdqu xmm5, [r13 + 152]",
            "movdqu xmm6, [r13 + 168]", "movdqu xmm7, [r13 + 184]", "movdqu xmm8, [r13 + 200]",
            "movdqu xmm9, [r13 + 216]", "movdqu xmm10, [r13 + 232]", "movdqu xmm11, [r13 + 248]",
            "movdqu xmm12, [r13 + 264]", "movdqu xmm13, [r13 + 280]", "movdqu xmm14, [r13 + 296]",
            "movdqu xmm15, [r13 + 312]",
            "mov rax, [r13]", "mov rcx, [r13 + 8]", "mov rdx, [r13 + 16]", "mov rsi, [r13 + 24]",
            "mov rdi, [r13 + 32]", "mov r8, [r13 + 40]", "mov r9, [r13 + 48]", "mov r10, [r13 + 56]",
            "mov r11, [r13 + 64]",
            "call r14",
            "mov [r13], rax", "mov [r13 + 8], rcx", "mov [r13 + 16], rdx", "mov [r13 + 24], rsi",
            "mov [r13 + 32], rdi", "mov [r13 + 40], r8", "mov [r13 + 48], r9", "mov [r13 + 56], r10",
            "mov [r13 + 64], r11",
            "movdqu [r13 + 72], xmm0", "movdqu [r13 + 88], xmm1", "movdqu [r13 + 104], xmm2",
            "movdqu [r13 + 120], xmm3", "movdqu [r13 + 136], xmm4", "movdqu [r13 + 152], xmm5",
            "movdqu [r13 + 168], xmm6", "movdqu [r13 + 184], xmm7", "movdqu [r13 + 200], xmm8",
            "movdqu [r13 + 216], xmm9", "movdqu [r13 + 232], xmm10", "movdqu [r13 + 248], xmm11",
            "movdqu [r13 + 264], xmm12", "movdqu [r13 + 280], xmm13", "movdqu [r13 + 296], xmm14",
            "movdqu [r13 + 312], xmm15",
            "mov rsp, r12",
            in("r13") std::ptr::from_mut(regs),
            in("r14") adapter,
            out("r12") _,
            clobber_abi("C"),
        );
    }
}

/// A runtime with code and the adapters of its code generation (they live as long as the runtime).
fn runtime_with_adapters() -> (Runtime, Adapters) {
    let mut rt = Runtime::new();
    let f = build(&mut rt, |b, _| b.ins().iconst(types::I64, 0));
    rt.install(f).unwrap();
    let adapters = rt.code.frame().adapters();
    (rt, adapters)
}

/// Calls each of `adapters` with the pattern registers; `check` gets the registers after the call and the
/// pattern. The result of the load and helper trampolines is stored in the frame, a store's is not.
fn each_adapter(adapters: Adapters, check: impl Fn(&Regs, &Regs)) {
    for (kind, adapter) in SlowPath::ALL.into_iter().zip(adapters) {
        let frame = FakeFrame::new(clobbering_trampoline);
        let before = pattern(&frame);
        let mut after = before;
        call(adapter, &mut after);
        let g = before.gpr;
        let expected = g[4] ^ g[3] ^ g[2] ^ g[1]; // rdi, rsi, rdx, rcx: the arguments of every slow path
        let stored = if kind.returns() { expected } else { SENTINEL };
        assert_eq!(frame.value(), stored, "{kind:?}: result in the frame");
        if kind.params(types::I64).len() == 5 {
            assert_eq!(FIFTH.get() as u64, g[5], "{kind:?}: fifth argument");
        }
        assert_eq!(after.gpr, before.gpr, "{kind:?}: general-purpose registers");
        check(&after, &before);
    }
}

#[test]
fn the_adapters_of_the_code_generation_preserve_every_register() {
    let (_rt, full) = runtime_with_adapters();
    each_adapter(full, |after, before| {
        assert_eq!(after.xmm, before.xmm);
    });
}

/// The saving: the int-only adapters leave the vector registers to the callee (so blocks with vector values
/// must not call them), and they are not the generation's adapters.
#[test]
fn the_int_only_adapters_preserve_the_general_purpose_registers_only() {
    let (_rt, full) = runtime_with_adapters();
    let int = addresses();
    assert!(int.iter().zip(full).all(|(i, f)| *i != f));
    each_adapter(int, |after, before| {
        assert_ne!(after.xmm, before.xmm);
        assert!(after.xmm.iter().flatten().all(|&b| b == 0xFF));
    });
}
