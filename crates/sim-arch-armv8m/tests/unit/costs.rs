//! The static cost of each class, and the refill a taken branch and every write of the pc charge on top. Each case runs
//! one instruction from the same state.

use sim_arch_armv8m::{CostClass as C, FpState, Fpu};

use crate::{CODE, RAM, core, cycles, now, step};

/// One instruction, and the classes its run charges.
type Case = (&'static [u16], &'static [C]);

const ALU: Case = (&[0x2001], &[C::Alu]); // movs r0, #1

/// One case per class.
const CLASSES: [Case; 22] = [
    ALU,
    (&[0xFB01, 0xF002], &[C::Multiply]), // mul r0, r1, r2
    (&[0xFB01, 0x3002], &[C::MultiplyAccumulate]), // mla r0, r1, r2, r3
    (&[0xFBA2, 0x0103], &[C::MultiplyLong]), // umull r0, r1, r2, r3
    (&[0xFBB1, 0xF0F2], &[C::Divide]),   // udiv r0, r1, r2
    (&[0x9800], &[C::Load]),             // ldr r0, [sp]
    (&[0xE9DD, 0x0100], &[C::LoadDual]), // ldrd r0, r1, [sp]
    (&[0x9000], &[C::Store]),            // str r0, [sp]
    (&[0xE9CD, 0x0100], &[C::StoreDual]), // strd r0, r1, [sp]
    (&[0xE891, 0x001C], &[C::LoadMultiple(3)]), // ldm r1, {r2, r3, r4}
    (&[0xB407], &[C::StoreMultiple(3)]), // push {r0, r1, r2}
    (&[0xE85D, 0x0F00], &[C::LoadExclusive]), // ldrex r0, [sp]
    (&[0xE84D, 0x0100], &[C::StoreExclusive]), // strex r1, r0, [sp]
    (&[0xD000], &[C::Branch]),           // beq .+4, not taken
    (&[0xE8D1, 0xF002], &[C::TableBranch, C::Refill]), // tbb [r1, r2]
    (&[0xBF08], &[C::It]),               // it eq
    (&[0xF3EF, 0x8008], &[C::System]),   // mrs r0, msp
    (&[0xF3BF, 0x8F5F], &[C::Barrier]),  // dmb
    (&[0xBF00], &[C::Hint]),             // nop
    (&[0xBF30], &[C::Wait]),             // wfi
    (&[0xDF05], &[C::Exception]),        // svc #5
    (&[0x468F], &[C::Alu, C::Refill]),   // mov pc, r1
];

/// The other instructions of each class.
const MEMBERS: [Case; 35] = [
    (&[0xFB91, 0xF0F2], &[C::Divide]),            // sdiv r0, r1, r2
    (&[0xBC01], &[C::LoadMultiple(1)]),           // pop {r0}
    (&[0xC10C], &[C::StoreMultiple(2)]),          // stm r1!, {r2, r3}
    (&[0xE002], &[C::Branch, C::Refill]),         // b .+8
    (&[0xD100], &[C::Branch, C::Refill]),         // bne .+4, taken
    (&[0xB110], &[C::Branch]),                    // cbz r0, .+8, not taken
    (&[0xB910], &[C::Branch, C::Refill]),         // cbnz r0, .+8, taken
    (&[0xF000, 0xF802], &[C::Branch, C::Refill]), // bl .+8
    (&[0x4770], &[C::Branch, C::Refill]),         // bx lr
    (&[0x4780], &[C::Branch, C::Refill]),         // blx r0
    (&[0xE8D1, 0xF012], &[C::TableBranch, C::Refill]), // tbh [r1, r2, lsl #1]
    (&[0xF381, 0x8809], &[C::System]),            // msr psp, r1
    (&[0xB672], &[C::System]),                    // cpsid i
    (&[0xF3BF, 0x8F4F], &[C::Barrier]),           // dsb
    (&[0xF3BF, 0x8F6F], &[C::Barrier]),           // isb
    (&[0xF3BF, 0x8F2F], &[C::Barrier]),           // clrex
    (&[0xBF10], &[C::Hint]),                      // yield
    (&[0xBF40], &[C::Hint]),                      // sev
    (&[0xF3AF, 0x8000], &[C::Hint]),              // nop.w
    (&[0xF3AF, 0x8001], &[C::Hint]),              // yield.w
    (&[0xF3AF, 0x8014], &[C::Hint]),              // csdb
    (&[0xF891, 0xF000], &[C::Hint]),              // pld [r1]
    (&[0xF991, 0xF000], &[C::Hint]),              // pli [r1]
    (&[0xBF20], &[C::Wait]),                      // wfe
    (&[0xF3AF, 0x8003], &[C::Wait]),              // wfi.w
    (&[0xDE03], &[C::Exception]),                 // udf #3
    (&[0xF7F0, 0xA12C], &[C::Exception]),         // udf.w #300
    (&[0xBE07], &[C::Exception]),                 // bkpt #7
    (&[0xEE00, 0x0010], &[C::Exception]),         // mcr p0, 0, r0, c0, c0, 0: NOCP
    (&[0x448F], &[C::Alu, C::Refill]),            // add pc, r1
    (&[0xF8DD, 0xF000], &[C::Load, C::Refill]),   // ldr pc, [sp]
    (&[0xBD00], &[C::LoadMultiple(1), C::Refill]), // pop {pc}
    (&[0xE89D, 0x8001], &[C::LoadMultiple(2), C::Refill]), // ldm sp, {r0, pc}
    (&[0xF85D, 0xFB04], &[C::Load, C::Refill]),   // ldr pc, [sp], #4
    (&[0xE8B1, 0x0000], &[C::LoadMultiple(0)]),   // ldm r1!, {}: a NOP on the M33
];

