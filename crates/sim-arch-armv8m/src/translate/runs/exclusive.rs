//! Class B, synchronization and unprivileged accesses: STREX after an open, a cleared, a matching, and a mismatched
//! monitor; an unaligned STREX; LDRT and STRT on a fault; the memory hints as NOPs. The RAM's byte at offset i is
//! `i + 0x80`, so its word at 0x10 is `0x9392_9190`.

use sim::CoreState;
use sim::memory::Width;
use sim::{AccessKind, Fault, FaultKind};

use super::{
    B_SELF, CODE, ENTRY, RAM, core, fault_at, first_block, halted_in_hard_fault, read, took,
};

/// `LDREX r1, [r2]` [DDI0553 rB.z §C2.4.87 p.687], `STREX r0, r3, [r2]` and `STREX r0, r3, [r4]` [DDI0553 rB.z
/// §C2.4.230 p.924], `CLREX` [DDI0553 rB.z §C2.4.35 p.593].
const LDREX: [u16; 2] = [0xE852, 0x1F00];
const STREX: [u16; 2] = [0xE842, 0x3000];
const STREX_R4: [u16; 2] = [0xE844, 0x3000];
const CLREX: [u16; 2] = [0xF3BF, 0x8F2F];

/// r2's word and r4's.
const AT: u32 = RAM + 0x10;
const OTHER: u32 = RAM + 0x20;
const WORD_AT: u32 = 0x9392_9190;
const WORD_OTHER: u32 = 0xA3A2_A1A0;
const STORED: u32 = 0x1234_5678;

/// The run of `program` and `B .` from the monitor `monitor`: r0 the status, r1 the loaded word, the words at
/// `AT` and `OTHER`, the monitor, and the cycles.
fn exclusive(program: &[[u16; 2]], monitor: u32) -> [u64; 6] {
    let mut words: Vec<u16> = program.iter().flatten().copied().collect();
    words.push(B_SELF);
    let regs = [
        (access!(r[0]), 0xDEAD_BEEF),
        (access!(r[1]), 0xDEAD_BEEF),
        (access!(r[2]), AT),
        (access!(r[3]), STORED),
        (access!(r[4]), OTHER),
        (access!(exclusive), monitor),
    ];
    let mut core = core(&words, &regs);
    assert_eq!(first_block(&mut core), CoreState::Running, "{program:04x?}");
    let word = |addr| read(core.bus(), addr, Width::W32).expect("a word read at the address");
    [
        core.state().r[0].into(),
        core.state().r[1].into(),
        word(AT).into(),
        word(OTHER).into(),
        core.state().exclusive.into(),
        core.now().get(),
    ]
}

/// The M33's local monitor tags no address: its granule is the whole memory, so an STREX after an LDREX at another
/// address or of another size passes [100230 r1p0-08 §C.9 p.125]. A store passes (status 0) only with the monitor
/// exclusive, and every STREX opens it again; LDREX makes it exclusive, CLREX opens it [DDI0553 rB.z §E2.1.125
/// p.1976, §E2.1.126 p.1977]. The exclusive accesses' classes are this test's 50, CLREX's a barrier's 50; B 20 and
/// its refill 100.
#[test]
fn strex_stores_only_while_the_monitor_is_exclusive() {
    let d = u64::from(0xDEAD_BEEF_u32);
    let (at, other, stored) = (WORD_AT.into(), WORD_OTHER.into(), STORED.into());
    for (code, start, expected) in [
        // Open: status 1, nothing stored.
        (&[STREX][..], 0, [1, d, at, other, 0, 170]),
        // Exclusive from before the block: status 0, stored.
        (&[STREX], 1, [0, d, stored, other, 0, 170]),
        // LDREX alone: the word loaded, the monitor exclusive.
        (&[LDREX], 0, [d, at, at, other, 1, 170]),
        // Matching.
        (&[LDREX, STREX], 0, [0, at, stored, other, 0, 220]),
        // Cleared by CLREX.
        (&[LDREX, CLREX, STREX], 0, [1, at, at, other, 0, 270]),
        // A mismatched address.
        (&[LDREX, STREX_R4], 0, [0, at, at, stored, 0, 220]),
        // A second STREX after a passing one finds the monitor open.
        (&[LDREX, STREX, STREX_R4], 0, [1, at, stored, other, 0, 270]),
    ] {
        assert_eq!(exclusive(code, start), expected, "{code:04x?} from {start}");
    }
}

