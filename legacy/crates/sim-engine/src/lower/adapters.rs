//! Adapter choice (A-adapter-int-only): which slow-path adapter a block calls.
//!
//! The runtime offers two adapters per slow path (`SlowPath::adapter`, `SlowPath::int_adapter`): one preserves
//! every register, the other only the general-purpose ones (`runtime::int_adapters`). A block may call the
//! int-only adapter if it keeps no floating-point or vector value alive across a slow path. The lowering sets
//! the per-block flag [`int_only`] before it emits the first call, from the types of the values the IR block
//! defines: only an IR value of float type (reserved, so none today; the `sim_ir::Builder` rejects them) can
//! become a float or vector value of the generated function. A new IR op that the lowering expands into vector
//! code needs no entry here only if it defines values of float type; otherwise it must make [`int_only`] false.
//!
//! The flag is checked by tests, not by the product (coding-guidelines.md "Invariants by structure"): the
//! lowering fuzz test (through `Engine::inspect`) checks that a block lowered with the int-only adapters
//! has no Cranelift value of float or vector type and that its machine code names no vector register.

use sim_ir::Op;

/// Whether a block of `ops` may call the int-only slow-path adapters: it defines no value of float type.
pub(super) fn int_only<R>(ops: &[Op<R>]) -> bool {
    let mut ints = true;
    for op in ops {
        op.for_each_def(|v| ints &= v.ty().is_int());
    }
    ints
}
