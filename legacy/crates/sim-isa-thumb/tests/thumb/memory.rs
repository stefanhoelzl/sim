//! Loads and stores beyond the L1 corpus: alignment traps, register-list corner cases (100230 r1p0-08 §C.4),
//! interworking loads into the PC, exclusives, table branches, unprivileged accesses and division traps.

use sim_ir::AccessKind;
use sim_isa_thumb::{Helper, Trap, UsageFault};

use crate::blocks::{PC, cpu};
use crate::cpu::{Outcome, UNALIGNED, exec, step};

const RAM: u32 = 0x2000_0000;

#[test]
fn unalign_trp_traps_misaligned_single_accesses() {
    // ldr r0, [r1]; ldrh r0, [r1]; ldr r0, [r1, r2]
    for code in [0x6808u16, 0x8808, 0x5888] {
        for (trp, outcome) in [
            (false, Outcome::Completed),
            (true, Outcome::Exception(UNALIGNED)),
        ] {
            let mut c = cpu(&[code]);
            c.regs[1] = RAM + 1;
            c.unalign_trp = trp;
            assert_eq!(step(&mut c), outcome);
        }
    }
    // ldr r0, [sp, #4] is aligned by construction: no check at all.
    let mut c = cpu(&[0x9801]);
    c.unalign_trp = true;
    assert_eq!(step(&mut c), Outcome::Completed);
    assert_eq!(c.helpers, []);
}

#[test]
fn multiple_transfers_require_alignment() {
    // ldm r0, {r1, r2}
    let mut c = cpu(&[0xE890, 0x0006]);
    c.regs[0] = RAM + 2;
    assert_eq!(step(&mut c), Outcome::Exception(UNALIGNED));
    assert_eq!(
        c.helpers,
        [(Helper::Trap, vec![u64::from(UNALIGNED.id().0)])]
    );
}

#[test]
fn register_list_corner_cases() {
    // ldmia.w r0, {} and stmia.w r0, {} (empty lists) are NOPs.
    for code in [[0xE890u16, 0x0000], [0xE880, 0x0000]] {
        let mut c = cpu(&code);
        c.regs[0] = RAM;
        assert_eq!(step(&mut c), Outcome::Completed);
        assert_eq!((c.regs[0], c.regs[15]), (RAM, PC + 4));
    }
    // ldmia.w r0!, {r0, r1}: the base gets the loaded value.
    let mut c = cpu(&[0xE8B0, 0x0003]);
    c.regs[0] = RAM;
    c.write_bytes(RAM, &[0x11, 0, 0, 0, 0x22, 0, 0, 0]);
    step(&mut c);
    assert_eq!((c.regs[0], c.regs[1]), (0x11, 0x22));
    // stmia.w r0!, {r0, r1}: the original base is stored, then written back.
    let mut c = cpu(&[0xE8A0, 0x0003]);
    (c.regs[0], c.regs[1]) = (RAM, 5);
    step(&mut c);
    assert_eq!(
        (c.byte(RAM), c.byte(RAM + 1), c.byte(RAM + 4), c.regs[0]),
        (0x00, 0x00, 5, RAM + 8)
    );
    // ldmdb r0!, {r1, r2} (writeback below the base)
    let mut c = cpu(&[0xE930, 0x0006]);
    c.regs[0] = RAM + 8;
    c.write_bytes(RAM, &[1, 0, 0, 0, 2, 0, 0, 0]);
    step(&mut c);
    assert_eq!((c.regs[0], c.regs[1], c.regs[2]), (RAM, 1, 2));
}

#[test]
fn loads_into_the_pc_interwork() {
    // pop {r0, pc} to an even address: EPSR.T is cleared through the helper.
    let mut c = cpu(&[0xBD01]);
    c.write_bytes(0x2000_1000, &[7, 0, 0, 0, 0x00, 0x02, 0x00, 0x08]);
    assert_eq!(step(&mut c), Outcome::Completed);
    assert_eq!((c.regs[0], c.regs[15], c.thumb), (7, 0x0800_0200, false));
    assert_eq!(c.helpers, [(Helper::ArmStateBranch, vec![0x0800_0200])]);
    // ldr pc, [r0] with an EXC_RETURN value: passed on unchanged.
    let mut c = cpu(&[0xF8D0, 0xF000]);
    c.regs[0] = RAM;
    c.write_bytes(RAM, &0xFFFF_FFBCu32.to_le_bytes());
    let t = crate::cpu::translate_at(&c, 1);
    let mut probe = c.clone();
    let exit = sim_ir::eval::eval(&t.block, &mut probe);
    assert_eq!(exit, Ok(sim_ir::eval::Exit::Indirect(0xFFFF_FFBC)));
    // ldm r0, {r1, pc} and mov pc, r1 / add pc, r0 (BranchWritePC clears bit 0 without interworking)
    let mut c = cpu(&[0xE890, 0x8002]);
    c.regs[0] = RAM;
    c.write_bytes(RAM, &[3, 0, 0, 0, 0x41, 0, 0, 0x08]);
    step(&mut c);
    assert_eq!((c.regs[1], c.regs[15]), (3, 0x0800_0040));
    for code in [0x468F, 0x4487] {
        let mut c = cpu(&[code]);
        (c.regs[0], c.regs[1]) = (0x11, 0x0800_0301);
        step(&mut c);
        assert!(c.regs[15] & 1 == 0 && c.thumb, "{code:x}");
    }
}

