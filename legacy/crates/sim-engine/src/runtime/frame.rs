//! The frame shared with generated code and the `extern "C"` trampolines of its slow paths.
//!
//! Generated code receives a `*mut Frame` as its only argument. It reads the register-block and page-table
//! pointers and the budget at the offsets in [`frame_offsets`], and calls its slow paths through the
//! adapters whose addresses the code module stores in the frame with each code generation. An adapter
//! (generated code of the runtime, `preserve_all` convention: the call clobbers no register, so blocks keep
//! their values in caller-saved registers across slow paths and need no callee-saved ones) calls the
//! trampoline of its kind, stored in the frame by [`Runtime::enter`](super::Runtime::enter), and leaves the trampoline's result in the frame. Each
//! slow path has a second, int-only adapter (`int_adapters`, assembly) that preserves only the general-purpose
//! registers, for blocks without float or vector values. A
//! trampoline forwards to the [`Callbacks`] of the current `enter` call, then leaves a [`Status`] and the
//! register block's current address in the frame (a callback may have replaced or moved the block);
//! generated code reloads that address after every call.

use std::mem::offset_of;

use cranelift_codegen::ir::{Type, types};

use super::entries::EntryTables;
use super::int_adapters;
use super::memory::{GuestMemory, MemoryMut};
use crate::hooks::SlowCall;

/// Outcome of a slow-path call, read by generated code from the frame after the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Status {
    /// Continue with the next operation.
    Continue = 0,
    /// The access faulted: the block exits at the current instruction.
    Fault = 1,
    /// The block completes the current instruction, then exits (exit request, self-modifying store).
    Stop = 2,
}

/// Value and status of a slow-path load or helper call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reply {
    /// The loaded value or helper result.
    pub(crate) value: u64,
    /// What generated code does next.
    pub(crate) status: Status,
}

/// What a slow-path callback gets besides its own data: guest memory, the budget at the time of the call and
/// the running block.
pub(crate) struct Slow<'a> {
    /// Guest memory and page table (and the entry cells, to unlink invalidated blocks).
    pub(crate) mem: MemoryMut<'a>,
    /// The frame's remaining budget (already reduced by the cost of the running block).
    pub(crate) budget: i64,
    /// The running block's identity (its cache index), passed by its slow-path call.
    pub(crate) current: u32,
}

