use sim_vectors::conformance;
use sim_vectors::format::SPSEL;

use super::*;

#[test]
fn unicorn_reproduces_the_conformance_cases() {
    let mut unicorn = Unicorn::new().unwrap();
    assert_eq!(conformance::failures(&mut unicorn), Vec::<String>::new());
    assert_eq!(unicorn.name(), "unicorn");
    assert!(format!("{unicorn:?}").starts_with("Unicorn { dirty: "));
}

#[test]
fn a_store_outside_the_ram_is_a_bus_fault_and_leaves_nothing_to_zero() {
    let mut unicorn = Unicorn::new().unwrap();
    let mut state = initial();
    state.regs[2] = 0x3000_0000;
    state.mem.clear();
    // STR r1, [r2]
    assert_eq!(
        unicorn.step(&state, Insn::Narrow(0x6011)),
        Ok(Outcome::Exception(Exception::BusFault))
    );
    assert!(in_ram(&Access {
        addr: layout::DATA,
        size: 4,
        write: true
    }));
    assert!(!in_ram(&Access {
        addr: layout::STACK_TOP - 2,
        size: 4,
        write: true
    }));
    // The next step runs: no write of the unmapped address to undo.
    assert!(matches!(
        unicorn.step(&initial(), Insn::Narrow(0xbf00)),
        Ok(Outcome::Final(_))
    ));
}

#[test]
fn unicorn_traces_the_accesses_of_a_step() {
    let mut unicorn = Unicorn::new().unwrap();
    let mut regs = [0; 16];
    regs[2] = layout::DATA + 0x10;
    regs[13] = layout::STACK_TOP - 0x100;
    regs[15] = layout::CODE;
    let initial = State {
        regs,
        xpsr: XPSR_T,
        msp: layout::STACK_TOP - 0x100,
        psp: layout::STACK_TOP - 0x200,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: vec![],
        exclusive: None,
    };
    // LDR r0, [r2]
    unicorn.step(&initial, Insn::Narrow(0x6810)).unwrap();
    assert_eq!(
        unicorn.accesses(),
        [Access {
            addr: layout::DATA + 0x10,
            size: 4,
            write: false
        }]
    );
}

/// The stand-in for QEMU: an oracle that raises UNDEFINSTR for every instruction.
struct StandIn;

impl Oracle for StandIn {
    fn name(&self) -> &'static str {
        "qemu"
    }

    fn step(&mut self, _: &State, _: Insn) -> Result<Outcome, OracleError> {
        Ok(Outcome::Exception(Exception::UndefInstr))
    }
}

/// Unicorn, which traces, and the other; one that doesn't start is the error.
#[test]
fn the_oracles_are_unicorn_and_qemu() {
    let mut oracles = both(|| Ok(StandIn)).unwrap();
    assert_eq!(oracles.names(), ["unicorn", "qemu"]);
    assert_eq!(oracles.tracing.name(), "unicorn");
    let second = oracles.others[0].step(&initial(), Insn::Narrow(0xbf00));
    assert_eq!(second, Ok(Outcome::Exception(Exception::UndefInstr)));
    let failed = both(|| Err::<StandIn, _>(OracleError::Io("no qemu".into())));
    assert_eq!(failed.err(), Some(OracleError::Io("no qemu".into())));
}

#[test]
fn unicorns_exception_numbers() {
    // QEMU 5's EXCP_* numbers (target/arm/cpu.h).
    let expect = [
        (1, Exception::UndefInstr),
        (2, Exception::Svc),
        (3, Exception::BusFault),
        (4, Exception::Unaligned),
        (22, Exception::Unaligned),
        (7, Exception::Bkpt),
        (17, Exception::NoCp),
        (18, Exception::InvState),
        (19, Exception::StackOverflow),
        (21, Exception::SecureFault),
        (5, Exception::Other("unicorn intr 5".into())),
    ];
    for (n, kind) in expect {
        assert_eq!(exception(n), kind, "{n}");
    }
}

