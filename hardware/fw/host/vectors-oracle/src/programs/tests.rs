//! The programs' mode against a fake core ([`fake`]), which plays a program by a closure.

mod edges;
mod fake;

use super::*;
use fake::{BKPT, Core, Fake, HALTED, Play, Stop, VCATCH, mpu};
use std::cell::RefCell;
use std::rc::Rc;

/// The registers and bits of the manual that the tests name.
const DATA: u32 = 0x2001_8000;
const NVIC_ISPR1: u32 = 0xE000_E204;
const PENDSVSET: u32 = 1 << 28;

/// An image: the main stack's top, the entry, `tag`, and at `0x2000_0010` a BKPT 7 and a BKPT 9.
fn image(tag: u32) -> Vec<u8> {
    let words = [0x2001_D000, 0x2000_0011, tag, 0, 0xBE09_BE07];
    words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect()
}

/// The program `name` whose image has the tag `tag`.
fn program(name: &str, tag: u32) -> Program {
    Program {
        name: name.into(),
        hash: tag.into(),
        image: image(tag),
    }
}

/// The group `g` of `programs`, without results so far.
fn group(programs: &[Program]) -> Group {
    Group {
        name: "g".into(),
        programs: programs.to_vec(),
        old: None,
    }
}

/// A program that halts at the BKPT 7.
fn halts(core: &mut Core) -> Stop {
    core.regs.insert(15, 0x2000_0010);
    Stop::Halt(BKPT)
}

/// The outcome of the program that `play` plays, and the fake after the session, released and with nothing wrong.
fn outcome(play: Play) -> (Result<Outcome, Error>, Fake) {
    let mut fake = Fake::new(play);
    let r = session(&mut fake, |p| p.outcome(&image(1)).map(|r| r.outcome));
    assert_eq!(fake.wrong, [""; 0]);
    assert!(fake.released());
    (r, fake)
}

/// The error of the program that `play` plays.
fn error(play: Play) -> String {
    outcome(play)
        .0
        .expect_err("the program fails its case")
        .to_string()
}

/// A register's write by the debugger: `DCRDR`, then `DCRSR` with `REGWnR`.
fn reg_write(sel: u32, v: u32) -> [(u32, Vec<u32>); 2] {
    [(0xE000_EDF8, vec![v]), (0xE000_EDF4, vec![1 << 16 | sel])]
}

/// `DHCSR` with its key and the control bits `bits`.
fn dhcsr(bits: u32) -> (u32, Vec<u32>) {
    (0xE000_EDF0, vec![0xA05F_0000 | bits])
}

/// A write of one word.
fn one(a: u32, v: u32) -> (u32, Vec<u32>) {
    (a, vec![v])
}

/// The writes of the setup: the halt at reset, then the reset's catch while a program runs; the windows; TIM6's clock;
/// and the fences.
fn setup_writes() -> Vec<(u32, Vec<u32>)> {
    let regions = vec![
        0x2000_0006,
        0x2000_FFE1,
        0x2001_8003,
        0x2001_AFE1,
        0x2001_B003,
        0x2001_CFE1,
        0x4000_1003,
        0x4000_13E3,
    ];
    vec![
        dhcsr(0b0011),
        one(0xE000_EDFC, 1),
        one(0xE000_ED0C, 0x05FA_0004),
        dhcsr(0b1011),
        one(0xE000_EDFC, 0),
        one(0xE000_EDFC, 1),
        (0x2000_0000, vec![0; 0x4000]),
        (0x2001_8000, vec![0; 0xC00]),
        (0x2001_B000, vec![0; 0x800]),
        one(0x4602_0C9C, 1 << 4),
        one(0xE000_ED94, 0),
        one(0xE000_EDC0, 0xFF),
        one(0xE000_ED98, 0),
        (0xE000_ED9C, regions),
        one(0xE000_ED98, 4),
        (0xE000_ED9C, vec![0; 8]),
        one(0xE000_ED94, 3),
    ]
}

