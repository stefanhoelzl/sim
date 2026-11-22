//! Loop regions at the Thumb level (execution.md "Loop regions", steps 3c/3d): with [`EngineConfig::regions`] on,
//! a loop that calls a function runs as one region with a guarded return, and the results equal regions off in
//! every configuration: registers, memory, every model, time, cycles, exits, blocks entered and helper calls.
//! The callee's return also leaves the guard's return site: to another return address (guard miss), to an
//! `EXC_RETURN` in handler mode (never a guard's target: an exception return) and to an even address
//! (`ArmStateBranch` runs before the guard and faults; the hard fault handler sets the stacked T bit again).

use sim_cortex_m::CortexM;
use sim_machine::{Compiler, EngineConfig, Execution, Exit, Lockstep, Warmup};
use sim_periph::SimDuration;
use sim_profile::Counter;
use std::num::{NonZeroU16, NonZeroU32};

use crate::support::*;

/// Where the region test code goes in flash (after the firmware image).
const CODE: u32 = FLASH + 0x3_8000;
/// The reset, hard fault and SVC vectors.
const RESET_VECTOR: u32 = FLASH + 4;
const HARDFAULT_VECTOR: u32 = FLASH + 3 * 4;
const SVCALL_VECTOR: u32 = FLASH + 11 * 4;
/// Simulated time of a run (100 MHz: 400 k cycles).
const TOTAL_PS: u64 = 4_000_000_000;

/// Thumb code built at a known address: halfwords with branch encoders.
struct Asm {
    base: u32,
    code: Vec<u16>,
}

impl Asm {
    fn here(&self) -> u32 {
        self.base + 2 * u32::try_from(self.code.len()).unwrap()
    }

    fn op(&mut self, halfwords: &[u16]) -> &mut Self {
        self.code.extend_from_slice(halfwords);
        self
    }

    /// The branch offset from the instruction here to `to` (relative to its PC + 4), in halfwords.
    fn offset(&self, to: u32) -> i32 {
        (i64::from(to) - i64::from(self.here() + 4))
            .try_into()
            .unwrap()
    }

    /// `b.n to`.
    fn b(&mut self, to: u32) -> &mut Self {
        let imm11 = (self.offset(to) / 2) & 0x7FF;
        self.op(&[0xE000 | u16::try_from(imm11).unwrap()])
    }

    /// `bne.n to`.
    fn bne(&mut self, to: u32) -> &mut Self {
        let imm8 = (self.offset(to) / 2) & 0xFF;
        self.op(&[0xD100 | u16::try_from(imm8).unwrap()])
    }

    /// `bl to` (forward, within 4 KB).
    fn bl(&mut self, to: u32) -> &mut Self {
        let imm11 = u16::try_from(self.offset(to) / 2).unwrap();
        assert!(imm11 < 0x800, "a near forward call");
        self.op(&[0xF000, 0xF800 | imm11])
    }

    /// `movw rd, #imm` and `movt rd, #imm`.
    fn mov32(&mut self, rd: u16, value: u32) -> &mut Self {
        for (first, imm) in [(0xF240, value & 0xFFFF), (0xF2C0, value >> 16)] {
            let imm = u16::try_from(imm).unwrap();
            let (i, imm4, imm3, imm8) = (imm >> 11 & 1, imm >> 12, imm >> 8 & 7, imm & 0xFF);
            self.op(&[first | i << 10 | imm4, imm3 << 12 | rd << 8 | imm8]);
        }
        self
    }

    /// The calling loop from here: `loop: bl func; ret: b c; nop; alt: adds r7, #1; c: adds r0, #1;
    /// movs r6, #0; lsls r2, r0, #(32 - log2); bne loop; <delta>; b loop; func: adds r1, #1; add lr, r6; bx lr`.
    /// Every (1 << log2)th iteration `delta` sets r6, which moves the next call's return address by r6. `ret` is the
    /// guard's return site.
    fn calling_loop(&mut self, delta: u16, log2: u16) -> u32 {
        let top = self.here();
        let func = top + 22;
        self.bl(func);
        let ret = self.here();
        self.b(ret + 6).op(&[0xBF00, 0x3701]);
        self.op(&[0x3001, 0x2600, 0x0042 | (32 - log2) << 6])
            .bne(top);
        self.op(&[delta]).b(top);
        assert_eq!(self.here(), func);
        self.op(&[0x3101, 0x44B6, 0x4770]);
        ret
    }

    fn bytes(&self) -> Vec<u8> {
        self.code.iter().flat_map(|h| h.to_le_bytes()).collect()
    }
}

/// How the callee's return leaves the guard's return site every 8th iteration (every 4096th for [`Leave::ArmState`]:
/// the T bit is part of the translation configuration, so each fault flushes the code cache twice).
#[derive(Debug, Clone, Copy)]
enum Leave {
    /// Four bytes past the return site (`movs r6, #4`): a guard miss.
    Miss,
    /// The loop runs in the SVC handler and the return address becomes its `EXC_RETURN` (`subs r6, r5, r4`
    /// with r5 = `EXC_RETURN`, r4 = the return address): the exception returns, thread mode calls SVC again.
    ExcReturn,
    /// One below the return address (`subs r6, #1`): bit 0 clear, an `ArmStateBranch`.
    ArmState,
}

