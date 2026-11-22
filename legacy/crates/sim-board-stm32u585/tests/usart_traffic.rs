//! USART1 traffic in a machine: `tests/firmware/usart-traffic.elf` (`usart_traffic.c`, built by `gen.py`) sends
//! characters that a loopback partner on the USART's line hands back to its receiver, with the S2 accesses (GPIOA
//! writes, ISR polling, CR1 read-modify-write) around them, so every access runs the framework's reconciliation
//! with all four USART clock timers in use (transmitter, receiver, idle frame, receiver timeout) and a partner's
//! trigger on a `Stamp`. A run split into fine slices with absolute ends must leave the whole state as one long run
//! does.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::num::NonZeroU32;

mod u585_core;

use sim_board::CortexM33;
use sim_board_stm32u585::{APB, USART1_IRQ};
use sim_iface::{BitTime, BusDrive, Format, Level, Parity, StopBits, Symbol, Truncated, UartRx};
use sim_loader::{Image, LoadTarget};
use sim_machine::{
    BuildOptions, Composite, EngineConfig, Exit, Handle, Harness, Machine, Memory, MemoryBlock,
    ProbeId, Recorder,
};
use sim_periph::{Freq, Instant, SimDuration};
use sim_periph_generic::FixedClock;
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::u585;
use sim_periph_stm32::usart::Usart;
use sim_profile::Counter;
use sim_semihost::{Config, MemConsole, Semihosting};
use sim_types::Addr;
use u585_core::{Fabric, core, range};

use loopback::Loopback;

const FIRMWARE: &[u8] = include_bytes!("firmware/usart-traffic.elf");

/// What the firmware prints: every character came back; the checksum of the ISR values it read.
const OUTPUT: &str = "usart-traffic chars=24 received=24 acc=";

/// The firmware's SRAM (its data, bss and stack); its flash is at `0x0800_0000`.
const SRAM: u32 = 0x2000_0000;
const SRAM_SIZE: u32 = 768 << 10;

/// Simulated time that covers the whole firmware run (it exits after about 2.9 ms).
const TOTAL_PS: u64 = 4_000_000_000;

/// A UART partner that sends back what it receives: each character the USART starts on its `tx` reaches the
/// USART's `rx` at its start-bit middle, `t_S + ½ bit_time` of the sender's emission instant `t_S` (uart.md
/// "Time points"; crates/sim-periph-stm32/spec/usart/spec.md "Input sampling": the root-sampled `drive` delivers an
/// item 1 ps after its emission, and the partner times from the emission), through a trigger on a `Stamp`. The line
/// has no routed pin, so it idles High after an abort (planned uart.md rule 3): an abort before the start-bit
/// middle delivers nothing (the start bit is rejected), one at or after the middle of the last sampled bit (the
/// first stop bit, the last bit of a break) truncates nothing, and one between them delivers
/// `Truncated { bits_sent, line: High }` at the first bit middle after the abort.
#[sim_regs_macro::model]
pub mod loopback {
    use serde::{Deserialize, Serialize};
    use sim_iface::{BitTime, BusDrive, Level, Parity, Symbol, Truncated, UartDrive, UartRx};
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{Instant, Sampled, SimDuration, State, Stream};

    /// The partner's description.
    pub struct Loopback {}

    /// The delay of the root-sampled `drive`: its reaction runs this long after the emission.
    const DELIVERY: SimDuration = SimDuration::from_ps(1);

