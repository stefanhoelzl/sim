//! The Unicorn machine of the benchmark.
//!
//! Cortex-M33 core, STM32U585 flash/SRAM layout, GPIOA/USART1 MMIO
//! hooks (`devices`), the image loaded by [`sim_loader`] and semihosting through the BKPT 0xAB
//! exception, handled by [`sim_semihost`].

use std::io;

use sim_loader::{Image, LoadTarget};
use sim_semihost::{
    Call, Config, Console, Exit, GuestMemory, Host, Outcome as Semihosted, Semihost, SemihostError,
    Stream,
};
use sim_types::{Addr, Instant, MemFault};
use unicorn_engine::unicorn_const::{Arch, Mode, Permission};
use unicorn_engine::{ArmCpuModel, RegisterARM, Unicorn};

use crate::devices::{self, Devices};

/// Flash base (vector table at reset).
pub const FLASH_BASE: u32 = 0x0800_0000;
/// Flash size.
pub(crate) const FLASH_SIZE: u32 = 2 << 20;
/// SRAM base.
pub const RAM_BASE: u32 = 0x2000_0000;
/// SRAM size (SRAM1..3).
pub const RAM_SIZE: u32 = 768 << 10;

const BKPT_SEMIHOST: u16 = 0xBEAB;

/// Simulated time per executed instruction: Unicorn has no clock model, so semihosting time assumes one
/// instruction per cycle at the STM32U585 reset clock (MSIS 4 MHz, RM0456 RCC). Instructions are only
/// counted with [`Options::count_instructions`]; without it there is no time base and the semihosting
/// time operations stop the run with [`RunError::Guest`].
const INSTRUCTION_PS: u64 = 250_000;

/// Run options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Count executed guest instructions (adds a per-instruction hook: slow, for calibration only). Also
    /// the time base of semihosting (`SYS_CLOCK`, `SYS_TIME`, `SYS_ELAPSED`), which fails without it.
    pub count_instructions: bool,
}

/// Result of a run that reached `SYS_EXIT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// `SYS_EXIT` with `ADP_Stopped_ApplicationExit`.
    pub ok: bool,
    /// Semihosting console output (stdout and stderr interleaved in call order) followed by USART output.
    pub output: Vec<u8>,
    /// Executed instructions, if counted.
    pub instructions: Option<u64>,
}

/// Why a run did not reach `SYS_EXIT`.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RunError {
    /// The machine could not be set up, e.g. a segment lies outside flash and SRAM.
    #[error("setup: {0}")]
    Setup(String),
    /// Unicorn stopped without `SYS_EXIT` (unmapped access, invalid instruction, ...).
    #[error("unicorn: {err} at pc 0x{pc:08x}")]
    Unicorn {
        /// What Unicorn reported.
        err: String,
        /// Program counter when it stopped.
        pc: u32,
    },
    /// An exception other than a semihosting BKPT, or a failing semihosting call.
    #[error("{0}")]
    Guest(String),
}

type UcError = unicorn_engine::unicorn_const::uc_error;
type Uc<'a> = Unicorn<'a, State>;

#[derive(Default)]
struct State {
    devices: Devices,
    semihosting: Semihosting,
    exit: Option<bool>,
    error: Option<String>,
    /// First failing Unicorn call inside a hook (the run then cannot be trusted).
    hook_error: Option<UcError>,
    /// Executed instructions, `Some` only with [`Options::count_instructions`].
    instructions: Option<u64>,
}

/// The semihosting host with its in-memory console (no host files).
struct Semihosting {
    host: Semihost,
    console: Transcript,
}

impl Default for Semihosting {
    fn default() -> Self {
        Self {
            host: Semihost::new(Config::default()),
            console: Transcript::default(),
        }
    }
}

/// Semihosting console that keeps stdout and stderr in one stream, in the order the guest wrote them (the
/// runner prints one output stream). No console input: reads see end of input.
#[derive(Default)]
struct Transcript(Vec<u8>);