/// An STREX to an address that isn't a multiple of 4 faults UNALIGNED before the monitor is read, whatever it
/// holds [DDI0553 rB.z §E2.1.125 p.1976, lines 11-19]: the state as before it, nothing stored, nothing charged.
#[test]
fn an_unaligned_strex_faults_whatever_the_monitor_holds() {
    for monitor in [0, 1] {
        let at = RAM + 0x12;
        let regs = [
            (access!(r[0]), 0xDEAD_BEEF),
            (access!(r[2]), at),
            (access!(r[3]), STORED),
            (access!(exclusive), monitor),
        ];
        let mut core = core(&[STREX[0], STREX[1], B_SELF], &regs);
        let fault = Fault {
            kind: FaultKind::Unaligned,
            addr: at,
            access: AccessKind::Write,
        };
        assert_eq!(first_block(&mut core), halted_in_hard_fault());
        assert_eq!(took(&core), fault_at(CODE, fault));
        assert_eq!(core.state().r[0], 0xDEAD_BEEF);
        // The exception's entry clears the local monitor [DDI0553 rB.z §E2.1.122 p.1974 line 83].
        assert_eq!(core.state().exclusive, 0);
        let word = read(core.bus(), RAM + 0x10, Width::W32);
        assert_eq!((word, core.now().get()), (Ok(WORD_AT), ENTRY + 40));
    }
}

/// So does an STLEX, and an STREXH or STLEXH to an odd address: `STLEX r0, r3, [r2]`, `STREXH r0, r3, [r2]`, `STLEXH
/// r0, r3, [r2]` [DDI0553 rB.z §B7.6 p.228 RCWNS; §E2.1.125 p.1976, which §C2.4.218 p.898, §C2.4.232 p.928, and
/// §C2.4.220 p.902 call]. The oracles complete them, so no vector shows it.
#[test]
fn an_unaligned_stlex_strexh_or_stlexh_faults_whatever_the_monitor_holds() {
    for (insn, offset) in [
        ([0xE8C2, 0x3FE0], 0x12),
        ([0xE8C2, 0x3FE0], 0x11),
        ([0xE8C2, 0x3F50], 0x11),
        ([0xE8C2, 0x3FD0], 0x11),
    ] {
        for monitor in [0, 1] {
            let at = RAM + offset;
            let regs = [
                (access!(r[0]), 0xDEAD_BEEF),
                (access!(r[2]), at),
                (access!(r[3]), STORED),
                (access!(exclusive), monitor),
            ];
            let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
            let fault = Fault {
                kind: FaultKind::Unaligned,
                addr: at,
                access: AccessKind::Write,
            };
            let end = halted_in_hard_fault();
            assert_eq!(first_block(&mut core), end, "{insn:04x?} {monitor}");
            assert_eq!(took(&core), fault_at(CODE, fault), "{insn:04x?} {monitor}");
            assert_eq!(
                (core.state().r[0], core.state().exclusive),
                (0xDEAD_BEEF, 0)
            );
            let word = read(core.bus(), RAM + 0x10, Width::W32);
            assert_eq!((word, core.now().get()), (Ok(WORD_AT), ENTRY + 40));
        }
    }
}

/// An STREX at an unmapped, aligned address checks the monitor before any access (`ExclusiveMonitorsPass`
/// [DDI0553 rB.z §E2.1.125 p.1976], no MPU to validate the address; L21): with the monitor open it accesses nothing,
/// writes the status 1, and goes on (the exclusive store 50, B 20 and its refill 100); with it exclusive the store
/// faults, a write at the address, the state as before it (the monitor exclusive, r0 kept), nothing charged.
#[test]
fn an_strex_at_an_unmapped_address_tests_the_monitor_before_it_accesses() {
    let unmapped = RAM - 0x100;
    let regs = |monitor| {
        [
            (access!(r[0]), 0xDEAD_BEEF),
            (access!(r[2]), unmapped),
            (access!(r[3]), STORED),
            (access!(exclusive), monitor),
        ]
    };
    let mut core = core(&[STREX[0], STREX[1], B_SELF], &regs(0));
    assert_eq!(first_block(&mut core), CoreState::Running);
    assert_eq!((core.state().r[0], core.state().exclusive), (1, 0));
    assert_eq!((core.state().pc, core.now().get()), (CODE + 4, 170));
    let mut core = self::core(&[STREX[0], STREX[1], B_SELF], &regs(1));
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: unmapped,
        access: AccessKind::Write,
    };
    assert_eq!(first_block(&mut core), halted_in_hard_fault());
    assert_eq!(took(&core), fault_at(CODE, fault));
    assert_eq!(
        (core.state().r[0], core.state().exclusive),
        (0xDEAD_BEEF, 0)
    );
    assert_eq!(core.now().get(), ENTRY + 40);
}

