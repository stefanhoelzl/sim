//! A test double of the core: guest state for the IR evaluator, the helper table of the Thumb front-end
//! (as far as single instructions from reset-like state need it) and a one-instruction step.

use std::collections::BTreeMap;

use sim_ir::eval::{Abort, EvalState, Exit, eval};
use sim_ir::{AccessKind, Block, HelperId, RegId, Size, Translation, TrapId, optimize};
use sim_isa::{BlockStart, InstructionSet, TranslateError};
use sim_isa_thumb::{
    Config, CostClass, CostTable, FpCheckKind, Helper, ItState, StateReg, Thumb, Trap, UsageFault,
    costs, flags,
};
use sim_types::Addr;

/// `UsageFault` UNALIGNED.
pub(crate) const UNALIGNED: Trap = Trap::Usage(UsageFault::Unaligned);

/// Translates through the instruction set of the U585's core in Thumb state without optional traps,
/// entered with ITSTATE `it`.
pub(crate) fn translate(
    fetch: &mut dyn FnMut(u32) -> Option<u16>,
    pc: u32,
    it: ItState,
    max: u32,
) -> Result<Translation, TranslateError> {
    let start = BlockStart { pc, entry: it };
    Thumb::new(&costs::CORTEX_M33).translate(fetch, start, Config::RESET, max)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cpu {
    /// r0-r15; r15 is the PC.
    pub(crate) regs: [u32; 16],
    /// The `r15` state field (target of conditional indirect branches).
    pub(crate) pc_field: u32,
    pub(crate) n: bool,
    pub(crate) z: bool,
    pub(crate) c: bool,
    pub(crate) v: bool,
    pub(crate) q: bool,
    pub(crate) ge: u8,
    pub(crate) it: u8,
    pub(crate) thumb: bool,
    pub(crate) mem: BTreeMap<u32, u8>,
    /// The local exclusive monitor.
    pub(crate) excl: bool,
    /// Instruction starts seen (pc, cycles).
    pub(crate) starts: Vec<(u32, u16)>,
    /// Helper calls seen.
    pub(crate) helpers: Vec<(Helper, Vec<u64>)>,
    /// Access kinds of the memory accesses seen.
    pub(crate) kinds: Vec<(AccessKind, bool)>,
    /// `CCR.UNALIGN_TRP` and `CCR.DIV_0_TRP`.
    pub(crate) unalign_trp: bool,
    pub(crate) div_0_trp: bool,
    /// S0-S31, FPSCR and `fp_ready`.
    pub(crate) s: [u32; 32],
    pub(crate) fpscr: u32,
    pub(crate) fp_ready: bool,
    /// The FP context the core keeps (privileged Thread mode, `FPCCR` at reset, no lazy state): CPACR,
    /// FPDSCR and CONTROL.FPCA.
    pub(crate) cpacr: u32,
    pub(crate) fpdscr: u32,
    pub(crate) fpca: bool,
    /// The limit of the active stack and the translation configuration bit that has blocks check SP writes
    /// against it (`Config::stack_limits`).
    pub(crate) splim: u32,
    pub(crate) stack_limits: bool,
}

/// How one instruction ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Completed,
    Exception(Trap),
    Wait,
}

impl Cpu {
    pub(crate) fn new(regs: [u32; 16], xpsr: u32) -> Self {
        let mut cpu = Self {
            regs,
            ..Self::default()
        };
        cpu.set_xpsr(xpsr);
        cpu
    }

    pub(crate) fn xpsr(&self) -> u32 {
        let flags = [self.n, self.z, self.c, self.v, self.q];
        let apsr = flags.iter().fold(0u32, |acc, f| acc << 1 | u32::from(*f)) << 27;
        let it = u32::from(self.it);
        apsr | (it & 3) << 25
            | u32::from(self.thumb) << 24
            | u32::from(self.ge) << 16
            | (it >> 2) << 10
    }

    pub(crate) fn set_xpsr(&mut self, x: u32) {
        let bit = |n: u32| x >> n & 1 == 1;
        (self.n, self.z, self.c, self.v, self.q) = (bit(31), bit(30), bit(29), bit(28), bit(27));
        self.thumb = bit(24);
        self.ge = ((x >> 16) & 0xF) as u8;
        self.it = (((x >> 10) & 0x3F) << 2 | (x >> 25) & 3) as u8;
    }

    pub(crate) fn write_bytes(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in (0u32..).zip(bytes) {
            self.mem.insert(addr.wrapping_add(i), *b);
        }
    }

    pub(crate) fn write_halfwords(&mut self, addr: u32, hws: &[u16]) {
        for (i, h) in (0u32..).zip(hws) {
            self.write_bytes(addr.wrapping_add(2 * i), &h.to_le_bytes());
        }
    }

    pub(crate) fn byte(&self, addr: u32) -> u8 {
        self.mem.get(&addr).copied().unwrap_or(0)
    }