/// The register block and the slow paths of generated code, implemented by the JIT for one `enter` call.
///
/// `info` words are opaque to the runtime: the JIT encodes them into the generated code and decodes them
/// here. Implementations must not panic (a panic cannot unwind through generated code and aborts).
pub(crate) trait Callbacks {
    /// The guest register block generated code works on in place (the bytes of the core's `Pod`
    /// registers). Asked at entry and again after every callback, which may have replaced or moved it.
    fn registers(&mut self) -> &mut [u8];
    /// A load the fast path could not perform.
    fn load(&mut self, slow: Slow<'_>, addr: u32, info: u64) -> Reply;
    /// A store the fast path could not perform.
    fn store(&mut self, slow: Slow<'_>, addr: u32, value: u32, info: u64) -> Status;
    /// A helper call with its arguments.
    fn helper(&mut self, slow: Slow<'_>, args: &[u64], info: u64) -> Reply;
}

/// The slow paths generated code calls through their adapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlowPath {
    /// `(frame, addr: i32, info: i64, block: i32)`, result at [`frame_offsets::VALUE`].
    Load,
    /// `(frame, addr: i32, value: i32, info: i64, block: i32)`.
    Store,
    /// `(frame, args: ptr, count: i32, info: i64, block: i32)`, result at [`frame_offsets::VALUE`].
    Helper,
}

impl SlowPath {
    /// The slow call this is (what the code hooks see, [`crate::Site::SlowCall`]).
    pub(crate) const fn call(self) -> SlowCall {
        match self {
            Self::Load => SlowCall::Load,
            Self::Store => SlowCall::Store,
            Self::Helper => SlowCall::Helper,
        }
    }

    /// Every slow path, in the order of [`Adapters`].
    pub(super) const ALL: [Self; 3] = [Self::Load, Self::Store, Self::Helper];

    /// Parameter types (the frame pointer first, the running block's identity last, see [`Slow::current`])
    /// for pointer type `ptr`: of the adapter and of the trampoline it calls.
    pub(crate) fn params(self, ptr: Type) -> Vec<Type> {
        match self {
            Self::Load => vec![ptr, types::I32, types::I64, types::I32],
            Self::Store => vec![ptr, types::I32, types::I32, types::I64, types::I32],
            Self::Helper => vec![ptr, ptr, types::I32, types::I64, types::I32],
        }
    }

    /// Whether the trampoline returns a value (the adapter stores it at [`frame_offsets::VALUE`]).
    pub(super) const fn returns(self) -> bool {
        !matches!(self, Self::Store)
    }

    /// Frame offset of the adapter's address (what generated code calls): the adapter that preserves every
    /// register, vector registers included.
    pub(crate) const fn adapter(self) -> i32 {
        match self {
            Self::Load => frame_offsets::LOAD,
            Self::Store => frame_offsets::STORE,
            Self::Helper => frame_offsets::HELPER,
        }
    }

    /// Frame offset of the address of the int-only adapter (`int_adapters`): the adapter for blocks that hold
    /// no floating-point or vector value across the call.
    pub(crate) const fn int_adapter(self) -> i32 {
        match self {
            Self::Load => frame_offsets::LOAD_INT,
            Self::Store => frame_offsets::STORE_INT,
            Self::Helper => frame_offsets::HELPER_INT,
        }
    }

    /// Frame offset of the trampoline's address (what the adapter calls).
    pub(super) const fn trampoline(self) -> i32 {
        match self {
            Self::Load => frame_offsets::LOAD_TRAMPOLINE,
            Self::Store => frame_offsets::STORE_TRAMPOLINE,
            Self::Helper => frame_offsets::HELPER_TRAMPOLINE,
        }
    }
}

/// Host addresses of the slow-path adapters of a code generation, in [`SlowPath::ALL`] order.
pub(super) type Adapters = [usize; 3];

/// Per-runtime data shared with generated code (`#[repr(C)]`, offsets in [`frame_offsets`]).
#[repr(C)]
pub(super) struct Frame {
    pub(super) state: *mut u8,
    pub(super) table: *const usize,
    pub(super) budget: i64,
    pub(super) status: u64,
    /// The result of the last slow-path load or helper call (stored by its adapter).
    pub(super) value: u64,
    /// The slow-path adapters generated code calls: those of the code module's current generation, written
    /// with it (`Frame::set_adapters`; 0 between a reset and the next generation's first install).
    load: usize,
    store: usize,
    helper: usize,
    /// The int-only slow-path adapters (`int_adapters`; process-wide, so set when the frame is created; on
    /// hosts without them, the generation's adapters, written with those).
    load_int: usize,
    store_int: usize,
    helper_int: usize,
    /// The trampolines the adapters call (generic over the `Callbacks` type, so written by every `enter`).
    load_trampoline: usize,
    store_trampoline: usize,
    helper_trampoline: usize,
    /// The objects of the current `enter` call, written by every `enter` (`Frame::install`). Stale between
    /// calls and never read then: only trampolines dereference them, and they run only inside `enter`.
    mem: *mut GuestMemory,
    entries: *mut EntryTables,
    callbacks: *mut (),
    /// The runtime's spill area, set once by `Runtime::new` (no per-`enter` cost): a `Resume` exit stores the
    /// `k`-th value it hands to the interpreter at byte `8 * k` (`interp::Resume::spilled`).
    pub(super) spill: *mut u64,
}

// SAFETY: `state`, `mem`, `entries` and `callbacks` are dereferenced only during `Runtime::enter`, which borrows
// the runtime mutably and writes all four from its own live borrows before any code runs; between calls they
// are stale and never read, so a frame moved to another thread never uses them for anything it does not
// travel with. `table` and `spill` point into heap buffers of the runtime that owns the frame (its guest
// memory's page table and its spill area), which move with it (private fields of that runtime). The adapter
// and trampoline addresses are plain code.
unsafe impl Send for Frame {}

impl Default for Frame {
    fn default() -> Self {
        let [load_int, store_int, helper_int] = int_adapters::addresses();
        Self {
            state: std::ptr::null_mut(),
            table: std::ptr::null(),
            budget: 0,
            status: 0,
            value: 0,
            load: 0,
            store: 0,
            helper: 0,
            load_int,
            store_int,
            helper_int,
            load_trampoline: 0,
            store_trampoline: 0,
            helper_trampoline: 0,
            mem: std::ptr::null_mut(),
            entries: std::ptr::null_mut(),
            callbacks: std::ptr::null_mut(),
            spill: std::ptr::null_mut(),
        }
    }
}

impl Frame {
    /// Points the frame at the objects of one `enter` call (the register block where `callbacks` report it)
    /// and installs the trampolines for `C`. The pointers stay in the frame after the call, stale and unread
    /// until the next `install` overwrites them.
    pub(super) fn install<C: Callbacks>(
        &mut self,
        mem: &mut GuestMemory,
        entries: &mut EntryTables,
        callbacks: &mut C,
    ) {
        self.mem = mem;
        self.entries = entries;
        // The raw pointer first and the register pointer derived through it, so that both stay usable
        // together (a raw pointer taken from `callbacks` afterwards would invalidate the register pointer).
        let cb: *mut C = callbacks;
        self.callbacks = cb.cast();
        // SAFETY: `cb` comes from the live `&mut C` above, which is not used again in this function.
        self.state = unsafe { (*cb).registers() }.as_mut_ptr();
        self.load_trampoline = load_trampoline::<C> as *const () as usize;
        self.store_trampoline = store_trampoline::<C> as *const () as usize;
        self.helper_trampoline = helper_trampoline::<C> as *const () as usize;
    }

    /// Writes the slow-path adapters of a code generation (`[0; 3]`: none, after the code module's reset).
    /// Only the code module calls this, together with creating or forgetting the generation's entry stub.
    pub(super) const fn set_adapters(&mut self, adapters: Adapters) {
        [self.load, self.store, self.helper] = adapters;
        #[cfg(not(all(target_arch = "x86_64", unix)))]
        {
            [self.load_int, self.store_int, self.helper_int] = adapters;
        }
    }

    /// The slow-path adapters in the frame (of the current generation, `[0; 3]` without one).
    #[cfg(test)]
    pub(super) const fn adapters(&self) -> Adapters {
        [self.load, self.store, self.helper]
    }
}

/// Byte offsets of the frame fields generated code uses.
///
/// Slow-path adapters (`preserve_all` convention, no result; see [`SlowPath`]; `block`: the running block's
/// identity):
/// - `LOAD`:   `fn(frame: *mut Frame, addr: u32, info: u64, block: u32)`, the loaded value at `VALUE`
/// - `STORE`:  `fn(frame: *mut Frame, addr: u32, value: u32, info: u64, block: u32)`
/// - `HELPER`: `fn(frame: *mut Frame, args: *const u64, count: u32, info: u64, block: u32)`, the result at
///   `VALUE`
///
/// `LOAD_INT`, `STORE_INT` and `HELPER_INT` hold the int-only adapters with the same signatures (they do not
/// preserve vector registers).
///
/// Their trampolines have the same parameters (C ABI, all integers zero-extended by the callee as needed;
/// the load and helper trampolines return the value their adapter stores at `VALUE`).
///
/// After `LOAD`, `STORE` and `HELPER`, `STATE` may hold a new address.
pub(crate) mod frame_offsets {
    #![expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "frame offsets are below 256"
    )]
    use super::{Frame, offset_of};
    /// `*mut u8`: the guest register block (reload after every slow-path call).
    pub(crate) const STATE: i32 = offset_of!(Frame, state) as i32;
    /// `*const usize`: page table.
    pub(crate) const TABLE: i32 = offset_of!(Frame, table) as i32;
    /// `i64`: remaining cycle budget.
    pub(crate) const BUDGET: i32 = offset_of!(Frame, budget) as i32;
    /// `u64`: [`super::Status`] of the last slow-path call.
    pub(crate) const STATUS: i32 = offset_of!(Frame, status) as i32;
    /// `u64`: result of the last slow-path load or helper call.
    pub(crate) const VALUE: i32 = offset_of!(Frame, value) as i32;
    /// Load adapter address.
    pub(crate) const LOAD: i32 = offset_of!(Frame, load) as i32;
    /// Store adapter address.
    pub(crate) const STORE: i32 = offset_of!(Frame, store) as i32;
    /// Helper adapter address.
    pub(crate) const HELPER: i32 = offset_of!(Frame, helper) as i32;
    /// Int-only load adapter address (same signature as `LOAD`).
    pub(crate) const LOAD_INT: i32 = offset_of!(Frame, load_int) as i32;
    /// Int-only store adapter address (same signature as `STORE`).
    pub(crate) const STORE_INT: i32 = offset_of!(Frame, store_int) as i32;
    /// Int-only helper adapter address (same signature as `HELPER`).
    pub(crate) const HELPER_INT: i32 = offset_of!(Frame, helper_int) as i32;
    /// Load trampoline address (called by the load adapter).
    pub(in crate::runtime) const LOAD_TRAMPOLINE: i32 = offset_of!(Frame, load_trampoline) as i32;
    /// Store trampoline address (called by the store adapter).
    pub(in crate::runtime) const STORE_TRAMPOLINE: i32 = offset_of!(Frame, store_trampoline) as i32;
    /// Helper trampoline address (called by the helper adapter).
    pub(in crate::runtime) const HELPER_TRAMPOLINE: i32 =
        offset_of!(Frame, helper_trampoline) as i32;
    /// `*mut u64`: the spill area (a `Resume` exit stores its `k`-th spilled value at byte `8 * k`).
    pub(crate) const SPILL: i32 = offset_of!(Frame, spill) as i32;
}

