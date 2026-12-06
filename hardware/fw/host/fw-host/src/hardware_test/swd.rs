//! The SWD steps of the hardware test (hardware-test.md "The hardware test", steps 3 to 8): `fw-host-cli test` calls [`run`]
//! after the bridge steps, with its probe-rs adapter of the port [`Debugger`].
//!
//! Step 3 attaches at 1 MHz and at 10 MHz and reads the DPIDR each time. Steps 4 to 7 share one attachment at
//! 10 MHz: the flash load, the run and its counter, the single step, and the SRAM block. Step 8 attaches again,
//! under reset. Each step prints one line with what it read; the first value that diverges ends the test with
//! what it found and what it expected.
//!
//! ```text
//!  run ──► step 3: attach 1 MHz, DPIDR; attach 10 MHz, DPIDR
//!      ──► attach 10 MHz ──► step 4: flash ──► step 5: counter ──► step 6: step ──► step 7: SRAM
//!      ──► step 8: attach 10 MHz under reset, PC
//! ```

use super::{Cause, Failure};
use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// The name of step 3.
const STEP_3: &str = "step 3, the DPIDR";
/// The name of step 4.
const STEP_4: &str = "step 4, the flash load";
/// The name of step 5.
const STEP_5: &str = "step 5, run and halt";
/// The name of step 6.
const STEP_6: &str = "step 6, a single step";
/// The name of step 7.
const STEP_7: &str = "step 7, 4 KiB of SRAM";
/// The name of step 8.
const STEP_8: &str = "step 8, connect under reset";
/// The STM32U5's SW-DP: REVISION 0, PARTNO 0xBE, MIN 1, VERSION 2, DESIGNER 0x23B (Arm), the reset value of
/// `DP_DPIDR` for the SW-DP (RM0456 r7 §75.3.3, p. 3507), which earlier runs of the hardware test read from the
/// NUCLEO-U575ZI-Q's STM32U575.
const DPIDR: u32 = 0x0BE1_2477;
/// The SWD clocks of step 3, in kHz.
const DPIDR_KHZ: [u32; 2] = [1000, 10_000];
/// The SWD clock that steps 4 to 8 request, in kHz.
const STEP_KHZ: u32 = 10_000;
/// Where step 4 loads its data: the start of flash bank 2, away from the target test image in bank 1.
const FLASH_DATA_AT: u32 = 0x0810_0000;
/// How many bytes step 4 loads there.
const FLASH_DATA_BYTES: u32 = 64 * 1024;
/// The seed of the bytes step 4 loads.
const FLASH_SEED: u32 = 0xF1A5;
/// The SRAM block of step 7: 4 KiB of SRAM1 that the target test image leaves alone, above `COUNTER` and below its
/// stack.
const SRAM_BLOCK: u32 = 0x2000_1000;
/// How many bytes step 7 writes there.
const SRAM_BYTES: u32 = 4096;
/// The seed of the bytes step 7 writes.
const SRAM_SEED: u32 = 0x5EED;

/// How [`Debugger::attach`] connects to the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Attach {
    /// Without a reset.
    Normal,
    /// Under reset: the probe holds NRST low while it attaches, and the target halts at its reset vector.
    UnderReset,
}

/// The port of the SWD steps to a debugger: each attachment opens the SWD driver and attaches to the target.
pub trait Debugger {
    /// Why an action of the debugger failed.
    type Error: Into<Box<dyn Error + Send + Sync>>;
    /// An attachment; dropping it detaches.
    type Target<'a>: Target<Error = Self::Error>
    where
        Self: 'a;

    /// Attaches to the target with the SWD clock `khz` requested.
    ///
    /// # Errors
    ///
    /// The debugger's error when the driver or the attachment fails.
    fn attach(&mut self, khz: u32, attach: Attach) -> Result<Self::Target<'_>, Self::Error>;
}

/// An attachment to the target: what the SWD steps do with it.
pub trait Target {
    /// Why an action failed.
    type Error: Into<Box<dyn Error + Send + Sync>>;

    /// The SWD clock the driver runs, in kHz.
    fn khz(&self) -> u32;