/// The writes of a program: the scrub, TIM6 first, then the FPU, CPACR its last; the load; and the run in two writes, `C_MASKINTS` in the first.
fn program_writes() -> Vec<(u32, Vec<u32>)> {
    let mut writes = vec![
        one(0x4602_0C74, 1 << 4),
        one(0x4602_0C74, 0),
        one(0x4000_1014, 1),
        // FPCCR, FPCAR, and FPDSCR.
        (0xE000_EF34, vec![0xC000_0000, 0, 0]),
    ];
    // S0 to S31, FPSCR, and CONTROL with the masks.
    writes.extend(
        (0x40..0x60)
            .chain([0x21, 0x14])
            .flat_map(|sel| reg_write(sel, 0)),
    );
    writes.extend([
        one(0xE000_ED88, 0),
        one(0xE000_ED0C, 0x05FA_0002),
        (0xE000_E010, vec![0; 3]),
        (0xE000_E180, vec![u32::MAX; 4]),
        (0xE000_E280, vec![u32::MAX; 4]),
        (0xE000_E400, vec![0; 32]),
        one(0xE000_ED04, 0x0A00_0000),
        (0xE000_ED18, vec![0; 4]),
        (0xE000_ED28, vec![u32::MAX, u32::MAX, 0x1F]),
        (0x2001_B000, vec![0; 0x800]),
        (
            0x2000_0000,
            vec![0x2001_D000, 0x2000_0011, 1, 0, 0xBE09_BE07],
        ),
        one(0xE000_ED08, 0x2000_0000),
        one(0xE000_E010, 4),
        one(0xE000_EF34, 0xC000_0000),
    ]);
    let rest = [
        (10, DATA),
        (11, 0xE000_E000),
        (12, 0),
        (14, u32::MAX),
        (0x10, 1 << 24),
        (0x11, 0x2001_D000),
        (0x12, 0x2001_C000),
        (0x1E, 0),
        (0x1F, 0),
        (0x14, 0),
        (15, 0x2000_0010),
    ];
    let regs = (0..10).map(|n| (n, 0)).chain(rest);
    writes.extend(regs.flat_map(|(sel, v)| reg_write(sel, v)));
    writes.extend([dhcsr(0b0011), dhcsr(0b0001)]);
    writes
}

/// The host's writes of a session with one program, in their order, each address and word by the manual's registers;
/// between the run and the release, the collect writes no more than a read needs, `DCRSR` and `MPU_RNR`.
#[test]
fn a_session_writes_in_the_designs_order() {
    let (r, fake) = outcome(Box::new(halts));
    assert_eq!(r.expect("the program ends").end(), End::Bkpt(7));
    let expected = [setup_writes(), program_writes()].concat();
    let (ran, rest) = fake.writes.split_at(expected.len());
    assert_eq!(ran, expected);
    let release = rest.iter().position(|w| w.0 == 0xE000_EDF0);
    let (collect, release) = rest.split_at(release.expect("the release halts the core"));
    let reads = |w: &(u32, Vec<u32>)| matches!(w.0, 0xE000_EDF4 | 0xE000_ED98);
    assert!(collect.iter().all(reads), "{collect:x?}");
    let expected = [
        dhcsr(0b0011),
        dhcsr(0b1011),
        one(0xE000_EDFC, 0),
        one(0xE000_ED0C, 0x05FA_0004),
        dhcsr(0),
    ];
    assert_eq!(release, expected);
}

/// The outcome of a program that leaves a value of its own in every register, and halts at the BKPT 9.
fn left_everywhere() -> Outcome {
    let (r, _) = outcome(Box::new(|core| {
        core.regs.extend((0..=12).map(|n| (n, 0x100 + n)));
        core.regs.extend([
            (13, 0x2001_CFE0),
            (14, 0xFFFF_FFB8),
            (15, 0x2000_0012),
            (0x10, 0x0100_000E),
            (0x11, 0x2001_CFE0),
            (0x12, 0x2001_BFE0),
            (0x14, 0x0301_4001),
            (0x1E, 8),
            (0x1F, 16),
        ]);
        core.set(DATA + 0x100, 0x1200);
        core.set(0xE000_E47C, 0xF0);
        core.set(0xE000_ED20, 0xF0_0000);
        core.set(ICSR, PENDSVSET | 14 << 12 | 0x80E);
        Stop::Halt(BKPT)
    }));
    r.expect("the program ends")
}

