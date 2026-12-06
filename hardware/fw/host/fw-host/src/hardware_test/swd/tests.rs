//! The SWD steps against a fake debugger: a target that answers as the steps expect passes with one line per step,
//! each value that diverges ends the test with what it found, and each action that fails ends it at its step.

use super::super::tests::Limited;
use super::*;
use std::collections::VecDeque;

/// One call of the fake debugger.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Attach(u32, Attach),
    Detach,
    Dpidr,
    FlashElf(String),
    FlashData(u32, usize),
    Reset,
    Run,
    Halt,
    Step,
    Pc,
    ReadU32(u32),
    Write(u32, usize),
    Read(u32, usize),
}

/// The fake debugger: it records every call and fails the one with the index `fail_at`.
#[derive(Debug)]
struct Fake {
    calls: Vec<Call>,
    fail_at: Option<usize>,
    dpidr: u32,
    counters: VecDeque<u32>,
    pcs: VecDeque<u32>,
    /// The bytes the last write wrote, which a read answers.
    sram: Vec<u8>,
    /// A byte that a read answers changed.
    flip: Option<usize>,
}

/// An attachment of the fake.
#[derive(Debug)]
struct Attached<'a> {
    fake: &'a mut Fake,
    khz: u32,
}

impl Fake {
    /// A target that answers as the steps expect.
    fn good() -> Self {
        Self {
            calls: Vec::new(),
            fail_at: None,
            dpidr: DPIDR,
            counters: VecDeque::from([0x10, 0x2345]),
            pcs: VecDeque::from([0x0800_0410, 0x0800_0412, RESET]),
            sram: Vec::new(),
            flip: None,
        }
    }

    /// Records `call`; fails it when it is the one with the index `fail_at`.
    fn call(&mut self, call: Call) -> Result<(), String> {
        let index = self.calls.len();
        let refused = format!("{call:?} refused");
        self.calls.push(call);
        match self.fail_at {
            Some(at) if at == index => Err(refused),
            _ => Ok(()),
        }
    }
}

impl Debugger for Fake {
    type Error = String;
    type Target<'a> = Attached<'a>;

    fn attach(&mut self, khz: u32, attach: Attach) -> Result<Attached<'_>, String> {
        self.call(Call::Attach(khz, attach))?;
        Ok(Attached {
            fake: self,
            khz: 36_000 / 36_000_u32.div_ceil(khz),
        })
    }
}

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        self.fake.calls.push(Call::Detach);
    }
}

impl Target for Attached<'_> {
    type Error = String;

    fn khz(&self) -> u32 {
        self.khz
    }

    fn dpidr(&mut self) -> Result<u32, String> {
        self.fake.call(Call::Dpidr).map(|()| self.fake.dpidr)
    }

    fn flash_elf(&mut self, elf: &Path) -> Result<(), String> {
        self.fake.call(Call::FlashElf(elf.display().to_string()))
    }

    fn flash_data(&mut self, address: u32, data: &[u8]) -> Result<Duration, String> {
        assert_eq!(data, pattern(FLASH_SEED, FLASH_DATA_BYTES));
        self.fake
            .call(Call::FlashData(address, data.len()))
            .map(|()| Duration::from_millis(1250))
    }

    fn reset(&mut self) -> Result<(), String> {
        self.fake.call(Call::Reset)
    }

    fn run(&mut self) -> Result<(), String> {
        self.fake.call(Call::Run)
    }

    fn halt(&mut self) -> Result<(), String> {
        self.fake.call(Call::Halt)
    }

    fn step(&mut self) -> Result<(), String> {
        self.fake.call(Call::Step)
    }

    fn pc(&mut self) -> Result<u32, String> {
        self.fake.call(Call::Pc)?;
        Ok(self.fake.pcs.pop_front().expect("the fake has a PC left"))
    }

    fn read_u32(&mut self, address: u32) -> Result<u32, String> {
        self.fake.call(Call::ReadU32(address))?;
        Ok(self
            .fake
            .counters
            .pop_front()
            .expect("the fake has a counter left"))
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), String> {
        self.fake.call(Call::Write(address, data.len()))?;
        self.fake.sram = data.to_vec();
        Ok(())
    }

    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<(), String> {
        self.fake.call(Call::Read(address, data.len()))?;
        data.copy_from_slice(&self.fake.sram);
        if let Some(at) = self.fake.flip {
            data[at] ^= 0x01;
        }
        Ok(())
    }
}

