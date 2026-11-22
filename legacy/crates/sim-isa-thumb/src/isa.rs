//! [`Thumb`]: the Thumb front-end behind the machine's `InstructionSet` seam (specs/architecture/core-machine.md,
//! "`InstructionSet` in crate `sim-isa`"), built by the core with the cycle table of its implementation.

use sim_ir::{HelperId, TrapId};
use sim_isa::{BlockStart, InstructionSet, TranslateError, Translation};

use crate::costs::CostTable;
use crate::ids::{Helper, Trap};
use crate::it::ItState;

/// The rarely changing state translated blocks depend on (`InstructionSet::Config`; a change flushes the
/// code cache).
///
/// Whether checks are emitted at all. The entry state (`InstructionSet::Entry`) is the ITSTATE
/// at block entry ([`ItState`], part of the block key).
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent translation switches (one per optional check), compared as a whole to decide a cache flush"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// `EPSR.T`: with 0 the first instruction raises INVSTATE (no instruction executes in Arm state)
    /// (UFSR.INVSTATE, [DDI0553 rB.z §D1.2.270 p.1897-1899]).
    pub thumb: bool,
    /// `CCR.UNALIGN_TRP`: single halfword/word accesses trap when misaligned
    /// [DDI0553 rB.z §D1.2.9 p.1472-1474].
    pub unalign_trp: bool,
    /// `CCR.DIV_0_TRP`: `SDIV`/`UDIV` by zero trap [DDI0553 rB.z §D1.2.9 p.1472-1474].
    pub div_0_trp: bool,
    /// A stack limit (`MSPLIM`/`PSPLIM`) was ever written non-zero since reset: every SP write checks its value
    /// against the active limit (specs/architecture/fp-and-stack-limit.md "Stack limits"). Sticky, so that firmware clearing a
    /// limit temporarily does not flush the code cache; while 0 all limits are 0 and no check can fail.
    pub stack_limits: bool,
}

impl Config {
    /// Thumb state, no optional traps (the state after reset).
    pub const RESET: Self = Self {
        thumb: true,
        unalign_trp: false,
        div_0_trp: false,
        stack_limits: false,
    };
}

/// The Thumb instruction set (Armv8-M Mainline + DSP) with the cycle table of one core.
///
/// ```
/// use sim_isa::{BlockStart, InstructionSet};
/// use sim_isa_thumb::{Config, ItState, Thumb, costs};
/// // movs r0, #1; bx lr
/// let code = [0x2001u16, 0x4770];
/// let thumb = Thumb::new(&costs::CORTEX_M33);
/// let mut fetch = |a: u32| code.get(a as usize / 2).copied();
/// let start = BlockStart { pc: 0, entry: ItState::NONE };
/// let t = thumb.translate(&mut fetch, start, Config::RESET, 64).unwrap();
/// assert_eq!(t.len, 4);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Thumb {
    costs: &'static CostTable,
}

impl Thumb {
    /// The instruction set of a core with `costs`.
    #[must_use]
    pub const fn new(costs: &'static CostTable) -> Self {
        Self { costs }
    }
}

impl InstructionSet for Thumb {
    type Trap = Trap;
    type Helper = Helper;
    type Config = Config;
    type Entry = ItState;

    fn translate(
        &self,
        fetch: &mut dyn FnMut(u32) -> Option<u16>,
        start: BlockStart<ItState>,
        cfg: Config,
        max: u32,
    ) -> Result<Translation, TranslateError> {
        crate::translate::translate(*self.costs, fetch, start, cfg, max)
    }

    /// # Panics
    /// If `id` is not a trap id of this front-end (translated blocks carry only ids it produced).
    fn trap(&self, id: TrapId) -> Trap {
        Trap::of_own_id(id)
    }

    /// # Panics
    /// If `id` is not a helper id of this front-end (translated blocks carry only ids it produced).
    fn helper(&self, id: HelperId) -> Helper {
        match Helper::from_id(id) {
            Some(helper) => helper,
            // invariant-not-enforced: thumb-own-ids
            None => panic!("helper id {} was not produced by the Thumb front-end", id.0),
        }
    }