#[test]
fn exclusives() {
    // strex r0, r1, [r2] to a misaligned address fails without a fault and clears the monitor.
    let mut c = cpu(&[0xE842, 0x1000]);
    c.regs[2] = RAM + 2;
    c.excl = true;
    assert_eq!(step(&mut c), Outcome::Completed);
    assert_eq!((c.regs[0], c.excl), (1, false));
    // strexh r0, r1, [r2] aligned with the monitor set: stores.
    let mut c = cpu(&[0xE8C2, 0x1F50]);
    (c.regs[1], c.regs[2]) = (0xBEEF, RAM);
    c.excl = true;
    step(&mut c);
    assert_eq!((c.regs[0], c.byte(RAM), c.byte(RAM + 1)), (0, 0xEF, 0xBE));
    assert!(!c.excl, "STREX clears the monitor");
    // strex without the monitor: no store, status 1.
    let mut c = cpu(&[0xE842, 0x1000]);
    (c.regs[1], c.regs[2]) = (0xBEEF, RAM);
    step(&mut c);
    assert_eq!((c.regs[0], c.byte(RAM)), (1, 0));
    // ldrex r0, [r1] sets the monitor; clrex clears it.
    let mut c = cpu(&[0xE851, 0x0F00, 0xF3BF, 0x8F2F]);
    c.regs[1] = RAM;
    step(&mut c);
    assert!(c.excl);
    step(&mut c);
    assert!(!c.excl);
    // strex r0, r1, [sp, #4] and ldrex r0, [sp]: SP-based, aligned by construction.
    let mut c = cpu(&[0xE84D, 0x1001, 0xE85D, 0x0F00]);
    c.excl = true;
    let (_, t) = exec(&mut c, 2);
    assert_eq!((t.len, c.regs[0], c.helpers.len()), (8, 0, 0));
    assert!(c.excl);
}

#[test]
fn ppb_exclusives_bypass_the_monitor() {
    const PPB: u32 = 0xE000_ED00;
    // strex r0, r1, [r2] to the PPB with the monitor clear: status 0 and stores.
    let mut c = cpu(&[0xE842, 0x1000]);
    (c.regs[1], c.regs[2]) = (0xBEEF, PPB);
    step(&mut c);
    assert_eq!((c.regs[0], c.byte(PPB), c.byte(PPB + 1)), (0, 0xEF, 0xBE));
    assert!(!c.excl);
    // ... and with the monitor set it leaves the monitor alone.
    let mut c = cpu(&[0xE842, 0x1000]);
    (c.regs[1], c.regs[2]) = (7, 0xE00F_FFFC);
    c.excl = true;
    step(&mut c);
    assert_eq!((c.regs[0], c.excl), (0, true));
    // ldrex r0, [r1] on the PPB does not set the monitor, so a following strex to SRAM fails.
    let mut c = cpu(&[0xE851, 0x0F00, 0xE842, 0x3000]);
    (c.regs[1], c.regs[2], c.regs[3]) = (PPB, RAM, 5);
    step(&mut c);
    assert!(!c.excl);
    step(&mut c);
    assert_eq!((c.regs[0], c.byte(RAM)), (1, 0));
    // The first address past the PPB is ordinary memory.
    let mut c = cpu(&[0xE842, 0x1000]);
    (c.regs[1], c.regs[2]) = (7, 0xE010_0000);
    step(&mut c);
    assert_eq!((c.regs[0], c.byte(0xE010_0000)), (1, 0));
}

#[test]
fn table_branches() {
    // tbb [pc, r1]: the table follows the instruction.
    let mut c = cpu(&[0xE8DF, 0xF001, 0x0302]);
    c.regs[1] = 1;
    step(&mut c);
    assert_eq!((c.regs[15], c.helpers.len()), (PC + 4 + 6, 0));
    // tbh [r0, r1, lsl #1] with a misaligned table and UNALIGN_TRP.
    let mut c = cpu(&[0xE8D0, 0xF011]);
    (c.regs[0], c.unalign_trp) = (RAM + 1, true);
    assert_eq!(step(&mut c), Outcome::Exception(UNALIGNED));
}

#[test]
fn literal_dual_and_unprivileged_accesses() {
    // ldrd r0, r1, [pc, #8]
    let mut c = cpu(&[0xE9DF, 0x0102]);
    c.write_bytes(PC + 12, &[1, 0, 0, 0, 2, 0, 0, 0]);
    step(&mut c);
    assert_eq!((c.regs[0], c.regs[1], c.helpers.len()), (1, 2, 0));
    // ldrt r0, [r1, #4]; strt r0, [r1, #4]
    let mut c = cpu(&[0xF851, 0x0E04, 0xF841, 0x0E04]);
    c.regs[1] = RAM;
    exec(&mut c, 2);
    assert_eq!(c.kinds, [(AccessKind::Data, true); 2]);
    // ldr.w r0, [sp], #4 (post-indexed, aligned by construction); ldrb.w r0, [r1, #-4]!
    let mut c = cpu(&[0xF85D, 0x0B04, 0xF811, 0x0D04]);
    c.regs[1] = RAM + 8;
    exec(&mut c, 2);
    assert_eq!(
        (c.regs[13], c.regs[1], c.helpers.len()),
        (0x2000_1004, RAM + 4, 0)
    );
}

#[test]
fn division_by_zero_traps_only_with_div_0_trp() {
    // sdiv r0, r1, r2; udiv r0, r1, r2
    for code in [[0xFB91u16, 0xF0F2], [0xFBB1, 0xF0F2]] {
        let mut c = cpu(&code);
        c.regs[0] = 9;
        assert_eq!(step(&mut c), Outcome::Completed);
        assert_eq!(c.regs[0], 0);
        let mut c = cpu(&code);
        c.div_0_trp = true;
        assert_eq!(
            step(&mut c),
            Outcome::Exception(Trap::Usage(UsageFault::DivByZero))
        );
    }
}