/// The image of the tests.
fn image() -> Image<'static> {
    Image {
        elf: Path::new("target/fw-target-test"),
        counter: 0x2000_0000,
        reset: RESET,
    }
}

/// The reset handler of the tests' image.
const RESET: u32 = 0x0800_0400;

/// The calls of a run that passes, in order.
fn passing_calls() -> Vec<Call> {
    use Call::*;
    vec![
        Attach(1000, super::Attach::Normal),
        Dpidr,
        Detach,
        Attach(10_000, super::Attach::Normal),
        Dpidr,
        Detach,
        Attach(10_000, super::Attach::Normal),
        FlashElf("target/fw-target-test".to_owned()),
        FlashData(0x0810_0000, 65_536),
        Reset,
        Halt,
        ReadU32(0x2000_0000),
        Run,
        Halt,
        ReadU32(0x2000_0000),
        Halt,
        Pc,
        Step,
        Pc,
        Write(0x2000_1000, 4096),
        Read(0x2000_1000, 4096),
        Detach,
        Attach(10_000, super::Attach::UnderReset),
        Pc,
        Detach,
    ]
}

/// Runs the steps on `fake`; their output and the failure's text.
fn run_on(fake: &mut Fake) -> (String, Result<(), String>) {
    let mut out = Vec::new();
    let result = run(fake, &image(), &mut out).map_err(|failure| failure.to_string());
    (String::from_utf8(out).expect("the output is UTF-8"), result)
}

#[test]
fn a_target_that_answers_as_expected_passes_every_step_in_order() {
    let mut fake = Fake::good();
    let (out, result) = run_on(&mut fake);
    assert_eq!(result, Ok(()));
    assert_eq!(fake.calls, passing_calls());
    assert_eq!(
        out,
        "step 3, the DPIDR: 0x0be12477 at 1000 kHz and 9000 kHz (1000 kHz and 10000 kHz requested)\n\
         step 4, the flash load: the image flashed and verified at 9000 kHz; 64 KiB at 0x08100000 loaded and \
         verified in 1250 ms, 51.2 KiB/s\n\
         step 5, run and halt: COUNTER 0x10, then 0x2345\n\
         step 6, a single step: PC 0x08000410, then 0x08000412\n\
         step 7, 4 KiB of SRAM: 4096 bytes at 0x20001000 written and read back\n\
         step 8, connect under reset: halted at the reset handler 0x08000400 at 9000 kHz\n"
    );
}

#[test]
fn each_failing_action_ends_the_test_at_its_step_with_its_action() {
    let calls = passing_calls();
    let failing: Vec<(usize, &str)> = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| **call != Call::Detach)
        .map(|(index, _)| index)
        .zip([
            "step 3, the DPIDR: attaching at 1000 kHz failed",
            "step 3, the DPIDR: reading the DPIDR failed",
            "step 3, the DPIDR: attaching at 10000 kHz failed",
            "step 3, the DPIDR: reading the DPIDR failed",
            "step 4, the flash load: attaching at 10000 kHz failed",
            "step 4, the flash load: flashing target/fw-target-test failed",
            "step 4, the flash load: loading the data failed",
            "step 5, run and halt: resetting failed",
            "step 5, run and halt: halting failed",
            "step 5, run and halt: reading COUNTER failed",
            "step 5, run and halt: resuming failed",
            "step 5, run and halt: halting again failed",
            "step 5, run and halt: reading COUNTER again failed",
            "step 6, a single step: halting failed",
            "step 6, a single step: reading the PC failed",
            "step 6, a single step: stepping failed",
            "step 6, a single step: reading the PC after the step failed",
            "step 7, 4 KiB of SRAM: writing SRAM failed",
            "step 7, 4 KiB of SRAM: reading SRAM failed",
            "step 8, connect under reset: attaching at 10000 kHz under reset failed",
            "step 8, connect under reset: reading the PC failed",
        ])
        .collect();
    assert_eq!(failing.len(), calls.len() - 4);
    for (index, expected) in failing {
        let mut fake = Fake {
            fail_at: Some(index),
            ..Fake::good()
        };
        let (_, result) = run_on(&mut fake);
        let message = result.expect_err("the run fails at the failing call");
        assert_eq!(
            message,
            format!("{expected}: {:?} refused", calls[index]),
            "at call {index}"
        );
        let mut done = calls[..=index].to_vec();
        if !matches!(calls[index], Call::Attach(..)) {
            done.push(Call::Detach);
        }
        assert_eq!(fake.calls, done, "the calls up to {index} and the detach");
    }
}