#[test]
fn an_exception_counts_only_where_the_pc_didnt_move_but_svc() {
    let pc = 0x100;
    let ran = |error, intr| Ran { error, intr };
    assert_eq!(raised(pc, pc + 2, ran(None, Some(2))), Some(Exception::Svc));
    assert_eq!(raised(pc, pc + 2, ran(Some(Stop::Invalid), Some(18))), None);
    assert_eq!(
        raised(pc, pc, ran(None, Some(1))),
        Some(Exception::UndefInstr)
    );
    assert_eq!(raised(pc, pc, ran(None, None)), None);
    assert_eq!(
        raised(pc, pc, ran(Some(Stop::Invalid), None)),
        Some(Exception::UndefInstr)
    );
    assert_eq!(
        raised(pc, pc, ran(Some(Stop::Unmapped), None)),
        Some(Exception::BusFault)
    );
    assert_eq!(
        raised(pc, pc, ran(Some(Stop::Other("NOMEM")), None)),
        Some(Exception::Other("unicorn NOMEM".into()))
    );
}

/// An engine whose call number `fail_at` fails, and otherwise answers as a target where every instruction completes
/// and the prelude ends where it should.
#[derive(Default)]
struct Fake {
    calls: usize,
    fail_at: usize,
    regs: std::collections::BTreeMap<String, u32>,
    prelude_end: Option<u32>,
}

impl Fake {
    fn call(&mut self) -> Result<(), OracleError> {
        self.calls += 1;
        if self.calls == self.fail_at {
            Err(OracleError::Engine("injected".into()))
        } else {
            Ok(())
        }
    }
}

/// The fake, in a `RefCell` so the reads, which take `&self`, count as calls too.
struct Counted(std::cell::RefCell<Fake>);

impl Engine for Counted {
    fn restore(&mut self) -> Result<(), OracleError> {
        self.0.get_mut().call()
    }

    fn write_mem(&mut self, _: u32, _: &[u8]) -> Result<(), OracleError> {
        self.0.get_mut().call()
    }

    fn read_mem(&self, _: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        self.0.borrow_mut().call().map(|()| vec![0; len])
    }

    fn write_reg(&mut self, reg: Reg, value: u32) -> Result<(), OracleError> {
        let fake = self.0.get_mut();
        fake.call()?;
        fake.regs.insert(format!("{reg:?}"), value);
        Ok(())
    }

    fn read_reg(&self, reg: Reg) -> Result<u32, OracleError> {
        let mut fake = self.0.borrow_mut();
        fake.call()?;
        Ok(fake.regs.get(&format!("{reg:?}")).copied().unwrap_or(0))
    }

    fn run(&mut self, pc: u32, until: u32) -> Result<Ran, OracleError> {
        let fake = self.0.get_mut();
        fake.call()?;
        let end = if pc == layout::PRELUDE {
            fake.prelude_end.unwrap_or(until)
        } else {
            until
        };
        fake.regs.insert(format!("{:?}", Reg::R(15)), end);
        // The instruction drops the privilege: the special registers are read in Handler mode.
        if pc != layout::PRELUDE {
            fake.regs.insert(format!("{:?}", Reg::Control), 1);
        }
        Ok(Ran {
            error: None,
            intr: None,
        })
    }

    fn accesses(&self) -> &[Access] {
        &[]
    }
}

fn initial() -> State {
    let mut regs = [0; 16];
    regs[13] = layout::STACK_TOP - 0x400;
    regs[15] = layout::CODE;
    State {
        regs,
        xpsr: XPSR_T,
        msp: layout::STACK_TOP - 0x100,
        psp: layout::STACK_TOP - 0x400,
        primask: 1,
        faultmask: 0,
        basepri: 0x10,
        control: SPSEL,
        mem: vec![sim_vectors::format::Block {
            addr: layout::DATA,
            data: vec![1, 2, 3, 4],
        }],
        exclusive: None,
    }
}

#[test]
fn every_engine_failure_surfaces() {
    let mut k = 1;
    loop {
        let fake = Fake {
            fail_at: k,
            ..Fake::default()
        };
        let mut unicorn = Unicorn::with_engine(Counted(std::cell::RefCell::new(fake)));
        let steps = unicorn
            .step(&initial(), Insn::Narrow(0xbf00))
            .and_then(|_| unicorn.step(&initial(), Insn::Narrow(0xbf00)));
        match steps {
            Ok(outcome) => {
                assert!(matches!(outcome, Outcome::Final(_)));
                break;
            }
            Err(e) => assert_eq!(e, OracleError::Engine("injected".into())),
        }
        k += 1;
    }
    assert!(k > 30, "{k}");
}