/// The outcome holds the core registers by their selectors.
#[test]
fn an_outcome_holds_the_core_registers() {
    let r = left_everywhere();
    let s = r.state();
    let regs = (0x100..=0x10C).chain([0x2001_CFE0, 0xFFFF_FFB8, 0x2000_0012]);
    assert_eq!(s.regs.to_vec(), regs.collect::<Vec<u32>>());
    let special = [s.xpsr, s.msp, s.psp, s.msplim, s.psplim];
    assert_eq!(special, [0x0100_000E, 0x2001_CFE0, 0x2001_BFE0, 8, 16]);
    let masks = [s.primask, s.basepri, s.faultmask, s.control];
    assert_eq!(masks, [1, 0x40, 1, 3]);
}

/// The outcome holds the end, the data window's bytes, and the system registers, VECTPENDING among them, which
/// `C_MASKINTS` would hide.
#[test]
fn an_outcome_holds_the_end_the_data_and_the_system_registers() {
    let r = left_everywhere();
    assert_eq!(r.end(), End::Bkpt(9));
    let write = &r.state().writes[0];
    assert_eq!((write.addr, &write.data[..]), (DATA + 0x101, &[0x12][..]));
    let system = [0xE000_E47C, 0xE000_ED20, ICSR].map(|a| r.system()[&a]);
    assert_eq!(system, [0xF0, 0xF0_0000, PENDSVSET | 14 << 12 | 0x80E]);
}

/// VECTPENDING shows also where the host halts the core: at a lockup, and at a sleep, which takes the whole limit.
#[test]
fn a_lockup_and_a_sleep_are_ends() {
    for (stop, end) in [(Stop::Lockup, End::Lockup), (Stop::Sleep, End::Sleep)] {
        let (r, _) = outcome(Box::new(move |core| {
            core.set(ICSR, PENDSVSET | 14 << 12);
            stop
        }));
        let r = r.expect("the program ends");
        assert_eq!(r.end(), end);
        assert_eq!(r.system()[&ICSR], PENDSVSET | 14 << 12);
    }
}

/// A result keeps what the outcome leaves out: the stack window's bytes and `SYST_CVR`; two runs may differ there.
#[test]
fn a_result_keeps_what_the_outcome_leaves_out() {
    let mut count = 0x7CE;
    let mut fake = Fake::new(Box::new(move |core| {
        core.set(0x2001_CFF8, 0x2000_0252);
        core.set(0xE000_E018, count);
        count += 1;
        halts(core)
    }));
    let how = How {
        all: true,
        verify: true,
    };
    let r = session(&mut fake, |p| p.record(&[group(&[program("a", 1)])], how));
    let (files, _) = r.expect("the record succeeds");
    let text = files[0].to_text().expect("the results render");
    assert!(
        text.ends_with("|SYST_CVR=7ce w=2001cff8:5202 w=2001cffb:20\n"),
        "{text}"
    );
}

/// A program that runs on at the limit, or that sleeps and wakes, has no end.
#[test]
fn a_program_without_an_end_fails() {
    for stop in [Stop::Runs, Stop::Wakes] {
        let e = error(Box::new(move |_| stop));
        assert!(e.contains("no end within 300 ms"), "{stop:?}: {e}");
    }
}

/// A core that reset halts at the reset's catch, so the flash image runs at the release alone; a reset that the host saw
/// only in `S_RESET_ST`, which the first read clears, fails too,
/// as do a reset that only a register's read shows, and the catch alone.
#[test]
fn a_program_that_resets_the_core_fails() {
    for stop in [
        Stop::Resets,
        Stop::ResetsThenHalts,
        Stop::ResetsThenLocks,
        Stop::ResetsInTheCollect,
        Stop::Halt(VCATCH),
    ] {
        let (r, fake) = outcome(Box::new(move |_| stop));
        let e = r.expect_err("the program fails").to_string();
        assert!(e.contains("the core reset"), "{stop:?}: {e}");
        assert_eq!(fake.core.flash_ran, 1);
    }
}