    fn read(&self, addr: u32, size: Size) -> u32 {
        (0..size.bytes()).fold(0, |acc, i| {
            acc | u32::from(self.byte(addr.wrapping_add(i))) << (8 * i)
        })
    }

    /// The APSR as read by `MRS`.
    fn apsr(&self) -> u32 {
        self.xpsr() & 0xF80F_0000
    }

    fn mrs(&self, sysm: u64) -> u64 {
        if sysm & 4 == 0 {
            u64::from(self.apsr())
        } else {
            0
        }
    }

    /// `FpCheck` in privileged Thread mode with `FPCCR` at reset (ASPEN, no lazy state): NOCP unless
    /// CPACR.CP10 allows privileged access, then (`Execute`) a new FP context if FPCA is clear.
    fn fp_check(&mut self, kind: FpCheckKind) -> Result<(), Trap> {
        if !matches!(self.cpacr >> 20 & 3, 1 | 3) {
            return Err(Trap::Usage(UsageFault::NoCp));
        }
        if kind == FpCheckKind::Execute {
            if !self.fpca {
                self.fpca = true;
                self.fpscr = self.fpdscr;
            }
            self.fp_ready = true;
        }
        Ok(())
    }

    fn msr(&mut self, sel: u64, value: u64) {
        let (sysm, mask) = (sel & 0xFF, sel >> 8);
        if sysm >= 4 {
            return;
        }
        let x = value as u32;
        let mut new = self.xpsr();
        if mask & 2 != 0 {
            new = new & !0xF800_0000 | x & 0xF800_0000;
        }
        if mask & 1 != 0 {
            new = new & !0x000F_0000 | x & 0x000F_0000;
        }
        self.set_xpsr(new);
    }
}

impl EvalState for Cpu {
    type Fault = Trap;

    fn instr_start(&mut self, pc: u32, cycles: u16) {
        self.starts.push((pc, cycles));
    }

    fn reg(&mut self, reg: RegId) -> u64 {
        match StateReg::ALL[usize::from(reg.0)] {
            StateReg::Gpr(r) if r.index() == 15 => u64::from(self.pc_field),
            StateReg::Gpr(r) => u64::from(self.regs[usize::from(r.index())]),
            StateReg::N => u64::from(flags::encode_nz(self.n, false).0),
            StateReg::Z => u64::from(flags::encode_nz(false, self.z).1),
            StateReg::C => u64::from(self.c),
            StateReg::V => u64::from(self.v),
            StateReg::Q => u64::from(self.q),
            StateReg::Ge => u64::from(self.ge),
            StateReg::ItState => u64::from(self.it),
            StateReg::ExclValid => u64::from(self.excl),
            StateReg::S(s) => u64::from(self.s[usize::from(s.index())]),
            StateReg::Fpscr => u64::from(self.fpscr),
            StateReg::FpReady => u64::from(self.fp_ready),
            StateReg::Splim => u64::from(self.splim),
        }
    }

    fn set_reg(&mut self, reg: RegId, value: u64) {
        let flag = value & 1 == 1;
        match StateReg::ALL[usize::from(reg.0)] {
            StateReg::Gpr(r) if r.index() == 15 => self.pc_field = value as u32,
            StateReg::Gpr(r) => self.regs[usize::from(r.index())] = value as u32,
            StateReg::N => self.n = flags::n_of(value as u32),
            StateReg::Z => self.z = flags::z_of(value as u32),
            StateReg::C => self.c = flag,
            StateReg::V => self.v = flag,
            StateReg::Q => self.q = flag,
            StateReg::Ge => self.ge = value as u8,
            StateReg::ItState => self.it = value as u8,
            StateReg::ExclValid => self.excl = flag,
            StateReg::S(s) => self.s[usize::from(s.index())] = value as u32,
            StateReg::Fpscr => self.fpscr = value as u32,
            StateReg::FpReady => panic!("blocks never write fp_ready"),
            StateReg::Splim => panic!("blocks never write splim"),
        }
    }

    fn load(&mut self, addr: Addr, size: Size, kind: (AccessKind, bool)) -> Result<u32, Trap> {
        self.kinds.push(kind);
        Ok(self.read(addr.get(), size))
    }

    fn store(
        &mut self,
        addr: Addr,
        size: Size,
        value: u32,
        kind: (AccessKind, bool),
    ) -> Result<(), Trap> {
        self.kinds.push(kind);
        let bytes = value.to_le_bytes();
        self.write_bytes(addr.get(), &bytes[..size.bytes() as usize]);
        Ok(())
    }

    fn helper(&mut self, id: HelperId, args: &[u64]) -> Result<u64, Trap> {
        let helper = Helper::from_id(id).expect("known helper");
        self.helpers.push((helper, args.to_vec()));
        match helper {
            Helper::ReadSpecial => return Ok(self.mrs(args[0])),
            Helper::WriteSpecial => self.msr(args[0], args[1]),
            Helper::ArmStateBranch => self.thumb = false,
            Helper::Trap => {
                return Err(Trap::from_id(TrapId(args[0] as u16)).expect("known trap"));
            }
            Helper::ChangeProcessorState | Helper::SendEvent => {}
            Helper::FpCheck => self.fp_check(FpCheckKind::of_arg(args[0]))?,
            Helper::StackCheck => {
                if (args[0] as u32) < self.splim {
                    return Err(Trap::Usage(UsageFault::StackOverflow));
                }
            }
            Helper::Fp(op) => return Ok(op.eval(args)),
        }
        Ok(0)
    }
}