impl Console for Transcript {
    fn write(&mut self, _stream: Stream, bytes: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Semihosting {
    fn call(
        &mut self,
        call: Call,
        mem: &mut UcMemory<'_, '_>,
    ) -> Result<Semihosted, SemihostError> {
        let mut host = Host {
            console: &mut self.console,
            files: None,
        };
        self.host.handle(call, mem, &mut host)
    }
}

/// Unicorn's guest memory as the loader's target and the semihosting memory port.
struct UcMemory<'u, 'a>(&'u mut Uc<'a>);

#[expect(
    clippy::map_err_ignore,
    reason = "a MemFault names the address; the Unicorn error code says nothing more a guest can see"
)]
impl GuestMemory for UcMemory<'_, '_> {
    fn read(&mut self, addr: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
        self.0
            .mem_read(u64::from(addr.get()), buf)
            .map_err(|_| MemFault { addr })
    }

    fn write(&mut self, addr: Addr, data: &[u8]) -> Result<(), MemFault> {
        self.0
            .mem_write(u64::from(addr.get()), data)
            .map_err(|_| MemFault { addr })
    }
}

impl LoadTarget for UcMemory<'_, '_> {
    type Error = UcError;

    fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), UcError> {
        self.0.mem_write(u64::from(addr.get()), bytes)
    }
}

fn setup_err(e: UcError) -> RunError {
    RunError::Setup(format!("{e:?}"))
}

fn lo32(v: u64) -> u32 {
    u32::try_from(v & 0xFFFF_FFFF).unwrap_or_default()
}

fn reg(uc: &Uc<'_>, r: RegisterARM) -> u32 {
    uc.reg_read(r).map_or(0, lo32)
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// Map memory and devices, load the image, install the hooks and set SP; returns the reset PC. One chain of
/// fallible steps: a step is reached only if all earlier ones succeeded.
fn setup(uc: &mut Uc<'_>, image: &Image, opts: Options) -> Result<u32, UcError> {
    uc.ctl_set_cpu_model(ArmCpuModel::UC_CPU_ARM_CORTEX_M33 as i32)
        .and_then(|()| uc.mem_map(u64::from(FLASH_BASE), FLASH_SIZE as usize, Permission::ALL))
        .and_then(|()| uc.mem_map(u64::from(RAM_BASE), RAM_SIZE as usize, Permission::ALL))
        .and_then(|()| {
            uc.mmio_map(
                devices::GPIOA_BASE,
                devices::WINDOW,
                Some(|uc: &mut Uc<'_>, off, _size| u64::from(uc.get_data().devices.gpio_read(off))),
                Some(|uc: &mut Uc<'_>, off, _size, value| {
                    uc.get_data_mut().devices.gpio_write(off, lo32(value));
                }),
            )
        })
        .and_then(|()| {
            uc.mmio_map(
                devices::USART1_BASE,
                devices::WINDOW,
                Some(|uc: &mut Uc<'_>, off, _size| {
                    u64::from(uc.get_data().devices.usart_read(off))
                }),
                Some(|uc: &mut Uc<'_>, off, _size, value| {
                    uc.get_data_mut().devices.usart_write(off, lo32(value));
                }),
            )
        })
        .and_then(|()| image.load_into(&mut UcMemory(uc)))
        .and_then(|()| uc.add_intr_hook(on_exception).map(drop))
        .and_then(|()| {
            let count = |uc: &mut Uc<'_>, _addr, _size| {
                let counted = &mut uc.get_data_mut().instructions;
                *counted = counted.map(|n| n + 1);
            };
            if opts.count_instructions {
                uc.get_data_mut().instructions = Some(0);
                uc.add_code_hook(1, 0, count).map(drop)
            } else {
                Ok(())
            }
        })
        .and_then(|()| uc.mem_read_as_vec(u64::from(FLASH_BASE), 8))
        .and_then(|v| {
            uc.reg_write(RegisterARM::SP, u64::from(word(&v[..4])))
                .map(|()| word(&v[4..]))
        })
}