    /// Reads the debug port's DPIDR.
    ///
    /// # Errors
    ///
    /// When the read fails.
    fn dpidr(&mut self) -> Result<u32, Self::Error>;

    /// Flashes the ELF file `elf` and verifies it.
    ///
    /// # Errors
    ///
    /// When the file, the flash load, or the verification fails.
    fn flash_elf(&mut self, elf: &Path) -> Result<(), Self::Error>;

    /// Flashes `data` at `address`, verifies it, and answers how long the load took, the verification included.
    ///
    /// # Errors
    ///
    /// When the flash load or the verification fails.
    fn flash_data(&mut self, address: u32, data: &[u8]) -> Result<Duration, Self::Error>;

    /// Resets the target and lets it run.
    ///
    /// # Errors
    ///
    /// When the reset fails.
    fn reset(&mut self) -> Result<(), Self::Error>;

    /// Resumes the halted core.
    ///
    /// # Errors
    ///
    /// When the resume fails.
    fn run(&mut self) -> Result<(), Self::Error>;

    /// Halts the core.
    ///
    /// # Errors
    ///
    /// When the core doesn't halt.
    fn halt(&mut self) -> Result<(), Self::Error>;

    /// Runs one instruction of the halted core.
    ///
    /// # Errors
    ///
    /// When the step fails.
    fn step(&mut self) -> Result<(), Self::Error>;

    /// Reads the halted core's PC.
    ///
    /// # Errors
    ///
    /// When the read fails.
    fn pc(&mut self) -> Result<u32, Self::Error>;

    /// Reads the word at `address`.
    ///
    /// # Errors
    ///
    /// When the read fails.
    fn read_u32(&mut self, address: u32) -> Result<u32, Self::Error>;

    /// Writes `data` at `address` in one block.
    ///
    /// # Errors
    ///
    /// When the write fails.
    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error>;

    /// Reads `data.len()` bytes at `address` into `data`, in one block.
    ///
    /// # Errors
    ///
    /// When the read fails.
    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<(), Self::Error>;
}

/// The target test image as the SWD steps use it.
#[derive(Debug, Clone, Copy)]
pub struct Image<'p> {
    /// Its ELF file.
    pub elf: &'p Path,
    /// The address of its loop counter `COUNTER`.
    pub counter: u32,
    /// The address of its reset handler, the Thumb bit clear.
    pub reset: u32,
}

/// Runs the SWD steps of the hardware test on the target behind `debugger` and writes one line to `out` for each step
/// that passes.
///
/// # Errors
///
/// [`Failure`] at the first action of the debugger that fails, the first value that diverges, or the first line `out`
/// refuses.
///
/// ```
/// use fw_host::hardware_test::swd::{self, Attach, Debugger, Image, Target};
/// use std::path::Path;
/// use std::time::Duration;
///
/// /// A debugger whose module has left the USB.
/// struct Gone;
///
/// /// An attachment that can't exist.
/// enum Never {}
///
/// impl Debugger for Gone {
///     type Error = String;
///     type Target<'a> = Never;
///
///     fn attach(&mut self, _khz: u32, _attach: Attach) -> Result<Never, String> {
///         Err("the module left the USB".to_owned())
///     }
/// }
///
/// # impl Target for Never {
/// #     type Error = String;
/// #     fn khz(&self) -> u32 { match *self {} }
/// #     fn dpidr(&mut self) -> Result<u32, String> { match *self {} }
/// #     fn flash_elf(&mut self, _: &Path) -> Result<(), String> { match *self {} }
/// #     fn flash_data(&mut self, _: u32, _: &[u8]) -> Result<Duration, String> { match *self {} }
/// #     fn reset(&mut self) -> Result<(), String> { match *self {} }
/// #     fn run(&mut self) -> Result<(), String> { match *self {} }
/// #     fn halt(&mut self) -> Result<(), String> { match *self {} }
/// #     fn step(&mut self) -> Result<(), String> { match *self {} }
/// #     fn pc(&mut self) -> Result<u32, String> { match *self {} }
/// #     fn read_u32(&mut self, _: u32) -> Result<u32, String> { match *self {} }
/// #     fn write(&mut self, _: u32, _: &[u8]) -> Result<(), String> { match *self {} }
/// #     fn read(&mut self, _: u32, _: &mut [u8]) -> Result<(), String> { match *self {} }
/// # }
///
/// let image = Image { elf: Path::new("fw-target-test"), counter: 0x2000_0000, reset: 0x0800_0400 };
/// let failure = swd::run(&mut Gone, &image, &mut Vec::new()).expect_err("a module that left the USB fails step 3");
/// assert_eq!(failure.to_string(), "step 3, the DPIDR: attaching at 1000 kHz failed: the module left the USB");
/// ```
pub fn run<D: Debugger>(
    debugger: &mut D,
    image: &Image<'_>,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    report(out, STEP_3, dpidr(debugger))?;
    let mut target = attach(debugger, STEP_KHZ, Attach::Normal).map_err(at(STEP_4))?;
    report(out, STEP_4, flash(&mut target, image))?;
    report(out, STEP_5, counter(&mut target, image))?;
    report(out, STEP_6, single_step(&mut target))?;
    report(out, STEP_7, sram(&mut target))?;
    drop(target);
    report(out, STEP_8, under_reset(debugger, image))
}