/// A halt that no BKPT made fails, and a core that a halt request doesn't stop.
#[test]
fn a_halt_that_isnt_a_bkpt_fails() {
    let e = error(Box::new(|_| Stop::Halt(HALTED)));
    assert!(e.contains("a halt without a BKPT, DFSR 0x1"), "{e}");
    let mut fake = Fake::new(Box::new(|_| Stop::Runs));
    let r = session(&mut fake, |p| {
        p.d.t.no_halt = true;
        p.outcome(&image(1))
    });
    let e = r.expect_err("the core runs on").to_string();
    assert!(e.contains("the core doesn't halt"), "{e}");
}

/// A `MemManage` fault is an access outside the fences, and a program that wrote the MPU changed them.
#[test]
fn a_program_that_leaves_its_fences_fails() {
    let e = error(Box::new(|core| {
        core.set(CFSR, 0x82);
        halts(core)
    }));
    assert!(
        e.contains("outside the fences: CFSR 0x82, pc 0x20000010"),
        "{e}"
    );
    for at in [MPU_CTRL, mpu(0, 0xE000_EDA0), mpu(4, 0xE000_EDB8)] {
        let e = error(Box::new(move |core| {
            core.set(at, 0x40);
            halts(core)
        }));
        assert!(e.contains("the fences changed"), "{at:#x}: {e}");
    }
}

/// An image without a table fails before the core runs.
#[test]
fn an_image_without_a_table_fails() {
    let mut fake = Fake::new(Box::new(|_| Stop::Runs));
    let e = session(&mut fake, |p| p.outcome(&[0; 4])).expect_err("the image fails");
    assert!(e.to_string().contains("an image of 4 bytes"), "{e}");
}

/// What a program sees when it starts: the core registers, and every word that isn't 0 but the debugger's and the MPU's.
type Seen = (BTreeMap<u32, u32>, BTreeMap<u32, u32>);

/// A program that leaves everything another could see changes nothing for the next: its line high with its interrupt
/// pending, a pended `SVCall`, active exceptions, the NVIC, the masks, faults, the FPU, the windows, and a longer image.
#[test]
fn a_program_sees_nothing_of_the_one_before() {
    let seen: Rc<RefCell<Vec<Seen>>> = Rc::default();
    let log = Rc::clone(&seen);
    let play = move |core: &mut Core| {
        let own = |a: &u32| (0xF000_0000..).contains(a) || *a == 0x4002_2040;
        let mem = core.mem.iter().filter(|(a, _)| !own(a));
        log.borrow_mut()
            .push((core.regs.clone(), mem.map(|(a, w)| (*a, *w)).collect()));
        for a in (0xE000_E100..0xE000_E110)
            .chain(0xE000_E200..0xE000_E210)
            .chain(0xE000_E300..0xE000_E310)
            .chain(0xE000_E400..0xE000_E480)
            .chain(0xE000_E010..0xE000_E01C)
            .chain(0xE000_ED18..0xE000_ED28)
            .chain(0x2001_B000..0x2001_D000)
            .chain([DATA, DATA + 0x2FFC, 0xE000_ED2C, 0x4000_100C])
            .chain([0xE000_ED88, 0xE000_EF34, 0xE000_EF38, 0xE000_EF3C])
            .filter(|a| a % 4 == 0)
        {
            core.set(a, u32::MAX);
        }
        core.set(CFSR, 0xFFFF_0000);
        core.set(ICSR, PENDSVSET | 1 << 26);
        let special = [14, 0x10, 0x11, 0x12, 0x14, 0x1E, 0x1F, 0x21];
        for sel in (0..=12).chain(special).chain(0x40..0x60) {
            core.regs.insert(sel, 0x0101_010B);
        }
        halts(core)
    };
    let mut fake = Fake::new(Box::new(play));
    let tailed = [image(1), vec![0xFF; 64]].concat();
    session(&mut fake, |p| {
        p.outcome(&image(1))?;
        p.outcome(&tailed)?;
        p.outcome(&image(1))
    })
    .expect("the programs end");
    let seen = seen.borrow();
    assert_eq!(seen[2], seen[0]);
    assert_eq!(seen[0].1.get(&NVIC_ISPR1), None);
    assert_eq!(seen[0].1.get(&0x4000_1010), Some(&1), "the update flag");
    assert_eq!(seen[0].1.get(&0xE000_E010), Some(&4), "SYST_CSR");
    assert_eq!(seen[0].1.get(&0xE000_EF34), Some(&0xC000_0000), "FPCCR");
}