/// The program: reset code at `CODE`, the hard fault handler (counts in r7, sets the stacked T bit) and for
/// [`Leave::ExcReturn`] the SVC handler. Returns the image and the vectors that point into it.
fn program(leave: Leave) -> (Vec<u8>, [(u32, u32); 3]) {
    let mut a = Asm {
        base: CODE,
        code: Vec::new(),
    };
    // HardFault: r7 += 1; stacked xPSR |= T; return.
    let fault = a.here();
    a.op(&[0x3701, 0x9A07, 0x2301, 0x061B, 0x431A, 0x9207, 0x4770]);
    let reset = a.here();
    a.op(&[0x2000, 0x2100, 0x2600, 0x2700]);
    let svcall = match leave {
        Leave::Miss => {
            a.calling_loop(0x2604, 3);
            fault
        }
        Leave::ArmState => {
            a.calling_loop(0x3E01, 12);
            fault
        }
        Leave::ExcReturn => {
            // Thread mode: `t: svc #0; adds r7, #1; b t`.
            let t = a.here();
            a.op(&[0xDF00, 0x3701]).b(t);
            // SVCall: r5 = EXC_RETURN, r4 = the loop's return address | 1, r6 = 0.
            let svcall = a.here();
            let ret = svcall + 2 + 8 + 2 + 4;
            a.op(&[0x4675]).mov32(4, ret | 1).op(&[0x2600]);
            assert_eq!(a.calling_loop(0x1B2E, 3), ret);
            svcall
        }
    };
    let vectors = [
        (RESET_VECTOR, reset | 1),
        (HARDFAULT_VECTOR, fault | 1),
        (SVCALL_VECTOR, svcall | 1),
    ];
    (a.bytes(), vectors)
}

/// What a run of a program observed.
#[derive(Debug, PartialEq, Eq)]
struct Observed {
    exit: Exit,
    fingerprint: String,
    /// Blocks entered (exact statistics) and helper calls.
    jit: [u64; 2],
}

/// The production mode with a virtual worker of `latency` guest cycles per job.
fn production_in_lockstep(latency: u32) -> EngineConfig {
    EngineConfig::production().with_execution(Execution::Compile {
        warmup: Some(Warmup {
            threshold: NonZeroU32::MIN,
            compiler: Compiler::Workers {
                count: NonZeroU16::MIN,
                lockstep: Some(Lockstep { latency }),
            },
        }),
    })
}

/// Runs `leave`'s program with `execution`, regions on or off; what was observed, r1 (calls), r7 (misses,
/// exception returns or faults) and the host bytes of the code cache.
fn run(leave: Leave, execution: EngineConfig, regions: bool) -> (Observed, [u32; 2], usize) {
    let mut r = counted_testbed(BUSY, execution.with_regions(regions));
    let (image, vectors) = program(leave);
    assert!(r.m.write_memory(CODE, &image));
    for (at, handler) in vectors {
        assert!(r.m.write_memory(at, &handler.to_le_bytes()));
    }
    let exit = r.m.run_for(SimDuration::from_ps(TOTAL_PS)).unwrap();
    let regs = r.m.core::<CortexM>().unwrap().registers().r;
    let stats = r.m.profiler().counts();
    let observed = Observed {
        exit,
        fingerprint: r.fingerprint(),
        jit: [stats[Counter::Blocks], stats[Counter::HelperCalls]],
    };
    (
        observed,
        [regs[1], regs[7]],
        r.m.jit_cache_size().code_bytes,
    )
}

/// Every way the callee's return leaves the guard's return site.
const LEAVES: [Leave; 3] = [Leave::Miss, Leave::ExcReturn, Leave::ArmState];

/// The lockstep latency, in guest cycles, at which a loop header reaches its region threshold interpreted: a few
/// dispatches of its blocks with the exception entries between them (the clock is the core's cycles). Measured
/// on the lockstep clock: `Miss` and `ExcReturn` form their region from 13, `ArmState` from 20 (not at 15),
/// all three up to at least 63; 30 is inside for all three.
const REGION_LATENCY: u32 = 30;

/// Regions on and off give the same results, in lockstep and with the free-running worker. Lockstep forms the
/// same regions in every run: with a latency of [`REGION_LATENCY`] guest cycles the loop header is still
/// interpreted at its region threshold and its region is installed long before the end (latencies 0 and 1 install
/// its single first, a missed header; with 1024 the region job, 1024 cycles per member, may not outlast
/// [`Leave::ArmState`]'s flushes).
#[test]
fn regions_change_nothing_at_the_thumb_level() {
    for leave in LEAVES {
        for latency in [0, 1, REGION_LATENCY, 1024] {
            let execution = production_in_lockstep(latency);
            let (off, [calls, left], off_bytes) = run(leave, execution, false);
            // r1 is stacked: the SVCall handler's calls are lost at each exception return (9 calls per return).
            let thread = !matches!(leave, Leave::ExcReturn);
            assert!(
                (calls > 1000 || !thread) && left > 0,
                "{leave:?}: {calls} calls, {left} left the return site"
            );
            let (on, _, on_bytes) = run(leave, execution, true);
            assert_eq!(on, off, "{leave:?}, latency {latency}");
            assert!(
                on_bytes > off_bytes || latency != REGION_LATENCY,
                "{leave:?}, latency {latency}: no region compiled ({on_bytes} vs {off_bytes} code bytes)"
            );
        }
        let (off, ..) = run(leave, EngineConfig::production(), false);
        let (on, ..) = run(leave, EngineConfig::production(), true);
        assert_eq!(on, off, "{leave:?}, free-running worker");
    }
}