#[test]
fn a_prelude_that_doesnt_end_where_its_code_does_is_an_error() {
    let fake = Fake {
        prelude_end: Some(0x1234),
        ..Fake::default()
    };
    let mut unicorn = Unicorn::with_engine(Counted(std::cell::RefCell::new(fake)));
    let err = unicorn.step(&initial(), Insn::Narrow(0xbf00)).unwrap_err();
    assert!(err.to_string().contains("prelude"), "{err}");
}

/// A store in each window and in the oracles' Non-secure area completes; one just outside them, or in the Secure
/// area, which Unicorn doesn't map, is a bus fault.
#[test]
fn unicorn_maps_the_windows_and_the_non_secure_area_alone() {
    let mut unicorn = Unicorn::new().unwrap();
    let store = |unicorn: &mut Unicorn, at: u32| {
        let mut state = initial();
        state.regs[2] = at;
        state.mem.clear();
        // STR r1, [r2]
        unicorn.step(&state, Insn::Narrow(0x6011)).unwrap()
    };
    for (start, size) in MAPPED {
        for at in [start, start + size - 4] {
            let outcome = store(&mut unicorn, at);
            assert!(matches!(outcome, Outcome::Final(_)), "{at:#x}: {outcome:?}");
        }
    }
    for at in [
        layout::CODE - 4,
        layout::CODE + layout::CODE_SIZE,
        layout::DATA - 4,
        layout::STACK_TOP,
        layout::NON_SECURE - 4,
        layout::NON_SECURE + layout::NON_SECURE_SIZE,
        layout::PRELUDE_SECURE,
    ] {
        assert_eq!(
            store(&mut unicorn, at),
            Outcome::Exception(Exception::BusFault),
            "{at:#x}"
        );
    }
    assert_eq!(
        MAPPED,
        [
            (layout::CODE, layout::CODE_SIZE),
            (layout::DATA, layout::DATA_SIZE),
            (layout::STACK, layout::STACK_SIZE),
            (layout::NON_SECURE, layout::NON_SECURE_SIZE),
        ]
    );
}

/// The engine of the fake, which records the addresses written in the list it shares.
struct Recorded(Counted, std::rc::Rc<std::cell::RefCell<Vec<u32>>>);

impl Engine for Recorded {
    fn restore(&mut self) -> Result<(), OracleError> {
        self.0.restore()
    }

    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        self.1.borrow_mut().push(addr);
        self.0.write_mem(addr, data)
    }

    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        self.0.read_mem(addr, len)
    }

    fn write_reg(&mut self, reg: Reg, value: u32) -> Result<(), OracleError> {
        self.0.write_reg(reg, value)
    }

    fn read_reg(&self, reg: Reg) -> Result<u32, OracleError> {
        self.0.read_reg(reg)
    }

    fn run(&mut self, pc: u32, until: u32) -> Result<Ran, OracleError> {
        self.0.run(pc, until)
    }

    fn accesses(&self) -> &[Access] {
        self.0.accesses()
    }
}

/// Unicorn runs only the prelude's Non-secure part, at its Non-secure address, so it stays Secure; it never writes
/// the Secure part.
#[test]
fn unicorn_runs_only_the_preludes_non_secure_part() {
    let written = std::rc::Rc::default();
    let fake = Counted(std::cell::RefCell::new(Fake::default()));
    let mut unicorn = Unicorn::with_engine(Recorded(fake, std::rc::Rc::clone(&written)));
    assert!(matches!(
        unicorn.step(&initial(), Insn::Narrow(0xbf00)),
        Ok(Outcome::Final(_))
    ));
    let written = written.borrow();
    assert!(written.contains(&layout::PRELUDE));
    assert!(!written.contains(&layout::PRELUDE_SECURE));
}

/// A load from the word after the stack window, which Unicorn doesn't map, is traced, so the generator drops its case
/// as outside the windows; the step is a bus fault.
#[test]
fn unicorn_traces_a_load_from_unmapped_memory() {
    let mut unicorn = Unicorn::new().unwrap();
    let mut state = initial();
    state.regs[2] = layout::STACK_TOP;
    state.mem.clear();
    // LDR r0, [r2]
    assert_eq!(
        unicorn.step(&state, Insn::Narrow(0x6810)),
        Ok(Outcome::Exception(Exception::BusFault))
    );
    assert_eq!(
        unicorn.accesses(),
        [Access {
            addr: layout::STACK_TOP,
            size: 4,
            write: false
        }]
    );
}