#[test]
fn another_dpidr_ends_step_3_with_both_values() {
    let mut fake = Fake {
        dpidr: 0x2BA0_1477,
        ..Fake::good()
    };
    let (out, result) = run_on(&mut fake);
    assert_eq!(out, "");
    assert_eq!(
        result,
        Err(
            "step 3, the DPIDR: the DPIDR is 0x2ba01477 at 1000 kHz; expected 0x0be12477"
                .to_owned()
        )
    );
}

#[test]
fn a_counter_that_does_not_grow_ends_step_5() {
    let mut fake = Fake {
        counters: VecDeque::from([0x20, 0x20]),
        ..Fake::good()
    };
    let (out, result) = run_on(&mut fake);
    assert_eq!(out.lines().count(), 2);
    assert_eq!(
        result,
        Err(
            "step 5, run and halt: COUNTER after the resume is 0x20; expected more than 0x20"
                .to_owned()
        )
    );
}

#[test]
fn a_pc_that_does_not_change_ends_step_6() {
    let mut fake = Fake {
        pcs: VecDeque::from([0x0800_0410, 0x0800_0410]),
        ..Fake::good()
    };
    let (_, result) = run_on(&mut fake);
    assert_eq!(
        result,
        Err(
            "step 6, a single step: the PC after the step is 0x08000410; expected a PC other than 0x08000410"
                .to_owned()
        )
    );
}

#[test]
fn the_first_sram_byte_that_diverges_ends_step_7_with_its_address() {
    let mut fake = Fake {
        flip: Some(0x123),
        ..Fake::good()
    };
    let (_, result) = run_on(&mut fake);
    let wrote = pattern(SRAM_SEED, SRAM_BYTES)[0x123];
    assert_eq!(
        result,
        Err(format!(
            "step 7, 4 KiB of SRAM: the SRAM is {:#04x} at 0x20001123; expected {wrote:#04x}",
            wrote ^ 1
        ))
    );
}

#[test]
fn a_pc_other_than_the_reset_handler_ends_step_8() {
    let mut fake = Fake {
        pcs: VecDeque::from([0x0800_0410, 0x0800_0412, 0x0800_0500]),
        ..Fake::good()
    };
    let (out, result) = run_on(&mut fake);
    assert_eq!(out.lines().count(), 5);
    assert_eq!(
        result,
        Err(
            "step 8, connect under reset: the PC under reset is 0x08000500; expected the reset handler 0x08000400"
                .to_owned()
        )
    );
}

#[test]
fn an_output_that_refuses_the_first_line_ends_step_3() {
    let failure = run(&mut Fake::good(), &image(), &mut Limited { left: 0 })
        .expect_err("an output that refuses the first line fails the run");
    assert_eq!(
        failure.to_string(),
        "step 3, the DPIDR: writing the test's output failed: full"
    );
}

#[test]
fn the_pattern_is_xorshift32_from_its_seed_little_endian_and_cut_to_its_length() {
    // xorshift32 from 1: 270369, 67634689 (Marsaglia 2003, "Xorshift RNGs", the 32-bit generator with 13, 17, 5).
    assert_eq!(pattern(1, 6), [0x21, 0x20, 0x04, 0x00, 0x01, 0x06]);
    assert_eq!(pattern(SRAM_SEED, SRAM_BYTES).len(), 4096);
    assert_ne!(pattern(SRAM_SEED, 8), pattern(FLASH_SEED, 8));
}