/// Runs `code`, one instruction, from a state where every operand is valid: r0 nonzero and odd, a branch target
/// in the RAM; r1 the RAM; r2 and r3 small; LR odd, in the code; SP in the RAM.
fn charged(insn: &[u16]) -> u64 {
    let mut core = core(insn);
    core.state_mut().r[0] = RAM + 1;
    core.state_mut().r[1] = RAM;
    core.state_mut().r[2] = 3;
    core.state_mut().r[3] = 5;
    core.state_mut().lr = CODE + 1;
    step(&mut core);
    now(&core)
}

fn check(cases: &[Case]) {
    for &(code, classes) in cases {
        let expected: u64 = classes.iter().map(|&class| cycles(class)).sum();
        assert_eq!(charged(code), expected, "{code:x?} {classes:?}");
    }
}

#[test]
fn each_class_charges_its_cycles() {
    check(&CLASSES);
}

#[test]
fn each_member_of_a_class_charges_its_cycles() {
    check(&MEMBERS);
}

/// An instruction under EPSR.T 0 raises INVSTATE, an exception of its own.
#[test]
fn inv_state_charges_the_exception_class() {
    let mut core = core(ALU.0);
    core.state_mut().t = 0;
    step(&mut core);
    assert_eq!(now(&core), cycles(C::Exception));
}

/// The FP classes, on a core with the FPU and CP10 on: vmov.f32 s0, #1.0; vmov s0, r1; vldmia r1, {s0-s2}; vstr d0,
/// \[r1\]; vadd.f32 s0, s1, s2; vfma.f32 s0, s1, s2; vdiv.f32 s0, s1, s2.
#[test]
fn each_fp_class_charges_its_cycles() {
    let cases: [Case; 7] = [
        (&[0xEEB7, 0x0A00], &[C::FpMove]),
        (&[0xEE00, 0x1A10], &[C::FpTransfer]),
        (&[0xEC91, 0x0A03], &[C::FpLoadMultiple(3)]),
        (&[0xED81, 0x0B00], &[C::FpStoreMultiple(2)]),
        (&[0xEE30, 0x0A81], &[C::FpArithmetic]),
        (&[0xEEA0, 0x0A81], &[C::FpMultiplyAccumulate]),
        (&[0xEE80, 0x0A81], &[C::FpDivide]),
    ];
    for (code, classes) in cases {
        let mut core = core(code);
        let mut fp = FpState::new(Fpu::FPV5_SINGLE);
        fp.set_cpacr(0xF << 20);
        core.state_mut().fp = fp;
        core.state_mut().r[1] = RAM;
        step(&mut core);
        assert_eq!(now(&core), cycles(classes[0]), "{code:x?}");
    }
}