/// The failure of a cause in `step`.
fn at(step: &'static str) -> impl FnOnce(Cause) -> Failure {
    move |cause| Failure { step, cause }
}

/// Writes the line of `step` when it passed.
fn report(
    out: &mut dyn Write,
    step: &'static str,
    passed: Result<String, Cause>,
) -> Result<(), Failure> {
    passed
        .and_then(|line| writeln!(out, "{step}: {line}").map_err(Cause::from))
        .map_err(at(step))
}

/// The cause of an action of the debugger that failed.
fn failed<E: Into<Box<dyn Error + Send + Sync>>>(action: String) -> impl FnOnce(E) -> Cause {
    move |error| Cause::Debugger {
        action,
        source: error.into(),
    }
}

/// The cause of an action named `action` that failed.
fn named<E: Into<Box<dyn Error + Send + Sync>>>(action: &str) -> impl FnOnce(E) -> Cause {
    failed(action.to_owned())
}

/// A value that diverged.
fn diverged(what: &'static str, found: String, expected: String) -> Cause {
    Cause::Found {
        what,
        found,
        expected,
    }
}

/// Attaches at `khz`.
fn attach<D: Debugger>(debugger: &mut D, khz: u32, how: Attach) -> Result<D::Target<'_>, Cause> {
    let what = match how {
        Attach::Normal => "",
        Attach::UnderReset => " under reset",
    };
    debugger
        .attach(khz, how)
        .map_err(failed(format!("attaching at {khz} kHz{what}")))
}

/// Step 3: the DPIDR at each clock of [`DPIDR_KHZ`].
fn dpidr<D: Debugger>(debugger: &mut D) -> Result<String, Cause> {
    let mut clocks = Vec::new();
    for khz in DPIDR_KHZ {
        let mut target = attach(debugger, khz, Attach::Normal)?;
        let dpidr = target.dpidr().map_err(named("reading the DPIDR"))?;
        if dpidr != DPIDR {
            return Err(diverged(
                "the DPIDR",
                format!("{dpidr:#010x} at {} kHz", target.khz()),
                format!("{DPIDR:#010x}"),
            ));
        }
        clocks.push(format!("{} kHz", target.khz()));
    }
    Ok(format!(
        "{DPIDR:#010x} at {} (1000 kHz and 10000 kHz requested)",
        clocks.join(" and ")
    ))
}