    /// The character on the line, from its `Start` to the next `Start` or an `Abort`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct InFlight {
        /// Its start edge: the emission instant of its `Start`.
        t0: Instant,
        symbol: Symbol,
    }

    struct Model {
        /// The USART's `tx`.
        pub drive: Sampled<Stream<UartDrive>>,
        /// To the USART's `rx`.
        pub rx: Stream<UartRx>,
        in_flight: State<Option<InFlight>>,
        /// The start-bit middle of the character in flight lies ahead.
        waiting: State<bool>,
        /// The start-bit middle of the character in flight.
        middle: Stamp,
        /// The truncation of an aborted character, due at `cut_at`.
        cut: State<Option<Truncated>>,
        cut_at: Stamp,
        /// Every character handed back, with the time in picoseconds.
        echoed: State<Vec<(u64, Symbol)>>,
        /// The instant of the running reaction.
        at: Stamp,
    }

    impl Model {
        #[on(drive)]
        fn drive(&mut self, items: &[UartDrive]) {
            self.at.record();
            let now = self.at.expect("recorded");
            let sent = now - DELIVERY;
            for item in items {
                match *item {
                    BusDrive::Start(symbol) => {
                        *self.in_flight = Some(InFlight { t0: sent, symbol });
                        *self.waiting = true;
                        self.middle.record_after(middle(sent, &symbol, 0) - now);
                    }
                    BusDrive::Abort => self.abort(now, sent),
                    BusDrive::Reply(never) => match never {},
                }
            }
        }

        #[on(Step::events(&self.middle), when = *self.waiting)]
        fn hand_back(&mut self) {
            *self.waiting = false;
            if let Some(InFlight { symbol, .. }) = *self.in_flight {
                self.at.record();
                self.echoed
                    .push((self.at.expect("recorded").as_ps(), symbol));
                self.rx.push(UartRx::Symbol(symbol));
            }
        }

        #[on(Step::events(&self.cut_at), when = self.cut.is_some())]
        fn truncate(&mut self) {
            if let Some(truncated) = self.cut.take() {
                self.rx.push(UartRx::Truncated(truncated));
            }
        }

        /// The `Abort` the USART emitted at `at`, taken at `now`.
        fn abort(&mut self, now: Instant, at: Instant) {
            *self.waiting = false;
            let Some(InFlight { t0, symbol }) = self.in_flight.take() else {
                return;
            };
            let sampled = sampled_bits(&symbol);
            let bits_sent: u32 = (0..sampled)
                .take_while(|&k| middle(t0, &symbol, u64::from(k)) <= at)
                .map(|_| 1)
                .sum();
            if (1..sampled).contains(&bits_sent) {
                *self.cut = Some(Truncated {
                    bits_sent,
                    line: Level::High,
                });
                let point = middle(t0, &symbol, u64::from(bits_sent));
                self.cut_at.record_after(point - now);
            }
        }
    }

    impl Model {
        /// Every character handed back, with the time in picoseconds.
        pub(crate) fn echoed(&self) -> &[(u64, Symbol)] {
            &self.echoed
        }
    }

    /// The middle of bit `k` of `symbol` started at `t0` (bit 0 is the start bit).
    fn middle(t0: Instant, symbol: &Symbol, k: u64) -> Instant {
        let bit_time = match symbol {
            Symbol::Char { format, .. } => format.bit_time,
            Symbol::Break { bit_time, .. } => *bit_time,
        };
        bit_time
            .at_fraction(t0, k, 1, BitTime::HALVES)
            .unwrap_or(Instant::MAX)
    }

    /// The bits a receiver samples: a character's start, data and parity bits and its first stop bit, every bit of
    /// a break.
    fn sampled_bits(symbol: &Symbol) -> u32 {
        match symbol {
            Symbol::Char { format, .. } => {
                2 + u32::from(format.data_bits) + u32::from(format.parity != Parity::None)
            }
            Symbol::Break { bits, .. } => *bits,
        }
    }
}

/// The test machine: the U585 core at 4 MHz, its flash and SRAM, GPIOA and USART1 at their windows on the
/// matrix and on APB2 behind its bridge, the USART kernel clock at 16 MHz, its line looped back, its interrupt
/// on NVIC line `USART1_IRQ`, semihosting.
struct Rig {
    m: Machine,
    semihosting: ProbeId,
    partner: Handle<Loopback>,
}

fn mhz(n: u64) -> Freq {
    Freq::hz(n * 1_000_000).unwrap()
}

/// The description of [`Rig`].
#[derive(Composite)]
struct Board {
    hclk: FixedClock,
    usart1_ker_ck: FixedClock,
    core: CortexM33,
    flash: MemoryBlock,
    sram: MemoryBlock,
    gpioa: Gpio,
    usart1: Usart,
    partner: Loopback,
    fabric: Fabric,
}

fn board() -> Board {
    let hclk = FixedClock::builder().freq(mhz(4)).build();
    let kernel = FixedClock::builder().freq(mhz(16)).build();
    let core = core();
    let flash = MemoryBlock::new(Memory::flash(2 << 20));
    let sram = MemoryBlock::new(Memory::ram(SRAM_SIZE));
    let gpioa = Gpio::of(Port::A).build();
    let usart1 = Usart::usart().build();
    let partner = Loopback::default();
    let fabric = Fabric::new(&core, (&flash, 2 << 20), APB[1].clone(), |matrix, s_ahb| {
        matrix
            .output(SRAM..SRAM + SRAM_SIZE)
            .to(&sram)
            .from([s_ahb]);
        matrix.output(range(u585::GPIOA)).to(&gpioa).from([s_ahb]);
    });
    fabric.apb.output(range(u585::USART1)).to(&usart1);
    hclk.clock().to(core.cpu.processor_clock());
    hclk.clock().to(gpioa.clock());
    kernel.clock().to(usart1.kernel_clock());
    usart1.irq().to(core.cpu.irq(USART1_IRQ));
    usart1.tx().to(partner.drive());
    partner.rx().to(usart1.rx());
    Board {
        hclk,
        usart1_ker_ck: kernel,
        core,
        flash,
        sram,
        gpioa,
        usart1,
        partner,
        fabric,
    }
}

