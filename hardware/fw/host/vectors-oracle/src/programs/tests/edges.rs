//! What the host reads and writes at the windows' edges, and what it takes from a core that lags: the reads stay in the
//! windows, the scrub zeroes the blocks that the last program wrote, and no error is taken for another.

use super::fake::Failed;
use super::*;
use std::path::Path;

/// The windows [`layout`], as their first word and their length in bytes.
const DATA_WINDOW: (u32, usize) = (0x2001_8000, 0x3000);
const STACK_WINDOW: (u32, usize) = (0x2001_B000, 0x2000);

/// The fake with a log of its reads: the first address and the bytes of each.
struct Logged {
    fake: Fake,
    reads: Vec<(u32, usize)>,
}

impl Target for Logged {
    type Error = Failed;

    fn khz(&self) -> u32 {
        self.fake.khz()
    }

    fn dpidr(&mut self) -> Result<u32, Failed> {
        self.fake.dpidr()
    }

    fn flash_elf(&mut self, path: &Path) -> Result<(), Failed> {
        self.fake.flash_elf(path)
    }

    fn flash_data(&mut self, a: u32, data: &[u8]) -> Result<Duration, Failed> {
        self.fake.flash_data(a, data)
    }

    fn reset(&mut self) -> Result<(), Failed> {
        self.fake.reset()
    }

    fn run(&mut self) -> Result<(), Failed> {
        self.fake.run()
    }

    fn halt(&mut self) -> Result<(), Failed> {
        self.fake.halt()
    }

    fn step(&mut self) -> Result<(), Failed> {
        self.fake.step()
    }

    fn pc(&mut self) -> Result<u32, Failed> {
        self.fake.pc()
    }

    fn read_u32(&mut self, a: u32) -> Result<u32, Failed> {
        self.reads.push((a, 4));
        self.fake.read_u32(a)
    }

    fn read(&mut self, a: u32, data: &mut [u8]) -> Result<(), Failed> {
        self.reads.push((a, data.len()));
        self.fake.read(a, data)
    }

    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), Failed> {
        self.fake.write(a, data)
    }
}

/// The collect reads each window once and whole, and of each bank of system registers its words alone.
#[test]
fn the_collect_reads_the_windows_and_the_banks_alone() {
    let mut logged = Logged {
        fake: Fake::new(Box::new(halts)),
        reads: Vec::new(),
    };
    session(&mut logged, |p| p.outcome(&image(1)).map(|_| ())).expect("the program ends");
    let ram = |a: u32| (0x2001_0000..0x3000_0000).contains(&a);
    let windows: Vec<_> = logged.reads.iter().filter(|(a, _)| ram(*a)).collect();
    assert_eq!(windows, [&DATA_WINDOW, &STACK_WINDOW]);
    for bank in SYSTEM {
        let read = (bank.addr, 4 * bank.count as usize);
        assert!(logged.reads.contains(&read), "{}", bank.name);
    }
}

/// The scrub zeroes the blocks of 32 words of the data window in which the last program left a word that isn't 0, and
/// no other word of it.
#[test]
fn the_scrub_zeroes_the_blocks_that_the_last_program_wrote() {
    let play = |core: &mut Core| {
        core.set(DATA + 3 * 128 + 8, 1);
        core.set(DATA + 5 * 128, u32::MAX);
        halts(core)
    };
    let mut fake = Fake::new(Box::new(play));
    let mut before = 0;
    session(&mut fake, |p| {
        p.outcome(&image(1))?;
        before = p.d.t.writes.len();
        p.scrub()
    })
    .expect("the program ends");
    let in_data = |a: u32| (DATA_WINDOW.0..STACK_WINDOW.0).contains(&a);
    let zeroed = fake.writes[before..].iter().filter(|(a, _)| in_data(*a));
    let blocks = [3, 5].map(|n| (DATA + 128 * n, vec![0; 32]));
    assert_eq!(zeroed.cloned().collect::<Vec<_>>(), blocks);
}

/// The setup reads the clock register that it writes, so that the other clocks stay.
#[test]
fn the_setup_reads_the_clock_register() {
    let mut fake = Fake::new(Box::new(halts));
    fake.fail_read = Some((0x4602_0C9C, 1));
    let r: Result<(), Error> = session(&mut fake, |_| Ok(()));
    assert_eq!(r, Err(Error::Port("the port failed".into())));
}