/// The objects of the current `enter` call behind `frame`.
///
/// While a trampoline runs, generated code is suspended and does not use the register pointer in the frame,
/// so the callbacks may reach (and replace or move) the register block through their own data. The pointer
/// in the frame is stale from then on and never used again: [`finish`] stores the current one before
/// generated code resumes.
///
/// # Safety
/// `frame` must be the frame of a running `Runtime::enter::<C>` call (so its pointers are the live,
/// distinct `&mut` borrows taken by `enter`), and generated code must be suspended in a trampoline call.
unsafe fn parts<'a, C>(frame: *mut Frame, block: u32) -> (Slow<'a>, &'a mut C) {
    // SAFETY: guaranteed by the caller: the `install` of the running `enter` call (not an earlier one: every
    // `enter` installs before it runs code) stored pointers derived from `&mut` borrows that outlive that call,
    // `C` is the type that `install::<C>` erased, and no other reference to these objects is used
    // while the trampoline runs (generated code, the other user of the register block, is suspended).
    unsafe {
        let slow = Slow {
            mem: MemoryMut::new(&mut *(*frame).mem, &mut *(*frame).entries),
            budget: (*frame).budget,
            current: block,
        };
        (slow, &mut *(*frame).callbacks.cast::<C>())
    }
}

/// Ends a trampoline call: stores the callback's status and the register block's current address, taken
/// from the same `&mut C` the callback ran with (no Rust reference into the callbacks outlives the call).
///
/// # Safety
/// As [`parts`]; `cb` is the reference `parts` returned for `frame`.
unsafe fn finish<C: Callbacks>(frame: *mut Frame, cb: &mut C, status: Status) {
    let state = cb.registers().as_mut_ptr();
    // SAFETY: `frame` is the live frame of the running `enter` call (guaranteed by the caller); only the
    // status and register-pointer fields are written, which generated code reads after the call returns.
    unsafe {
        (*frame).status = status as u64;
        (*frame).state = state;
    }
}