/// `LDRT r0, [r1, #4]` [DDI0553 rB.z §C2.4.102 p.712] and `STRT r0, [r1, #4]` [DDI0553 rB.z §C2.4.236 p.936]
/// access as their privileged forms do: with no MPU, privilege changes no access but one of the core's own registers
/// [§B8.2 p.267]. Unprivileged Thread mode, they
/// load and store the word at r1 + 4 (load 6, store 8); at an unmapped address they fault, r0 and the memory as
/// before, nothing charged.
#[test]
fn ldrt_and_strt_access_as_ldr_and_str_and_fault_alike() {
    const LDRT: [u16; 2] = [0xF851, 0x0E04];
    const STRT: [u16; 2] = [0xF841, 0x0E04];
    let unprivileged = (access!(control), 1);
    let mut core = core(
        &[LDRT[0], LDRT[1], B_SELF],
        &[(access!(r[1]), RAM + 0xC), unprivileged],
    );
    assert_eq!(first_block(&mut core), CoreState::Running);
    assert_eq!((core.state().r[0], core.now().get()), (WORD_AT, 126));
    let mut core = self::core(
        &[STRT[0], STRT[1], B_SELF],
        &[
            (access!(r[0]), STORED),
            (access!(r[1]), RAM + 0xC),
            unprivileged,
        ],
    );
    assert_eq!(first_block(&mut core), CoreState::Running);
    let word = read(core.bus(), AT, Width::W32);
    assert_eq!((word, core.now().get()), (Ok(STORED), 128));
    for (insn, access) in [(LDRT, AccessKind::Read), (STRT, AccessKind::Write)] {
        let below = RAM - 0x100;
        let regs = [
            (access!(r[0]), 0xDEAD_BEEF),
            (access!(r[1]), below),
            unprivileged,
        ];
        let mut core = self::core(&[insn[0], insn[1], B_SELF], &regs);
        let fault = Fault {
            kind: FaultKind::Bus,
            addr: below + 4,
            access,
        };
        assert_eq!(first_block(&mut core), CoreState::Running);
        assert_eq!(took(&core), fault_at(CODE, fault));
        assert_eq!((core.state().r[0], core.now().get()), (0xDEAD_BEEF, ENTRY));
    }
}

/// The memory hints are NOPs of the hint class, 31, which access nothing, so an unmapped address doesn't fault:
/// `PLD [r1, #4]` [DDI0553 rB.z §C2.4.140 p.788], `PLD [r1, r2]` [DDI0553 rB.z §C2.4.141 p.790], `PLD [pc, #8]`
/// [DDI0553 rB.z §C2.4.139 p.787], `PLI [r1, #4]` [DDI0553 rB.z §C2.4.142 p.791], `PLI [r1, r2]` [DDI0553 rB.z
/// §C2.4.143 p.793], and the reserved hint of LDRSH's shape with Rt 15 [DDI0553 rB.z §C2.3.7.13 p.521].
#[test]
fn the_memory_hints_are_nops() {
    for insn in [
        [0xF891, 0xF004],
        [0xF811, 0xF002],
        [0xF89F, 0xF008],
        [0xF991, 0xF004],
        [0xF911, 0xF002],
        [0xF9B1, 0xF004],
    ] {
        let regs = [
            (access!(r[0]), 7),
            (access!(r[1]), RAM - 0x100),
            (access!(r[2]), 4),
        ];
        let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
        assert_eq!(first_block(&mut core), CoreState::Running, "{insn:04x?}");
        assert_eq!(core.state().r[0], 7, "{insn:04x?}");
        assert_eq!((core.state().pc, core.now().get()), (CODE + 4, 151));
    }
}