fn rig(jit: EngineConfig) -> Rig {
    let mut options = BuildOptions::new();
    options.jit(jit);
    options.profiler(Recorder::counting());
    let semihosting = options.probe(Semihosting::new(Config::default(), MemConsole::new()));
    let mut m = Machine::build_with(&board(), options).unwrap();
    Image::from_elf(FIRMWARE)
        .unwrap()
        .load_into(&mut Loader(&mut m))
        .unwrap();
    Rig {
        semihosting,
        partner: m.find("partner").unwrap(),
        m,
    }
}

/// The machine's memory as an image loader's target.
struct Loader<'a>(&'a mut Machine);

impl LoadTarget for Loader<'_> {
    type Error = String;

    fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), String> {
        self.0
            .write_memory(addr.get(), bytes)
            .then_some(())
            .ok_or_else(|| format!("nothing at {addr:?}"))
    }
}

impl Rig {
    /// Runs up to the absolute time `end` (the machine may stop past it: the next run starts there).
    fn run_to(&mut self, end: u64) -> Exit {
        let now = self.m.now().as_ps();
        self.m
            .run_for(SimDuration::from_ps(end.saturating_sub(now)))
            .unwrap()
    }

    fn console(&self) -> String {
        let probe: &Semihosting<MemConsole> = self.m.probe(self.semihosting).unwrap();
        String::from_utf8(probe.console().stdout.clone()).unwrap()
    }

    /// Everything that makes up the machine's state: the machine's snapshot (the core, every model, the pins and
    /// the samplings in flight of a machine of this one description), all of SRAM, the time, the CPU position, the
    /// dispatch counters and the console.
    fn fingerprint(&mut self) -> String {
        let mut sram = vec![0; SRAM_SIZE as usize];
        assert!(self.m.read_memory(SRAM, &mut sram));
        let snapshot = self.m.snapshot().unwrap().to_bytes();
        let counts = self.m.profiler().counts();
        let dispatch = [
            Counter::Deliveries,
            Counter::Mmio,
            Counter::Timers,
            Counter::Commits,
        ]
        .map(|c| counts[c]);
        format!(
            "snapshot {:x} | sram {:x} | now {:?} | cpu {:?} | {:?} | {:?}",
            fnv(&snapshot),
            fnv(&sram),
            self.m.now(),
            self.m.cpu_cycles(),
            dispatch,
            self.console()
        )
    }
}

/// FNV-1a over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Runs to `TOTAL_PS` in slices of `ps` with absolute ends; the exit of the guest is not the end of the run
/// (the halted machine stays where it is).
fn sliced(ps: u64) -> Rig {
    let mut r = rig(EngineConfig::default());
    let mut end = 0;
    let mut exited = false;
    while end < TOTAL_PS {
        end = (end + ps).min(TOTAL_PS);
        while r.m.now().as_ps() < end {
            match r.run_to(end) {
                Exit::TimeReached => {}
                Exit::ProbeExit(code) => {
                    assert_eq!(code, 0, "{}", r.console());
                    exited = true;
                    break;
                }
                other => panic!("stopped: {other:?}"),
            }
        }
        if exited {
            break;
        }
    }
    assert!(exited, "the firmware ends within {TOTAL_PS} ps");
    r
}