/// A board with TZEN 1 or an RDP level other than 0 is refused before any write.
#[test]
fn a_refused_board_sees_no_write() {
    for optr in [0x9BEF_F8AA, 0x1BEF_F8BB] {
        let mut fake = Fake::new(Box::new(halts));
        fake.core.set(0x4002_2040, optr);
        let r: Result<(), Error> = session(&mut fake, |_| Ok(()));
        assert_eq!(r, Err(Error::Refused(optr)));
        assert_eq!(fake.writes, []);
    }
}

/// The tags of the programs that `fake` ran, by the third word of the image.
fn tags() -> (Rc<RefCell<Vec<u32>>>, Play) {
    let ran: Rc<RefCell<Vec<u32>>> = Rc::default();
    let log = Rc::clone(&ran);
    let play = move |core: &mut Core| {
        let tag = core.word(0x2000_0008);
        log.borrow_mut().push(tag);
        core.set(DATA, tag);
        halts(core)
    };
    (ran, Box::new(play))
}

/// The records of `groups` by `how`, and the tags of the programs that ran.
fn record(groups: &[Group], how: How) -> (Vec<ResultFile>, usize, Vec<u32>) {
    let (ran, play) = tags();
    let mut fake = Fake::new(play);
    let (files, n) = session(&mut fake, |p| p.record(groups, how)).expect("the record succeeds");
    let ran = ran.borrow().clone();
    (files, n, ran)
}

/// A record has a result per program in the programs' order, with the board's identity, the hash, and the image; under
/// `--verify` each runs twice, the second time in the reverse order over all groups.
#[test]
fn a_record_runs_every_program() {
    let mut second = group(&[program("c", 3)]);
    second.name = "h".into();
    let groups = [group(&[program("a", 1), program("b", 2)]), second];
    let (files, n, ran) = record(&groups, How::default());
    assert_eq!((n, ran), (3, vec![1, 2, 3]));
    assert_eq!(
        (files[0].group.as_str(), files[1].group.as_str()),
        ("g", "h")
    );
    assert_eq!(files[0].idcode, 0x3007_6482);
    let b = &files[0].results[1];
    let b = &b.run;
    assert_eq!((b.name.as_str(), b.hash, &b.image), ("b", 2, &image(2)));
    assert_eq!(b.outcome.state().writes[0].data, [2]);
    let how = How {
        all: false,
        verify: true,
    };
    let (again, n, ran) = record(&groups, how);
    assert_eq!((again, n, ran), (files, 3, vec![1, 2, 3, 3, 2, 1]));
}