/// Load `image` into a fresh machine and run it from the reset vector at [`FLASH_BASE`] until `SYS_EXIT`.
/// `Ok` means the guest called `SYS_EXIT`; [`Outcome::ok`] tells whether it reported success.
///
/// # Errors
/// [`RunError`] if the machine cannot be set up (e.g. a segment outside flash/SRAM) or the guest stops for
/// any reason other than `SYS_EXIT`.
pub fn run(image: &Image, opts: Options) -> Result<Outcome, RunError> {
    let (mut uc, reset) =
        Unicorn::new_with_data(Arch::ARM, Mode::THUMB | Mode::MCLASS, State::default())
            .and_then(|mut uc| setup(&mut uc, image, opts).map(|pc| (uc, pc)))
            .map_err(setup_err)?;
    let run = uc.emu_start(u64::from(reset | 1), 0, 0, 0);
    let pc = reg(&uc, RegisterARM::PC);
    let state = uc.get_data_mut();
    let started = run.and(state.hook_error.map_or(Ok(()), Err));
    if let Some(msg) = state.error.take() {
        return Err(RunError::Guest(msg));
    }
    // Err(..) from Unicorn (emu_start or a call inside a hook), or (not observed) a stop without SYS_EXIT
    let (Ok(()), Some(ok)) = (&started, state.exit) else {
        return Err(RunError::Unicorn {
            err: format!("stopped without SYS_EXIT: {started:?}"),
            pc,
        });
    };
    let output = [
        state.semihosting.console.0.as_slice(),
        &state.devices.uart_out,
    ]
    .concat();
    Ok(Outcome {
        ok,
        output,
        instructions: state.instructions,
    })
}

/// Interrupt hook: Unicorn reports every exception here instead of taking it. A `BKPT 0xAB` is a semihosting
/// call (handled, then execution resumes after it); anything else stops the run with an error.
fn on_exception(uc: &mut Uc<'_>, intno: u32) {
    let pc = reg(uc, RegisterARM::PC);
    let insn = uc
        .mem_read_as_vec(u64::from(pc), 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let handled = if insn == BKPT_SEMIHOST {
        semihost(uc, pc)
    } else {
        Err(format!(
            "exception {intno} at pc 0x{pc:08x} (instruction 0x{insn:04x})"
        ))
    };
    if let Err(msg) = handled {
        stop(uc, msg);
    }
}

/// Serves the semihosting call of the `BKPT 0xAB` at `pc`. `Err` is the message the run stops with.
fn semihost(uc: &mut Uc<'_>, pc: u32) -> Result<(), String> {
    let clock = uc
        .get_data()
        .instructions
        .map(|n| Instant::from_ps(n * INSTRUCTION_PS));
    // Without a clock, `now` is never read: the time operations are refused first.
    let call = Call {
        op: reg(uc, RegisterARM::R0),
        param: reg(uc, RegisterARM::R1),
        now: clock.unwrap_or(Instant::ZERO),
    };
    let fail = |e: &dyn std::fmt::Display| {
        format!(
            "semihosting operation 0x{:x} at pc 0x{pc:08x}: {e}",
            call.op
        )
    };
    if clock.is_none() && call.reads_time() {
        return Err(fail(&"no guest time without --count-instructions"));
    }
    let mut semihosting = std::mem::take(&mut uc.get_data_mut().semihosting);
    let result = semihosting.call(call, &mut UcMemory(uc));
    uc.get_data_mut().semihosting = semihosting;
    match result.map_err(|e| fail(&e))? {
        Semihosted::Return(r0) => {
            let resumed = uc
                .reg_write(RegisterARM::R0, u64::from(r0))
                .and_then(|()| uc.reg_write(RegisterARM::PC, u64::from((pc + 2) | 1)));
            record(uc, resumed);
        }
        Semihosted::Exit(exit) => {
            uc.get_data_mut().exit = Some(exit == Exit::Application { status: 0 });
            halt(uc);
        }
    }
    Ok(())
}

fn stop(uc: &mut Uc<'_>, msg: String) {
    uc.get_data_mut().error = Some(msg);
    halt(uc);
}

/// Ends `emu_start` after the current hook.
fn halt(uc: &mut Uc<'_>) {
    let stopped = uc.emu_stop();
    record(uc, stopped);
}

/// Keeps the first failing Unicorn call of a hook; [`run`] reports it instead of an outcome.
fn record(uc: &mut Uc<'_>, result: Result<(), UcError>) {
    let state = uc.get_data_mut();
    state.hook_error = state.hook_error.or(result.err());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_interleaves_streams_and_has_no_input() {
        let mut t = Transcript::default();
        for (stream, bytes) in [
            (Stream::Stdout, b"a"),
            (Stream::Stderr, b"b"),
            (Stream::Stdout, b"c"),
        ] {
            t.write(stream, bytes).unwrap();
        }
        assert_eq!(t.0, b"abc");
        assert_eq!(t.read(&mut [0; 4]).unwrap(), 0);
    }
}