#[test]
fn the_firmware_gets_every_character_back() {
    let mut r = sliced(TOTAL_PS);
    assert!(r.console().starts_with(OUTPUT), "{}", r.console());
    let sent: Vec<u16> = (0x41..0x41 + 24).collect();
    let echoed: Vec<u16> =
        r.m.model(r.partner)
            .echoed()
            .iter()
            .map(|(_, symbol)| match symbol {
                Symbol::Char { data, .. } => *data,
                Symbol::Break { .. } => panic!("a break"),
            })
            .collect();
    assert_eq!(echoed, sent);
    // The firmware's `received` array in SRAM (word-aligned, the only place with 'A' followed by 'B').
    let mut sram = vec![0; SRAM_SIZE as usize];
    assert!(r.m.read_memory(SRAM, &mut sram));
    let words: Vec<u32> = sram
        .chunks(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    let at = words.windows(2).position(|w| w == [0x41, 0x42]).unwrap();
    let received: Vec<u16> = words[at..at + 24]
        .iter()
        .map(|&w| u16::try_from(w).unwrap())
        .collect();
    assert_eq!(received, sent);
    let counters = r.m.profiler().counts();
    assert!(
        counters[Counter::Mmio] > 24 * 20 && counters[Counter::Timers] > 24 * 4,
        "polling around every character, all clock timers fire: {counters:?}"
    );
}

#[test]
fn splitting_usart_traffic_changes_nothing() {
    let whole = sliced(TOTAL_PS).fingerprint();
    // Fine slices: a kernel-clock cycle (62.5 ns) and odd lengths around a bit time (8.69 µs) and a CPU cycle.
    for ps in [62_500, 249_999, 1_000_001, 8_687_501, 13_000_000] {
        let split = sliced(ps).fingerprint();
        assert!(split == whole, "slices of {ps} ps differ");
    }
}

#[test]
fn block_layout_changes_nothing_in_usart_traffic() {
    let whole = sliced(TOTAL_PS).fingerprint();
    for max_block_instrs in [1, 5] {
        let jit = EngineConfig::default().with_max_block_instrs(max_block_instrs);
        let mut r = rig(jit);
        loop {
            match r.run_to(TOTAL_PS) {
                Exit::ProbeExit(0) => break,
                Exit::TimeReached => {}
                other => panic!("stopped: {other:?}"),
            }
        }
        assert!(
            r.fingerprint() == whole,
            "{max_block_instrs} instructions per block"
        );
    }
}

/// One bit at 115 107.9 baud (16 MHz / 139): 8.6875 µs, so every bit middle is a whole picosecond.
const BIT_PS: u64 = 8_687_500;

/// 8N1 at [`BIT_PS`].
fn format() -> Format {
    Format {
        bit_time: BitTime::of_clock(mhz(16), NonZeroU32::new(139).unwrap()).unwrap(),
        data_bits: 8,
        parity: Parity::None,
        stop: StopBits::One,
    }
}

/// `n` half bits in picoseconds.
const fn halves(n: u64) -> u64 {
    n * BIT_PS / 2
}

#[test]
fn the_loopback_hands_back_at_the_start_bit_middle_and_truncates_an_aborted_character() {
    let partner = Loopback::default();
    let (drive, rx) = (partner.drive(), partner.rx());
    let mut h = Harness::default().join(partner).build().unwrap();
    let at = |h: &mut Harness, ps: u64| h.advance_to(Instant::from_ps(ps));
    let (ch, brk) = (
        Symbol::char(0x41, format()),
        Symbol::Break {
            bits: 13,
            bit_time: format().bit_time,
        },
    );
    // A whole character: handed back at its start-bit middle.
    let t1 = 1_000_000;
    at(&mut h, t1);
    h.push(&drive, BusDrive::Start(ch));
    // An abort before the start-bit middle: the idle line rejects the start bit, nothing is handed back.
    let t2 = t1 + halves(20);
    at(&mut h, t2);
    h.push(&drive, BusDrive::Start(ch));
    at(&mut h, t2 + halves(1) / 2);
    h.push(&drive, BusDrive::Abort);
    // An abort 1 ps after the middle of data bit 2 (bit 3): 4 bits sampled, the cut at the middle of bit 4.
    let t3 = t2 + halves(20);
    at(&mut h, t3);
    h.push(&drive, BusDrive::Start(ch));
    at(&mut h, t3 + halves(7) + 1);
    h.push(&drive, BusDrive::Abort);
    // An abort at the middle of the stop bit (bit 9): the character is complete, no truncation.
    let t4 = t3 + halves(20);
    at(&mut h, t4);
    h.push(&drive, BusDrive::Start(ch));
    at(&mut h, t4 + halves(19));
    h.push(&drive, BusDrive::Abort);
    // A break cut after 2 of its 13 bits: the cut at the middle of bit 2.
    let t5 = t4 + halves(20);
    at(&mut h, t5);
    h.push(&drive, BusDrive::Start(brk));
    at(&mut h, t5 + halves(4));
    h.push(&drive, BusDrive::Abort);
    // An abort with no character in flight changes nothing.
    h.push(&drive, BusDrive::Abort);
    at(&mut h, t5 + halves(40));
    let cut = |bits_sent| {
        UartRx::Truncated(Truncated {
            bits_sent,
            line: Level::High,
        })
    };
    let got: Vec<(u64, UartRx)> = h
        .history(&rx)
        .into_iter()
        .map(|(t, item)| (t.as_ps(), item))
        .collect();
    assert_eq!(
        got,
        [
            (t1 + halves(1), UartRx::Symbol(ch)),
            (t3 + halves(1), UartRx::Symbol(ch)),
            (t3 + halves(9), cut(4)),
            (t4 + halves(1), UartRx::Symbol(ch)),
            (t5 + halves(1), UartRx::Symbol(brk)),
            (t5 + halves(5), cut(2)),
        ]
    );
}