/// A result of this board and of the program's hash stays; one of another hash, of another board, or of no program
/// goes; `--all` runs every program.
#[test]
fn a_record_keeps_its_current_results() {
    let (files, ..) = record(
        &[group(&[program("a", 1), program("b", 2)])],
        How::default(),
    );
    let mut g = group(&[program("a", 1), program("b", 3), program("c", 4)]);
    g.old = Some(files[0].clone());
    let (new, n, ran) = record(std::slice::from_ref(&g), How::default());
    assert_eq!((n, ran), (2, vec![3, 4]));
    assert_eq!(new[0].results[0], files[0].results[0]);
    let names: Vec<&str> = new[0].results.iter().map(|r| r.run.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"]);
    let all = How {
        all: true,
        verify: false,
    };
    assert_eq!(record(std::slice::from_ref(&g), all).2, [1, 3, 4]);
    let mut old = files[0].clone();
    old.idcode = 0x2001_6482;
    g.old = Some(old);
    let (new, _, ran) = record(&[g], How::default());
    assert_eq!((new[0].idcode, ran), (0x3007_6482, vec![1, 3, 4]));
}

/// Two runs that differ fail the record with the program's name and both outcomes.
#[test]
fn runs_that_differ_fail_the_record() {
    let mut runs = 0;
    let mut fake = Fake::new(Box::new(move |core| {
        runs += 1;
        core.set(DATA, runs);
        halts(core)
    }));
    let how = How {
        all: true,
        verify: true,
    };
    let r = session(&mut fake, |p| p.record(&[group(&[program("a", 1)])], how));
    let Err(Error::Case(name, why)) = r else {
        panic!("{r:?}")
    };
    assert_eq!(name, "g/a");
    assert!(
        why.contains("w=20018000:01| / bkpt 7|") && why.contains("w=20018000:02|"),
        "{why}"
    );
}

/// A record that fails names its program, whether the program or the port failed, and releases the board.
#[test]
fn a_failed_record_names_its_program_and_releases_the_board() {
    let groups = [group(&[program("a", 1)])];
    let mut fake = Fake::new(Box::new(|_| Stop::Runs));
    let r = session(&mut fake, |p| p.record(&groups, How::default()));
    let why = "no end within 300 ms".to_string();
    assert_eq!(r, Err(Error::Case("g/a".into(), why)));
    assert!(fake.released());
}

/// Every fourth access of the record of one program, from `first` on, fails once each: the record fails with the port's
/// error, but where the reset may cut the access or a poll goes on; and the board is released, but where the guard's read
/// or the release's own access failed.
fn fails_at_each_access(first: usize) {
    let groups = [group(&[program("a", 1)])];
    let run = |fail_at: usize| {
        let mut fake = Fake::new(Box::new(halts));
        fake.fail_at = fail_at;
        let mut worked = 0;
        let r = session(&mut fake, |p| {
            let r = p.record(&groups, How::default());
            worked = p.d.t.ops;
            r
        });
        (r, worked, fake)
    };
    let (_, worked, fake) = run(0);
    for k in (first..=fake.ops).step_by(4) {
        let (r, _, fake) = run(k);
        let at = fake.failed.expect("the record has the access");
        let port = r.is_err_and(|e| e.to_string().ends_with("debugger: the port failed"));
        assert!(
            port || matches!(at, 0xE000_ED0C | 0xE000_EDF0),
            "{k}: {at:#x}"
        );
        let guard = matches!(at, 0x4002_2040 | 0xE004_4000);
        assert!(fake.released() || guard || k > worked, "{k}: {at:#x}");
    }
}

/// The accesses 1, 5, and so on.
#[test]
fn a_port_error_fails_the_record_from_the_first_access() {
    fails_at_each_access(1);
}

/// The accesses 2, 6, and so on.
#[test]
fn a_port_error_fails_the_record_from_the_second_access() {
    fails_at_each_access(2);
}

/// The accesses 3, 7, and so on.
#[test]
fn a_port_error_fails_the_record_from_the_third_access() {
    fails_at_each_access(3);
}

/// The accesses 4, 8, and so on.
#[test]
fn a_port_error_fails_the_record_from_the_fourth_access() {
    fails_at_each_access(4);
}

/// A port error where the host halts a core that locked up fails the program: at the halt's write of `DHCSR`, the third
/// after the run's two, and at its read, the second after the one that showed the lockup.
#[test]
fn a_port_error_at_a_halt_fails_the_program() {
    for (read, write) in [(None, Some(3)), (Some(2), None)] {
        let mut fake = Fake::new(Box::new(|_| Stop::Lockup));
        let r = session(&mut fake, |p| {
            p.scrub()?;
            p.load(&image(1), &start(&image(1)).expect("the image has a table"))?;
            p.d.t.fail_read = read.map(|n| (0xE000_EDF0, n));
            p.d.t.fail_write = write.map(|n| (0xE000_EDF0, n));
            p.run()
        });
        assert_eq!(r, Err(Error::Port("the port failed".into())));
        assert!(fake.released());
    }
}

/// A region's `MPU_RBAR` holds its base, AP, and XN, its `MPU_RLAR` its last 32 bytes, the attribute, and EN.
#[test]
fn a_region_has_its_base_its_limit_and_its_attributes() {
    let code = region(0x2000_0000, 0x1_0000, 0b11, 0, 0);
    assert_eq!(code, [0x2000_0006, 0x2000_FFE1]);
    let device = region(0x4000_1000, 0x400, 0b01, 1, 1);
    assert_eq!(device, [0x4000_1003, 0x4000_13E3]);
}

/// A port error in the second program, which zeroes what the first left, and in a second run fails the record.
#[test]
fn a_port_error_in_a_second_run_fails_the_record() {
    let groups = [group(&[program("a", 1)])];
    let how = How {
        all: true,
        verify: true,
    };
    let (_, play) = tags();
    let mut fake = Fake::new(play);
    // The setup zeroes the data window, and the second run's scrub the block that the first run left.
    fake.fail_write = Some((DATA, 2));
    let r = session(&mut fake, |p| p.record(&groups, how));
    let why = "debugger: the port failed".to_string();
    assert_eq!(r, Err(Error::Case("g/a".into(), why)));
    assert!(fake.released());
}

/// A self-test that can't run its programs fails.
#[test]
fn a_selftest_that_fails_says_which_program() {
    let images: Vec<Vec<u8>> = (0..5).map(image).collect();
    let mut fake = Fake::new(Box::new(|_| Stop::Halt(HALTED)));
    let e = session(&mut fake, |p| p.selftest(&images)).expect_err("no program ends");
    assert!(e.to_string().starts_with("selftest/fp: a halt"), "{e}");
}

/// The self-test reads the start state back behind a program that uses the FPU, here one that leaves S0 to S31 and FPSCR
/// 1: nothing stays where `DCRSR` writes them, and else the self-test names what does.
#[test]
fn the_selftest_reads_the_start_state_back() {
    let images: Vec<Vec<u8>> = (0..5).map(image).collect();
    let run = |stuck| {
        let mut fake = Fake::new(Box::new(|core| {
            let singles = (0x40..0x60).chain([0x21]);
            core.regs.extend(singles.map(|sel| (sel, 1)));
            halts(core)
        }));
        fake.singles_stuck = stuck;
        let r = session(&mut fake, |p| p.selftest(&images));
        let mut wrong = r.expect("the programs end");
        wrong.retain(|w| w.starts_with("the start state"));
        wrong
    };
    assert_eq!(run(false), [""; 0]);
    let wrong = run(true);
    assert_eq!(wrong.len(), 1);
    assert!(wrong[0].starts_with("the start state: sleep|s0=1 s1=1 "));
    assert!(wrong[0].ends_with(" s31=1 fpscr=1|"), "{}", wrong[0]);
}

/// A port error while the self-test sets the start state back and reads it fails the self-test with the program's name: in
/// the scrub, by the write of CPACR that ends it, in the load, by VTOR's, and in the collect, by the read of `SYST_CVR`,
/// each the second one. One in the load behind it is the first program's.
#[test]
fn a_port_error_fails_the_selftest_with_its_program() {
    let images: Vec<Vec<u8>> = (0..5).map(image).collect();
    for (read, write, name) in [
        (None, Some((0xE000_ED88, 2)), "fp"),
        (None, Some((0xE000_ED08, 2)), "fp"),
        (Some((0xE000_E018, 2)), None, "fp"),
        (None, Some((0xE000_ED08, 3)), "pendsv"),
    ] {
        let mut fake = Fake::new(Box::new(|core| {
            core.regs.insert(0x40, 1);
            halts(core)
        }));
        (fake.fail_read, fake.fail_write) = (read, write);
        let e = session(&mut fake, |p| p.selftest(&images)).expect_err("the port fails");
        assert!(
            e.to_string().starts_with(&format!("selftest/{name}: ")),
            "{e}"
        );
        assert!(fake.released());
    }
}

/// S0 to S31 and FPSCR of an outcome are the core's by their selectors [DDI0553 rB.z §D1.2.34 p.1515-1516], read with
/// CP10 off and a save pending; FPCA is CONTROL's.
#[test]
fn an_outcome_holds_the_fp_registers() {
    let (r, _) = outcome(Box::new(|core| {
        core.regs.extend((0..32).map(|n| (0x40 + n, 0x500 + n)));
        core.regs.extend([(0x21, 0x10), (0x14, 0x0400_0000)]);
        core.set(0xE000_EF34, 0xC000_0019);
        halts(core)
    }));
    let r = r.expect("the program ends");
    let fp = r.state().fp.expect("the FP registers");
    assert_eq!(fp.s.to_vec(), (0x500..0x520).collect::<Vec<u32>>());
    assert_eq!((fp.fpscr, fp.fpca, r.state().control), (0x10, 0, 4));
    assert_eq!(r.system()[&FPCCR], 0xC000_0019);
}

/// The self-test's outcomes parse against their start state as written, and a program that gives another is named.
#[test]
fn the_selftest_names_the_programs_that_differ() {
    let images: Vec<Vec<u8>> = (0..5).map(image).collect();
    let play = |wrong: u32| {
        move |core: &mut Core| {
            let tag = core.word(0x2000_0008);
            let (_, text) = SELFTEST[tag as usize];
            let o = Outcome::parse(text, &start(&image(tag)).expect("a table")).expect(text);
            for (sel, v) in (0..).zip(o.state().regs) {
                core.regs.insert(sel, v);
            }
            let s = o.state();
            core.regs.extend([(0x10, s.xpsr), (0x11, s.msp)]);
            let fp = s.fp.expect("the FP registers");
            core.regs.extend((0x40..).zip(fp.s));
            core.regs.insert(0x21, fp.fpscr);
            for (n, w) in (0..).zip(o.log()) {
                core.set(DATA + 4 * n, w);
            }
            for (a, w) in o.system() {
                core.set(*a, *w);
            }
            if tag == wrong {
                core.regs.insert(0, 1);
            }
            let end = |n: u32| {
                // The BKPT of the outcome where the pc stands.
                0xBE00_BE00 | n << 16 | n
            };
            match o.end() {
                End::Bkpt(n) => {
                    core.set(s.regs[15] & !3, end(n.into()));
                    Stop::Halt(BKPT)
                }
                End::Lockup => Stop::Lockup,
                End::Sleep => Stop::Sleep,
            }
        }
    };
    let names: Vec<&str> = selftest_names().collect();
    assert_eq!(names, ["pendsv", "lockup", "unexpected", "sleep", "fp"]);
    let mut fake = Fake::new(Box::new(play(9)));
    let right = session(&mut fake, |p| p.selftest(&images));
    assert_eq!(right, Ok(vec![]));
    let mut fake = Fake::new(Box::new(play(1)));
    let wrong = session(&mut fake, |p| p.selftest(&images)).expect("the self-test runs");
    assert_eq!(wrong.len(), 1);
    assert!(
        wrong[0].starts_with("lockup: expected lockup|r3=3"),
        "{}",
        wrong[0]
    );
    assert!(wrong[0].contains("got lockup|r0=1 r3=3"), "{}", wrong[0]);
}

/// The board's `Debug` names it by its identity.
#[test]
fn the_boards_debug_is_its_identity() {
    let mut fake = Fake::new(Box::new(halts));
    let text = session(&mut fake, |p| Ok::<_, Error>(format!("{p:?}")));
    assert_eq!(text, Ok("Programs { idcode: 805790850, .. }".into()));
}