/// Step 4: the image flashed and verified, then the timed load of [`FLASH_DATA_BYTES`] at [`FLASH_DATA_AT`].
fn flash<T: Target>(target: &mut T, image: &Image<'_>) -> Result<String, Cause> {
    target
        .flash_elf(image.elf)
        .map_err(failed(format!("flashing {}", image.elf.display())))?;
    let data = pattern(FLASH_SEED, FLASH_DATA_BYTES);
    let took = target
        .flash_data(FLASH_DATA_AT, &data)
        .map_err(named("loading the data"))?;
    Ok(format!(
        "the image flashed and verified at {} kHz; {} KiB at {FLASH_DATA_AT:#010x} loaded and verified in {} ms, \
         {:.1} KiB/s",
        target.khz(),
        FLASH_DATA_BYTES / 1024,
        took.as_millis(),
        f64::from(FLASH_DATA_BYTES / 1024) / took.as_secs_f64()
    ))
}

/// Step 5: reset and run, halt, `COUNTER`, resume, halt, and a larger `COUNTER`.
fn counter<T: Target>(target: &mut T, image: &Image<'_>) -> Result<String, Cause> {
    target.reset().map_err(named("resetting"))?;
    target.halt().map_err(named("halting"))?;
    let first = target
        .read_u32(image.counter)
        .map_err(named("reading COUNTER"))?;
    target.run().map_err(named("resuming"))?;
    target.halt().map_err(named("halting again"))?;
    let second = target
        .read_u32(image.counter)
        .map_err(named("reading COUNTER again"))?;
    if second <= first {
        return Err(diverged(
            "COUNTER after the resume",
            format!("{second:#x}"),
            format!("more than {first:#x}"),
        ));
    }
    Ok(format!("COUNTER {first:#x}, then {second:#x}"))
}

/// Step 6: halt, the PC, one step, and a changed PC.
fn single_step<T: Target>(target: &mut T) -> Result<String, Cause> {
    target.halt().map_err(named("halting"))?;
    let before = target.pc().map_err(named("reading the PC"))?;
    target.step().map_err(named("stepping"))?;
    let after = target
        .pc()
        .map_err(named("reading the PC after the step"))?;
    if after == before {
        return Err(diverged(
            "the PC after the step",
            format!("{after:#010x}"),
            format!("a PC other than {before:#010x}"),
        ));
    }
    Ok(format!("PC {before:#010x}, then {after:#010x}"))
}

/// Step 7: [`SRAM_BYTES`] written at [`SRAM_BLOCK`] in one block and read back.
fn sram<T: Target>(target: &mut T) -> Result<String, Cause> {
    let wrote = pattern(SRAM_SEED, SRAM_BYTES);
    target
        .write(SRAM_BLOCK, &wrote)
        .map_err(named("writing SRAM"))?;
    let mut read = vec![0; wrote.len()];
    target
        .read(SRAM_BLOCK, &mut read)
        .map_err(named("reading SRAM"))?;
    let divergence = (SRAM_BLOCK..)
        .zip(wrote.iter().zip(&read))
        .find(|(_, (w, r))| w != r);
    match divergence {
        None => Ok(format!(
            "{SRAM_BYTES} bytes at {SRAM_BLOCK:#010x} written and read back"
        )),
        Some((address, (w, r))) => Err(diverged(
            "the SRAM",
            format!("{r:#04x} at {address:#010x}"),
            format!("{w:#04x}"),
        )),
    }
}

/// Step 8: attach under reset; the core halts at the image's reset handler.
fn under_reset<D: Debugger>(debugger: &mut D, image: &Image<'_>) -> Result<String, Cause> {
    let mut target = attach(debugger, STEP_KHZ, Attach::UnderReset)?;
    let pc = target.pc().map_err(named("reading the PC"))?;
    if pc != image.reset {
        return Err(diverged(
            "the PC under reset",
            format!("{pc:#010x}"),
            format!("the reset handler {:#010x}", image.reset),
        ));
    }
    Ok(format!(
        "halted at the reset handler {pc:#010x} at {} kHz",
        target.khz()
    ))
}

/// `len` bytes from the xorshift32 generator (Marsaglia 2003) seeded with `seed`, four bytes a word, little-endian.
fn pattern(seed: u32, len: u32) -> Vec<u8> {
    let mut state = seed;
    (0..len.div_ceil(4))
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()
        })
        .take(len as usize)
        .collect()
}

#[cfg(test)]
mod tests;