/// A cycle table with a different count for every cost class, so that the cycles of an instruction show its
/// class.
pub(crate) const DISTINCT: CostTable = CostTable::new(distinct_cycles);

/// The cycles of `class` in [`DISTINCT`].
pub(crate) fn distinct_cycles(class: CostClass) -> u16 {
    match class {
        CostClass::Alu => 1,
        CostClass::AluPc => 2,
        CostClass::Multiply => 3,
        CostClass::MultiplyAccumulate => 4,
        CostClass::MultiplyLong => 5,
        CostClass::Divide => 6,
        CostClass::Load => 7,
        CostClass::LoadPc => 8,
        CostClass::LoadDual => 9,
        CostClass::Store => 10,
        CostClass::StoreDual => 11,
        CostClass::LoadExclusive => 12,
        CostClass::StoreExclusive => 13,
        CostClass::Branch => 14,
        CostClass::TableBranch => 15,
        CostClass::It => 16,
        CostClass::System => 17,
        CostClass::Barrier => 18,
        CostClass::Hint => 19,
        CostClass::Wait => 20,
        CostClass::Exception => 21,
        CostClass::FpData => 22,
        CostClass::FpDivide => 23,
        CostClass::FpMac => 24,
        CostClass::LoadMultiple(n) => 100 + u16::from(n),
        CostClass::StoreMultiple(n) => 200 + u16::from(n),
    }
}

/// Translates the block at the PC (at most `max` instructions).
pub(crate) fn translate_at(cpu: &Cpu, max: u32) -> Translation {
    translate_at_with(Thumb::new(&costs::CORTEX_M33), cpu, max)
}

/// [`translate_at`] with the thumb `isa`.
pub(crate) fn translate_at_with(isa: Thumb, cpu: &Cpu, max: u32) -> Translation {
    let mut fetch = |a: u32| Some(cpu.read(a, Size::Half) as u16);
    let cfg = Config {
        thumb: cpu.thumb,
        unalign_trp: cpu.unalign_trp,
        div_0_trp: cpu.div_0_trp,
        stack_limits: cpu.stack_limits,
    };
    let start = BlockStart {
        pc: cpu.regs[15],
        entry: ItState::new(cpu.it),
    };
    isa.translate(&mut fetch, start, cfg, max)
        .unwrap_or_else(|e| panic!("no block at {:#x}: {e:?}", cpu.regs[15]))
}

/// Runs `block` on `cpu` and updates the PC.
pub(crate) fn run(cpu: &mut Cpu, block: &Block, len: u32) -> Outcome {
    let pc = cpu.regs[15];
    match eval(block, cpu) {
        Ok(Exit::Jump(next)) => {
            cpu.regs[15] = next;
            Outcome::Completed
        }
        Ok(Exit::Indirect(next)) => {
            // An EXC_RETURN candidate in Thread mode is an ordinary interworking branch (BranchCall).
            cpu.thumb = cpu.thumb && (next < 0xFF00_0000 || next & 1 == 1);
            cpu.regs[15] = next & !1;
            Outcome::Completed
        }
        Ok(Exit::Wait(_)) => {
            cpu.regs[15] = pc.wrapping_add(len);
            Outcome::Wait
        }
        Ok(Exit::Trap(id)) => Outcome::Exception(Trap::from_id(id).expect("known trap")),
        Err(Abort { fault, .. }) => Outcome::Exception(fault),
    }
}

/// Executes one instruction, checking that the optimized block behaves like the unoptimized one.
pub(crate) fn step(cpu: &mut Cpu) -> Outcome {
    exec(cpu, 1).0
}

/// Executes the block at the PC (at most `max` instructions), checking that the optimized block behaves
/// like the unoptimized one.
pub(crate) fn exec(cpu: &mut Cpu, max: u32) -> (Outcome, Translation) {
    let t = translate_at(cpu, max);
    let mut optimized = t.block.clone();
    optimize(&mut optimized);
    // The passes keep the block well-formed (IR replay, A-no-debug-checks #12).
    optimized.assert_well_formed();
    let mut reference = cpu.clone();
    let expected = run(&mut reference, &t.block, t.len);
    let outcome = run(cpu, &optimized, t.len);
    if outcome == Outcome::Completed {
        // The `r15` state field is scratch: only its use inside the block matters.
        reference.pc_field = cpu.pc_field;
        assert_eq!(
            *cpu, reference,
            "optimized block differs at {:#x}",
            reference.regs[15]
        );
    }
    assert_eq!(outcome, expected);
    (outcome, t)
}