    fn helper_may_make_work_due(&self, id: HelperId, args: &[u64]) -> bool {
        Helper::may_make_work_due(id, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costs::CORTEX_M33;
    use crate::ids::UsageFault;

    #[test]
    fn ids_map_to_the_typed_traps_and_helpers() {
        let thumb = Thumb::new(&CORTEX_M33);
        let trap = Trap::Usage(UsageFault::Unaligned);
        assert_eq!(thumb.trap(trap.id()), trap);
        assert_eq!(
            thumb.helper(Helper::ArmStateBranch.id()),
            Helper::ArmStateBranch
        );
    }

    /// Whether each call (helper, arguments) may make work due.
    fn work_due(calls: &[(Helper, &[u64])]) -> Vec<bool> {
        let thumb = Thumb::new(&CORTEX_M33);
        calls
            .iter()
            .map(|&(h, args)| thumb.helper_may_make_work_due(h.id(), args))
            .collect()
    }

    #[test]
    fn helpers_that_may_make_work_due_end_the_block() {
        let calls: [(Helper, &[u64]); 6] = [
            (Helper::ReadSpecial, &[16]),
            (Helper::WriteSpecial, &[16, 0]),
            (Helper::SendEvent, &[]),
            (Helper::ArmStateBranch, &[0x2000_0000]),
            (Helper::Trap, &[0]),
            (Helper::StackCheck, &[0x2000_0000]),
        ];
        assert_eq!(
            work_due(&calls),
            [false, true, true, true, false, false],
            "MRS only reads, MSR PRIMASK may unmask, SEV, EPSR.T, the trap and the stack check end the run itself"
        );
        let thumb = Thumb::new(&CORTEX_M33);
        assert!(
            thumb.helper_may_make_work_due(HelperId(99), &[]),
            "unknown ids may"
        );
    }

    #[test]
    fn cpsid_masks_and_cannot_make_work_due_cpsie_can() {
        let calls: [(Helper, &[u64]); 4] = [
            (Helper::ChangeProcessorState, &[0b011]),
            (Helper::ChangeProcessorState, &[0b101]),
            (Helper::ChangeProcessorState, &[0b010]),
            (Helper::ChangeProcessorState, &[0b100]),
        ];
        assert_eq!(
            work_due(&calls),
            [false, false, true, true],
            "CPSID i/f, CPSIE i/f"
        );
    }

    /// Whether the block at 0 of `code` (halfwords; not fetchable after it), entered with ITSTATE `it` and cut
    /// after `max` instructions, leaves the default entry state, and how many bytes it covers.
    fn leaves_default(code: &[u16], it: ItState, max: u32) -> (bool, u32) {
        let mut fetch = |a: u32| code.get(a as usize / 2).copied();
        let start = BlockStart { pc: 0, entry: it };
        let t = Thumb::new(&CORTEX_M33)
            .translate(&mut fetch, start, Config::RESET, max)
            .unwrap();
        (t.leaves_default, t.len)
    }

    /// `Translation::leaves_default` is false exactly when the block ends inside an IT block: cut there by the
    /// cap or by a fetch failure (a whole block keeps an IT block that fits, so only a cap below its length
    /// cuts one that starts the block).
    #[test]
    fn blocks_cut_inside_an_it_block_leave_a_non_default_entry_state() {
        // ITTTT EQ; four ADDS r0, #1 in it; one after it.
        let code = [0xBF01, 0x3001, 0x3001, 0x3001, 0x3001, 0x3001];
        let none = ItState::NONE;
        assert_eq!(leaves_default(&code, none, 2), (false, 4), "cap inside");
        assert_eq!(leaves_default(&code, none, 5), (true, 10), "cap at its end");
        assert_eq!(
            leaves_default(&code, none, 32),
            (true, 12),
            "fetch failure after it"
        );
        assert_eq!(
            leaves_default(&code[..3], none, 32),
            (false, 6),
            "fetch failure inside"
        );
        // Entered at the third slot (two left, ITSTATE as `IT::advance` leaves it): cut after one, or after both.
        let third = ItState::new(0x04);
        assert_eq!(
            leaves_default(&code[1..], third, 1),
            (false, 2),
            "entered inside"
        );
        assert_eq!(
            leaves_default(&code[1..], third, 2),
            (true, 4),
            "entered, left"
        );
        // A block that cannot fit an IT block ends before it, in the default state.
        assert_eq!(
            leaves_default(&[0x3001, 0xBF01, 0x3001], none, 3),
            (true, 2),
            "IT left out"
        );
    }

    #[test]
    #[should_panic(expected = "trap id 2 was not produced")]
    fn foreign_trap_ids_are_a_bug() {
        let _ = Thumb::new(&CORTEX_M33).trap(TrapId(2));
    }

    #[test]
    fn helper_call_arguments_name_their_trap() {
        let trap = Trap::Usage(UsageFault::DivByZero);
        assert_eq!(Trap::of_helper_call(u64::from(trap.id().0)), trap);
    }

    #[test]
    #[should_panic(expected = "a trap id the helper's layout lists")]
    fn oversized_helper_call_arguments_are_a_bug() {
        let _ = Trap::of_helper_call(1 << 40);
    }

    #[test]
    fn wait_ids_map_back_to_their_waits() {
        let wait = crate::ids::Wait::Event(crate::ids::Width::Wide);
        assert_eq!(crate::ids::Wait::of_own_id(wait.id()), wait);
    }

    #[test]
    #[should_panic(expected = "wait id 9 was not produced")]
    fn foreign_wait_ids_are_a_bug() {
        let _ = crate::ids::Wait::of_own_id(sim_ir::WaitKind(9));
    }

    #[test]
    #[should_panic(expected = "helper id 99 was not produced")]
    fn foreign_helper_ids_are_a_bug() {
        let _ = Thumb::new(&CORTEX_M33).helper(HelperId(99));
    }
}