extern "C" fn load_trampoline<C: Callbacks>(
    frame: *mut Frame,
    addr: u32,
    info: u64,
    block: u32,
) -> u64 {
    // SAFETY: only generated code calls this (through the load adapter), through the address `install::<C>`
    // stored in the frame it passes, while `enter::<C>` runs.
    let (slow, cb) = unsafe { parts::<C>(frame, block) };
    let reply = cb.load(slow, addr, info);
    // SAFETY: as above; `cb` comes from `parts` for this frame.
    unsafe { finish(frame, cb, reply.status) };
    reply.value
}

extern "C" fn store_trampoline<C: Callbacks>(
    frame: *mut Frame,
    addr: u32,
    value: u32,
    info: u64,
    block: u32,
) {
    // SAFETY: as in `load_trampoline`.
    let (slow, cb) = unsafe { parts::<C>(frame, block) };
    let status = cb.store(slow, addr, value, info);
    // SAFETY: as in `load_trampoline`.
    unsafe { finish(frame, cb, status) };
}

extern "C" fn helper_trampoline<C: Callbacks>(
    frame: *mut Frame,
    args: *const u64,
    count: u32,
    info: u64,
    block: u32,
) -> u64 {
    // SAFETY: as in `load_trampoline`.
    let (slow, cb) = unsafe { parts::<C>(frame, block) };
    // `count == 0` may pass a null pointer, which is not valid even for an empty slice, so the empty case
    // avoids the pointer entirely.
    let args = if count == 0 {
        &[][..]
    } else {
        // SAFETY: generated code passes a stack slot holding `count` initialized `u64` arguments, valid for
        // the duration of the call.
        unsafe { std::slice::from_raw_parts(args, count as usize) }
    };
    let reply = cb.helper(slow, args, info);
    // SAFETY: as in `load_trampoline`.
    unsafe { finish(frame, cb, reply.status) };
    reply.value
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records calls; the register block is boxed, and every helper call moves it to a new box.
    struct Echo {
        log: Vec<u64>,
        regs: Box<[u8; 8]>,
        /// Addresses of the register block after each callback.
        homes: Vec<usize>,
    }

    impl Echo {
        fn new() -> Self {
            Self {
                log: Vec::new(),
                regs: Box::new([0; 8]),
                homes: Vec::new(),
            }
        }

        fn home(&mut self) {
            self.homes.push(self.regs.as_ptr() as usize);
        }
    }

    impl Callbacks for Echo {
        fn registers(&mut self) -> &mut [u8] {
            &mut self.regs[..]
        }

        fn load(&mut self, slow: Slow<'_>, addr: u32, info: u64) -> Reply {
            self.log
                .extend([info, slow.budget.cast_unsigned(), u64::from(slow.current)]);
            self.home();
            Reply {
                value: u64::from(addr) + 1,
                status: Status::Stop,
            }
        }

        fn store(&mut self, _: Slow<'_>, a: u32, v: u32, i: u64) -> Status {
            self.regs[..4].copy_from_slice(&v.to_le_bytes());
            self.log.extend([u64::from(a), i]);
            self.home();
            Status::Fault
        }

        fn helper(&mut self, _: Slow<'_>, args: &[u64], i: u64) -> Reply {
            self.log.extend(args);
            // A new box while the old one still exists: the block moves.
            let moved = Box::new(*self.regs);
            drop(std::mem::replace(&mut self.regs, moved));
            self.home();
            Reply {
                value: i * 2,
                status: Status::Continue,
            }
        }
    }

    /// The trampolines called directly, as generated code would call them: each forwards, sets the status
    /// and leaves the register block's current address in the frame, also after the block moved.
    #[test]
    fn trampolines_forward_and_set_status_and_registers() {
        let mut mem = GuestMemory::new();
        mem.add_region(0x1000, 0x1000, super::super::RegionKind::Ram)
            .unwrap();
        let mut cb = Echo::new();
        let mut frame = Frame {
            budget: 17,
            ..Frame::default()
        };
        let mut entries = super::super::entries::EntryTables::new();
        frame.install(&mut mem, &mut entries, &mut cb);
        let f = &raw mut frame;
        let read = |f: *mut Frame| {
            // SAFETY: `f` points to `frame`, which lives until the end of the test; the trampolines that also
            // access it through `f` have returned before each read, so no other access is active.
            unsafe { ((*f).status, (*f).state as usize) }
        };
        let entry = read(f).1;
        let args = [5u64, 6];
        let results = [
            (load_trampoline::<Echo>(f, 7, 9, 11), read(f)),
            (
                {
                    store_trampoline::<Echo>(f, 3, 0xAB, 4, 11);
                    0
                },
                read(f),
            ),
            (
                helper_trampoline::<Echo>(f, args.as_ptr(), 2, 21, 11),
                read(f),
            ),
            (
                helper_trampoline::<Echo>(f, std::ptr::null(), 0, 1, 11),
                read(f),
            ),
        ];
        let homes = &cb.homes;
        assert_eq!(
            results,
            [
                (8, (2, homes[0])),
                (0, (1, homes[1])),
                (42, (0, homes[2])),
                (2, (0, homes[3]))
            ]
        );
        // The block stayed in place for loads and stores and moved at every helper call.
        assert_eq!((homes[0], homes[1]), (entry, entry));
        assert!(homes[2] != entry && homes[3] != homes[2]);
        assert_eq!(cb.log, [9, 17, 11, 3, 4, 5, 6]);
        assert_eq!(*cb.regs, [0xAB, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// `install` points the frame at the register block and leaves the generation's adapters alone.
    #[test]
    fn install_keeps_the_adapters() {
        let mut mem = GuestMemory::new();
        let mut entries = super::super::entries::EntryTables::new();
        let mut cb = Echo::new();
        let mut frame = Frame::default();
        // `install` leaves the generation's adapters alone.
        frame.set_adapters([1, 2, 3]);
        frame.install(&mut mem, &mut entries, &mut cb);
        assert_eq!(frame.adapters(), [1, 2, 3]);
        assert_eq!(frame.state, cb.regs.as_mut_ptr());
    }

    #[test]
    fn offsets_are_distinct_and_aligned() {
        use frame_offsets::*;
        let all = [
            STATE,
            TABLE,
            BUDGET,
            STATUS,
            VALUE,
            LOAD,
            STORE,
            HELPER,
            LOAD_TRAMPOLINE,
            STORE_TRAMPOLINE,
            HELPER_TRAMPOLINE,
        ];
        let mut sorted = all.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len());
        assert!(all.iter().all(|o| o % 4 == 0));
    }
}