/// CONTROL, FAULTMASK, BASEPRI, and PRIMASK go into one register, a byte each from the top [DDI0553 rB.z §D1.2.34], also
/// where a start state isn't 0 there, as every program's is.
#[test]
fn the_load_writes_each_special_register_to_its_byte() {
    let mut fake = Fake::new(Box::new(halts));
    let loaded = session(&mut fake, |p| {
        let state = State {
            control: 2,
            faultmask: 1,
            basepri: 0x40,
            primask: 1,
            ..start(&image(1)).expect("the image has a table")
        };
        p.load(&image(1), &state)?;
        Ok::<_, Error>(p.d.t.core.regs[&0x14])
    });
    assert_eq!(loaded, Ok(0x0201_4001));
}

/// A core that halts at a later read than the first has halted.
#[test]
fn a_halt_waits_for_the_core() {
    let mut fake = Fake::new(Box::new(|_| Stop::ResetsThenHalts));
    let r = session(&mut fake, |p| {
        p.d.w32(DHCSR, DBGKEY | C_DEBUGEN)?;
        p.d.t.no_halt = true;
        let halted = p.halt();
        p.d.t.no_halt = false;
        halted
    });
    assert_eq!(r, Ok(()));
}

/// A halt without a BKPT behind a reset that a read showed is the reset's.
#[test]
fn a_reset_is_named_before_a_halt_without_a_bkpt() {
    let mut fake = Fake::new(Box::new(halts));
    let r = session(&mut fake, |p| {
        p.seen = S_RESET_ST;
        p.d.t.core.set(DFSR, 1);
        p.halted()
    });
    let e = r.expect_err("the core reset").to_string();
    assert!(e.contains("the core reset"), "{e}");
}

/// The reset that one program shows isn't the next one's, where the session goes on after its error.
#[test]
fn a_program_after_one_that_reset_the_core_has_its_own_end() {
    let mut runs = 0;
    let mut fake = Fake::new(Box::new(move |core| {
        runs += 1;
        if runs == 1 {
            Stop::ResetsThenHalts
        } else {
            halts(core)
        }
    }));
    session(&mut fake, |p| {
        let e = p.outcome(&image(1)).expect_err("the first resets the core");
        assert!(e.to_string().contains("the core reset"), "{e}");
        let second = p.outcome(&image(2))?;
        assert_eq!(second.outcome.end(), End::Bkpt(7));
        Ok::<_, Error>(())
    })
    .expect("the second ends");
}

/// Bit 0 of CFSR, IACCVIOL [DDI0553 rB.z §D1.2.167 p.1741], is a `MemManage` fault too: a fetch outside the fences.
#[test]
fn a_fetch_outside_the_fences_fails() {
    let e = error(Box::new(|core| {
        core.set(CFSR, 1);
        halts(core)
    }));
    assert!(e.contains("outside the fences: CFSR 0x1,"), "{e}");
}

/// The fences are read by the regions 0 and 4, whose aliases name the three after each [DDI0553 rB.z §D1.2.172
/// p.1749].
#[test]
fn the_fences_are_read_from_the_first_region_on() {
    let mut fake = Fake::new(Box::new(halts));
    let mut before = 0;
    session(&mut fake, |p| {
        before = p.d.t.writes.len();
        p.fenced()
    })
    .expect("the fences are the setup's");
    let named = fake.writes[before..].iter().filter(|(a, _)| *a == MPU_RNR);
    let named: Vec<_> = named.map(|(_, words)| words[0]).collect();
    assert_eq!(named, [0, 4]);
}

/// A result of another program with the same hash isn't a program's: it runs.
#[test]
fn a_result_of_another_name_is_not_kept() {
    let (files, _, _) = record(&[group(&[program("a", 1)])], How::default());
    let mut renamed = group(&[program("b", 1)]);
    renamed.old = Some(files[0].clone());
    let (new, n, ran) = record(&[renamed], How::default());
    assert_eq!((n, ran), (1, vec![1]));
    assert_eq!(new[0].results[0].run.name, "b");
}

/// The self-test runs each program twice, the second time in the reverse order, and before them the last one, behind
/// which it reads the start state.
#[test]
fn the_selftest_runs_each_program_twice() {
    let (ran, play) = tags();
    let mut fake = Fake::new(play);
    let images: Vec<Vec<u8>> = (0..5).map(image).collect();
    session(&mut fake, |p| p.selftest(&images)).expect("the programs end");
    assert_eq!(*ran.borrow(), [4, 0, 1, 2, 3, 4, 4, 3, 2, 1, 0]);
}
