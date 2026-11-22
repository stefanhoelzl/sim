//! The int-only slow-path adapters (A-adapter-int-only): the adapters of functions that hold no floating-point or
//! vector value, which therefore need only the general-purpose registers preserved across a slow path.
//!
//! The adapters of the code generation (`code.rs`) are `preserve_all` functions Cranelift compiles: they save
//! every register the host call clobbers, the 9 general-purpose registers and `xmm0`-`xmm15` alike. The
//! int-only adapters save only the 9 general-purpose registers (`rax`, `rcx`, `rdx`, `rsi`, `rdi`, `r8`-`r11`).
//! Generated code calls them in the `preserve_all` convention too, so a function that kept a value in a vector
//! register across the call would lose it. Only a function none of whose values has a float or vector type may call
//! them (the lowering, `crate::lower::adapters`, decides per block; the lowering tests check the function and that
//! its machine code names no vector register, `Engine::inspect`). Why that suffices: Cranelift's register
//! allocator picks the register class from the type of a value, so a vector register holds a value across a call
//! only if some value has a float or vector type (the temporaries of one instruction's lowering do not live
//! across a call, which is an instruction of its own, and no integer instruction lowers to a libcall).
//!
//! They are written in assembly (Cranelift cannot compile a `preserve_all` function that saves a subset of
//! the registers its call clobbers) and exist once per process, not per code generation: they hold no
//! addresses of generated code, only the frame offsets of the trampoline and of the result, so a frame has
//! their addresses from its creation ([`addresses`]) and `enter` does not store them again.
//! Only x86-64 System V hosts have them (on others the slots hold the
//! generation's own adapters, written with them by the code module).

use super::frame::Adapters;

/// The addresses of the int-only adapters in [`SlowPath::ALL`](super::frame::SlowPath::ALL) order: the same
/// arguments and results in the frame as the code generation's adapters.
#[cfg(all(target_arch = "x86_64", unix))]
pub(super) fn addresses() -> Adapters {
    [
        load as *const () as usize,
        store as *const () as usize,
        helper as *const () as usize,
    ]
}

/// Without the assembly there are no int-only adapters; nothing calls these addresses.
#[cfg(not(all(target_arch = "x86_64", unix)))]
pub(super) const fn addresses() -> Adapters {
    [0; 3]
}

/// An adapter in assembly: saves the 9 caller-saved general-purpose registers, calls the trampoline whose address
/// is at frame offset `$tramp` (the arguments stay in the registers they arrived in: the `preserve_all` and the
/// System V convention pass integers in the same registers), optionally stores the trampoline's result
/// (`rax`) at frame offset `$value`, and restores the registers.
///
/// Stack: the caller's `call` leaves `rsp` at 8 modulo 16, the 9 pushes make it 0 modulo 16 at the
/// trampoline call, as System V requires. The frame pointer (`rdi`) is the 5th push, at `rsp + 32` after
/// them; the trampoline may have clobbered `rdi`, so the result store reloads it from there.
#[cfg(all(target_arch = "x86_64", unix))]
macro_rules! adapter {
    (@asm $tail:literal) => {
        concat!(
            "push rax\n push rcx\n push rdx\n push rsi\n push rdi\n",
            "push r8\n push r9\n push r10\n push r11\n",
            "call qword ptr [rdi + {tramp}]\n",
            $tail,
            "pop r11\n pop r10\n pop r9\n pop r8\n",
            "pop rdi\n pop rsi\n pop rdx\n pop rcx\n pop rax\n",
            "ret\n",
        )
    };
    ($(#[$meta:meta])* $name:ident, $tramp:expr, result $value:expr) => {
        $(#[$meta])*
        #[unsafe(naked)]
        unsafe extern "C" fn $name() {
            std::arch::naked_asm!(
                adapter!(@asm "mov rcx, [rsp + 32]\n mov [rcx + {value}], rax\n"),
                tramp = const $tramp,
                value = const $value,
            )
        }
    };
    ($(#[$meta:meta])* $name:ident, $tramp:expr) => {
        $(#[$meta])*
        #[unsafe(naked)]
        unsafe extern "C" fn $name() {
            std::arch::naked_asm!(adapter!(@asm ""), tramp = const $tramp)
        }
    };
}

// SAFETY (of all three, and of calling them): they are called only by generated code (through the frame
// slots `Frame::install` fills) with the arguments of `SlowPath::params`, the frame first, on a stack aligned
// as at any call; the trampoline address they call is the one `install` stored in the same frame.
#[cfg(all(target_arch = "x86_64", unix))]
adapter!(
    /// `SlowPath::Load`: `fn(frame, addr, info, block)`, the loaded value at `VALUE`.
    load,
    super::frame::frame_offsets::LOAD_TRAMPOLINE,
    result super::frame::frame_offsets::VALUE
);
#[cfg(all(target_arch = "x86_64", unix))]
adapter!(
    /// `SlowPath::Store`: `fn(frame, addr, value, info, block)`.
    store,
    super::frame::frame_offsets::STORE_TRAMPOLINE
);
#[cfg(all(target_arch = "x86_64", unix))]
adapter!(
    /// `SlowPath::Helper`: `fn(frame, args, count, info, block)`, the result at `VALUE`.
    helper,
    super::frame::frame_offsets::HELPER_TRAMPOLINE,
    result super::frame::frame_offsets::VALUE
);

/// Test support: overwrites every register a call may clobber (the 9 caller-saved general-purpose registers and
/// `xmm0`-`xmm15`) with all ones, as a callee that uses them freely would.
#[cfg(all(test, target_arch = "x86_64", unix))]
pub(crate) fn clobber_caller_saved() {
    // SAFETY: the instructions only write registers of the C calling convention that `clobber_abi("C")`
    // declares clobbered; they touch no memory and no stack.
    unsafe {
        std::arch::asm!(
            "mov rax, -1",
            "mov rcx, -1",
            "mov rdx, -1",
            "mov rsi, -1",
            "mov rdi, -1",
            "mov r8, -1",
            "mov r9, -1",
            "mov r10, -1",
            "mov r11, -1",
            "pcmpeqd xmm0, xmm0",
            "pcmpeqd xmm1, xmm1",
            "pcmpeqd xmm2, xmm2",
            "pcmpeqd xmm3, xmm3",
            "pcmpeqd xmm4, xmm4",
            "pcmpeqd xmm5, xmm5",
            "pcmpeqd xmm6, xmm6",
            "pcmpeqd xmm7, xmm7",
            "pcmpeqd xmm8, xmm8",
            "pcmpeqd xmm9, xmm9",
            "pcmpeqd xmm10, xmm10",
            "pcmpeqd xmm11, xmm11",
            "pcmpeqd xmm12, xmm12",
            "pcmpeqd xmm13, xmm13",
            "pcmpeqd xmm14, xmm14",
            "pcmpeqd xmm15, xmm15",
            clobber_abi("C"),
            options(nomem, nostack),
        );
    }
}
