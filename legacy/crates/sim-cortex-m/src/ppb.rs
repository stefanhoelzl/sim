//! The core's register window: the processor-internal part of the Private Peripheral Bus, `0xE000_0000` to
//! `0xE000_EFFF` (ITM, DWT, FPB and the SCS: ICB, `SysTick`, NVIC, SCB, MPU, DCB, STIR, FP), one register list
//! `ppb_regs!` with offsets from `CortexM::BASE` (specs/architecture/core-model.md "Concepts"). The core registers have
//! no SVD entry (crates/sim-cortex-m/spec/ref/system-registers.md §0): the list is hand-written data with citations,
//! in the form `#[model]` takes (`sim_regs_macro::__model!`).
//!
//! Counts the configuration decides (interrupts, MPU regions, FPB comparators) are data: the list holds the
//! registers of the largest configuration of the architecture, and the core's methods make the ones beyond the
//! configured count RAZ/WI. Unmodeled parts (ITM, the DWT comparators and profiling counters, the PIDR/CIDR
//! identification registers, ACTLR) follow the unmapped policy (RAZ/WI with a trace warning); the ROM table at
//! `0xE00F_F000` is outside the window. The core checks every access (`check`). Byte and halfword accesses act on
//! their lanes without a warning (architected for SHPR, `NVIC_IPR` and CFSR, UNPREDICTABLE elsewhere,
//! system-registers.md §1).
//!
//! A field marked `survives(Warm)` keeps its value over a Warm reset, as debug.md §7 lists them: `DEMCR.TRCENA` and
//! the vector catch enables, `DFSR`, `FP_CTRL.ENABLE`, and the comparators `FP_COMPn`.

/// The register list of the core's window, for `#[model(regs = ppb_regs)]`: offsets from `CortexM::BASE`
/// [DDI0553 rB.z §D1.1 p.1443].
macro_rules! ppb_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            // The processor-internal part of the PPB; the external PPB starts at 0xE000_F000
            // [DDI0553 rB.z §B13.1.2 RRRLF p.301].
            window 0xF000;
            /// `DWT_CTRL`: NUMCOMP (the configured count), CYCCNTENA; NOTRCPKT, NOEXTTRIG, NOCYCCNT and NOPRFCNT
            /// read 0 [DDI0553 rB.z §D1.2.58 p.1565] (u585-core-config.md §8).
            DWT_CTRL @ 0x1000 reset 0x0 {
                CYCCNTENA @ 0 rw;
                NUMCOMP @ 28:4 ro;
            }
            /// `DWT_CYCCNT` [DDI0553 rB.z §D1.2.59 p.1566].
            DWT_CYCCNT @ 0x1004 reset 0x0 { CYCCNT @ 0:32 rw; }

            /// `FP_CTRL`: REV = 1, `NUM_CODE` (the configured count), `NUM_LIT` = 0, KEY (reads 0; a write without it
            /// is ignored), ENABLE [DDI0553 rB.z §D1.2.109 p.1654-1655] [100230 r1p0-08 §13.2 Table 13-1 p.82].
            FP_CTRL @ 0x2000 reset 0x1000_0000 {
                ENABLE @ 0 rw survives(Warm);
                KEY @ 1 wo;
                NUM_CODE_LO @ 4:4 ro;
                NUM_LIT @ 8:4 ro;
                NUM_CODE_HI @ 12:3 ro;
                REV @ 28:4 ro;
            }
            /// `FP_REMAP`: no remapping in Armv8-M, RAZ/WI [DDI0553 rB.z §D1.2.122 p.1670] [100230 r1p0-08 §13.1
            /// p.82].
            FP_REMAP @ 0x2004 reset 0x0 {
                REMAP @ 5:24 ro;
                RMPSPT @ 29 ro;
            }
            /// `FP_COMP0-7`: BPADDR, BE; reset 0 (UNCLEAR: TRM UNKNOWN vs RM0456 0, u585-core-config.md §8)
            /// [DDI0553 rB.z §D1.2.108 p.1653]; comparators beyond the configured count are RAZ/WI
            /// [100230 r1p0-08 §13.3 p.83].
            FP_COMP[8] @ 0x2008 reset 0x0 survives(Warm) {
                BE @ 0 rw;
                BPADDR @ 1:31 rw;
            }
            /// `FP_DEVARCH` [DDI0553 rB.z §D1.2.110 p.1656-1657] [100230 r1p0-08 §13.2 p.83].
            FP_DEVARCH @ 0x2FBC reset 0x4770_1A03 {
                ARCHPART @ 0:12 ro;
                ARCHVER @ 12:4 ro;
                REVISION @ 16:4 ro;
                PRESENT @ 20 ro;
                ARCHITECT @ 21:11 ro;
            }
            /// `FP_DEVTYPE` [DDI0553 rB.z §D1.2.111 p.1658].
            FP_DEVTYPE @ 0x2FCC reset 0x0 {
                MAJOR @ 0:4 ro;
                SUB @ 4:4 ro;
            }

            /// `ICTR.INTLINESNUM`: the configured number of 32-line groups minus one
            /// [DDI0553 rB.z §D1.2.127 p.1681].
            ICTR @ 0xE004 reset 0x0 { INTLINESNUM @ 0:4 ro; }

            /// `SYST_CSR`: ENABLE, TICKINT, CLKSOURCE, COUNTFLAG (read-only) [DDI0553 rB.z §D1.2.241 p.1855].
            SYST_CSR @ 0xE010 reset 0x0 {
                ENABLE @ 0 rw;
                TICKINT @ 1 rw;
                CLKSOURCE @ 2 rw;
                COUNTFLAG @ 16 ro;
            }
            /// `SYST_RVR.RELOAD` [DDI0553 rB.z §D1.2.243 p.1859].
            SYST_RVR @ 0xE014 reset 0x0 { RELOAD @ 0:24 rw; }
            /// `SYST_CVR.CURRENT` [DDI0553 rB.z §D1.2.242 p.1858].
            SYST_CVR @ 0xE018 reset 0x0 { CURRENT @ 0:24 rw; }
            /// `SYST_CALIB`, read-only, the configured value [DDI0553 rB.z §D1.2.240 p.1852-1853].
            SYST_CALIB @ 0xE01C reset 0x0 {
                TENMS @ 0:24 ro;
                SKEW @ 30 ro;
                NOREF @ 31 ro;
            }

            /// `NVIC_ISER0-15`: one enable bit per interrupt, the architectural maximum of 496 interrupts
            /// [DDI0553 rB.z §B3.9 p.81] [DDI0553 rB.z §D1.2.186 p.1770]; bits of absent interrupts are RES0.
            ISER[16] @ 0xE100 reset 0x0 { SETENA @ 0:32 rw; }
            /// `NVIC_ICER0-15` [DDI0553 rB.z §D1.2.183 p.1767].
            ICER[16] @ 0xE180 reset 0x0 { CLRENA @ 0:32 rw; }
            /// `NVIC_ISPR0-15` [DDI0553 rB.z §D1.2.187 p.1771].
            ISPR[16] @ 0xE200 reset 0x0 { SETPEND @ 0:32 rw; }
            /// `NVIC_ICPR0-15` [DDI0553 rB.z §D1.2.184 p.1768].
            ICPR[16] @ 0xE280 reset 0x0 { CLRPEND @ 0:32 rw; }
            /// `NVIC_IABR0-15`, read-only [DDI0553 rB.z §D1.2.182 p.1766].
            IABR[16] @ 0xE300 reset 0x0 { ACTIVE @ 0:32 ro; }
            /// `NVIC_IPR0-123`: four priority bytes [DDI0553 rB.z §D1.2.185 p.1769].
            IPR[124] @ 0xE400 reset 0x0 { PRI[4] @ 0:8 rw; }

            /// `CPUID`, read-only, the configured value [DDI0553 rB.z §D1.2.16 p.1488].
            CPUID @ 0xED00 reset 0x0 {
                REVISION @ 0:4 ro;
                PARTNO @ 4:12 ro;
                ARCHITECTURE @ 16:4 ro;
                VARIANT @ 20:4 ro;
                IMPLEMENTER @ 24:8 ro;
            }
            /// `ICSR`: the value is a view; writes act through the SET/CLR bits [DDI0553 rB.z §D1.2.126
            /// p.1675-1679].
            ICSR @ 0xED04 reset 0x0 {
                VECTACTIVE @ 0:9 ro;
                RETTOBASE @ 11 ro;
                VECTPENDING @ 12:9 ro;
                ISRPENDING @ 22 ro;
                ISRPREEMPT @ 23 ro;
                PENDSTCLR @ 25 rw;
                PENDSTSET @ 26 rw;
                PENDSVCLR @ 27 rw;
                PENDSVSET @ 28 rw;
                PENDNMICLR @ 30 rw;
                PENDNMISET @ 31 rw;
            }
            /// `VTOR.TBLOFF` [DDI0553 rB.z §D1.2.272 p.1902]; its reset value is the configured boot address, which
            /// the core's reset method gives (`vtor_reset`).
            VTOR @ 0xED08 reset 0x0 { TBLOFF @ 7:25 rw; }
            /// `AIRCR` [DDI0553 rB.z §D1.2.3 p.1458-1462]: the value is a view, writes act with VECTKEY.
            AIRCR @ 0xED0C reset 0x0 {
                VECTCLRACTIVE @ 1 rw;
                SYSRESETREQ @ 2 rw;
                SYSRESETREQS @ 3 rw;
                PRIGROUP @ 8:3 rw;
                BFHFNMINS @ 13 rw;
                PRIS @ 14 rw;
                ENDIANNESS @ 15 rw;
                VECTKEY @ 16:16 rw;
            }
            /// `SCR`: SLEEPONEXIT, SLEEPDEEP, SEVONPEND [DDI0553 rB.z §D1.2.230 p.1830-1831].
            SCR @ 0xED10 reset 0x0 {
                SLEEPONEXIT @ 1 rw;
                SLEEPDEEP @ 2 rw;
                SEVONPEND @ 4 rw;
            }
            /// `CCR`: bits 0 and 9 RES1; USERSETMPEND, `UNALIGN_TRP`, `DIV_0_TRP`, BFHFNMIGN, STKOFHFNMIGN; reset
            /// 0x201 [DDI0553 rB.z §D1.2.9 p.1472-1474] [100230 r1p0-08 §3.1 p.30].
            CCR @ 0xED14 reset 0x201 {
                RES1_0 @ 0 ro;
                USERSETMPEND @ 1 rw;
                UNALIGN_TRP @ 3 rw;
                DIV_0_TRP @ 4 rw;
                BFHFNMIGN @ 8 rw;
                RES1_9 @ 9 ro;
                STKOFHFNMIGN @ 10 rw;
            }
            /// `SHPR1-3`: four priority bytes [DDI0553 rB.z §D1.2.234 p.1844] [DDI0553 rB.z §D1.2.235 p.1846]
            /// [DDI0553 rB.z §D1.2.236 p.1847].
            SHPR[3] @ 0xED18 reset 0x0 { PRI[4] @ 0:8 rw; }
            /// `SHCSR` [DDI0553 rB.z §D1.2.233 p.1836-1842].
            SHCSR @ 0xED24 reset 0x0 {
                MEMFAULTACT @ 0 rw;
                BUSFAULTACT @ 1 rw;
                HARDFAULTACT @ 2 rw;
                USGFAULTACT @ 3 rw;
                NMIACT @ 5 rw;
                SVCALLACT @ 7 rw;
                MONITORACT @ 8 rw;
                PENDSVACT @ 10 rw;
                SYSTICKACT @ 11 rw;
                USGFAULTPENDED @ 12 rw;
                MEMFAULTPENDED @ 13 rw;
                BUSFAULTPENDED @ 14 rw;
                SVCALLPENDED @ 15 rw;
                MEMFAULTENA @ 16 rw;
                BUSFAULTENA @ 17 rw;
                USGFAULTENA @ 18 rw;
                HARDFAULTPENDED @ 21 rw;
            }
            /// `CFSR` (MMFSR, BFSR, UFSR), write-1-to-clear; the core sets the bits [DDI0553 rB.z §D1.2.11 p.1477]
            /// [DDI0553 rB.z §D1.2.167 p.1740-1741] [DDI0553 rB.z §D1.2.7 p.1467-1469]
            /// [DDI0553 rB.z §D1.2.270 p.1897-1899].
            CFSR @ 0xED28 reset 0x0 {
                IACCVIOL @ 0 rw + w1c;
                DACCVIOL @ 1 rw + w1c;
                MUNSTKERR @ 3 rw + w1c;
                MSTKERR @ 4 rw + w1c;
                MLSPERR @ 5 rw + w1c;
                MMARVALID @ 7 rw + w1c;
                IBUSERR @ 8 rw + w1c;
                PRECISERR @ 9 rw + w1c;
                IMPRECISERR @ 10 rw + w1c;
                UNSTKERR @ 11 rw + w1c;
                STKERR @ 12 rw + w1c;
                LSPERR @ 13 rw + w1c;
                BFARVALID @ 15 rw + w1c;
                UNDEFINSTR @ 16 rw + w1c;
                INVSTATE @ 17 rw + w1c;
                INVPC @ 18 rw + w1c;
                NOCP @ 19 rw + w1c;
                STKOF @ 20 rw + w1c;
                UNALIGNED @ 24 rw + w1c;
                DIVBYZERO @ 25 rw + w1c;
            }
            /// `HFSR`, write-1-to-clear [DDI0553 rB.z §D1.2.123 p.1671-1672].
            HFSR @ 0xED2C reset 0x0 {
                VECTTBL @ 1 rw + w1c;
                FORCED @ 30 rw + w1c;
                DEBUGEVT @ 31 rw + w1c;
            }
            /// `DFSR`, write-1-to-clear, Cold reset only [DDI0553 rB.z §D1.2.38 p.1529-1530].
            DFSR @ 0xED30 reset 0x0 survives(Warm) {
                HALTED @ 0 rw + w1c;
                BKPT @ 1 rw + w1c;
                DWTTRAP @ 2 rw + w1c;
                VCATCH @ 3 rw + w1c;
                EXTERNAL @ 4 rw + w1c;
            }
            /// `MMFAR` [DDI0553 rB.z §D1.2.166 p.1739].
            MMFAR @ 0xED34 reset 0x0 { ADDRESS @ 0:32 rw; }
            /// `BFAR` [DDI0553 rB.z §D1.2.6 p.1466].
            BFAR @ 0xED38 reset 0x0 { ADDRESS @ 0:32 rw; }
            /// `AFSR`: IMPLEMENTATION DEFINED, M33 reset 0 and no bit [DDI0553 rB.z §D1.2.2 p.1457]
            /// [100230 r1p0-08 §3.1 p.31].
            AFSR @ 0xED3C reset 0x0 {}
            /// `ID_PFR0` [100230 r1p0-08 §3.1 p.31] (crates/sim-cortex-m/spec/ref/u585-core-config.md §6).
            ID_PFR0 @ 0xED40 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_PFR1` without the Security Extension [100230 r1p0-08 §3.1 p.31] (u585-core-config.md §6).
            ID_PFR1 @ 0xED44 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_DFR0`, full debug [100230 r1p0-08 §3.2 p.34] (u585-core-config.md §6).
            ID_DFR0 @ 0xED48 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_AFR0`: UNCLEAR, depends on CDE; the documented assumption 0 [100230 r1p0-08 §3.6 p.42]
            /// (u585-core-config.md §6).
            ID_AFR0 @ 0xED4C reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_MMFR0` [100230 r1p0-08 §3.1 p.32].
            ID_MMFR0 @ 0xED50 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_MMFR1` [100230 r1p0-08 §3.1 p.32].
            ID_MMFR1 @ 0xED54 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_MMFR2` [100230 r1p0-08 §3.1 p.32].
            ID_MMFR2 @ 0xED58 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_MMFR3` [100230 r1p0-08 §3.1 p.32].
            ID_MMFR3 @ 0xED5C reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR0` without the external coprocessor interface: UNCLEAR, the documented choice
            /// [100230 r1p0-08 §3.1 p.32] (u585-core-config.md §6).
            ID_ISAR0 @ 0xED60 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR1`, DSP present [100230 r1p0-08 §3.1 p.32].
            ID_ISAR1 @ 0xED64 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR2` [100230 r1p0-08 §3.1 p.32] [100230 r1p0-08 §3.2 p.38].
            ID_ISAR2 @ 0xED68 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR3` [100230 r1p0-08 §3.1 p.32] [100230 r1p0-08 §3.2 p.38].
            ID_ISAR3 @ 0xED6C reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR4` [100230 r1p0-08 §3.1 p.32].
            ID_ISAR4 @ 0xED70 reset 0x0 { VALUE @ 0:32 ro; }
            /// `ID_ISAR5` [100230 r1p0-08 §3.1 p.32].
            ID_ISAR5 @ 0xED74 reset 0x0 { VALUE @ 0:32 ro; }
            /// `CPACR.CP10/CP11`, M33 reset 0 [DDI0553 rB.z §D1.2.14 p.1483] [100230 r1p0-08 §3.1 p.33].
            CPACR @ 0xED88 reset 0x0 {
                CP10 @ 20:2 rw;
                CP11 @ 22:2 rw;
            }
            /// `NSACR` reads 0x00000CFF without the Security Extension [DDI0553 rB.z §D1.2.181 p.1764].
            NSACR @ 0xED8C reset 0xCFF {
                CP[8] @ 0 ro;
                CP10 @ 10 ro;
                CP11 @ 11 ro;
            }

            /// `MPU_TYPE`: DREGION (the configured count), SEPARATE = 0 [DDI0553 rB.z §D1.2.176 p.1756]
            /// [PM0264 r8 §4.5.10 Table 98 p.214].
            MPU_TYPE @ 0xED90 reset 0x0 {
                SEPARATE @ 0 ro;
                DREGION @ 8:8 ro;
            }
            /// `MPU_CTRL`: ENABLE, HFNMIENA, PRIVDEFENA, reset 0 [DDI0553 rB.z §D1.2.168 p.1743-1744]
            /// [PM0264 r8 §4.5.9 Table 97 p.213].
            MPU_CTRL @ 0xED94 reset 0x0 {
                ENABLE @ 0 rw;
                HFNMIENA @ 1 rw;
                PRIVDEFENA @ 2 rw;
            }
            /// `MPU_RNR.REGION`, reset UNKNOWN: 0 [DDI0553 rB.z §D1.2.175 p.1755]; it selects the region
            /// `MPU_RBAR`/`MPU_RLAR` show.
            MPU_RNR @ 0xED98 reset 0x0 { REGION @ 0:8 rw; }
            /// `MPU_RBAR` and its aliases `MPU_RBAR_A1-3` [DDI0553 rB.z §D1.2.171 p.1747-1748]
            /// [DDI0553 rB.z §D1.2.172 p.1749].
            MPU_RBAR[4] @ 0xED9C stride 8 reset 0x0 {
                XN @ 0 rw;
                AP @ 1:2 rw;
                SH @ 3:2 rw;
                BASE @ 5:27 rw;
            }
            /// `MPU_RLAR` and its aliases `MPU_RLAR_A1-3`: PXN [4] is RES0 before Armv8.1-M
            /// [DDI0553 rB.z §D1.2.173 p.1751-1752] [DDI0553 rB.z §D1.2.174 p.1753].
            MPU_RLAR[4] @ 0xEDA0 stride 8 reset 0x0 {
                EN @ 0 rw;
                ATTRINDX @ 1:3 rw;
                LIMIT @ 5:27 rw;
            }
            /// `MPU_MAIR0`, reset UNKNOWN: 0 [DDI0553 rB.z §D1.2.169 p.1745].
            MPU_MAIR0 @ 0xEDC0 reset 0x0 { ATTR[4] @ 0:8 rw; }
            /// `MPU_MAIR1`, reset UNKNOWN: 0 [DDI0553 rB.z §D1.2.170 p.1746].
            MPU_MAIR1 @ 0xEDC4 reset 0x0 { ATTR[4] @ 0:8 rw; }

            /// `DHCSR`: status on read, `DBGKEY` [31:16] and control on write; the value is a view
            /// [DDI0553 rB.z §D1.2.39 p.1531-1537].
            DHCSR @ 0xEDF0 reset 0x0 {
                C_DEBUGEN @ 0 rw;
                C_HALT @ 1 rw;
                C_STEP @ 2 rw;
                C_MASKINTS @ 3 rw;
                S_REGRDY @ 16 ro;
                S_HALT @ 17 ro;
                S_SLEEP @ 18 ro;
                S_LOCKUP @ 19 ro;
                S_RETIRE_ST @ 24 ro;
                S_RESET_ST @ 25 ro;
                S_RESTART_ST @ 26 ro;
            }
            /// `DCRSR`: REGSEL, `REGWnR`, write-only [DDI0553 rB.z §D1.2.34 p.1513].
            DCRSR @ 0xEDF4 reset 0x0 {
                REGSEL @ 0:8 wo;
                REGWNR @ 16 wo;
            }
            /// `DCRDR`: the transfer buffer, also a message buffer between debugger and software
            /// [DDI0553 rB.z §D1.2.33 p.1512].
            DCRDR @ 0xEDF8 reset 0x0 { DBGTMP @ 0:32 rw; }
            /// `DEMCR`: TRCENA, `MON_REQ`, `MON_STEP`, `MON_PEND` (the `DebugMonitor`'s pending bit, a view),
            /// `MON_EN`, the vector catch enables (no `VC_SFERR` without the Security Extension)
            /// [DDI0553 rB.z §D1.2.37 p.1522-1528].
            DEMCR @ 0xEDFC reset 0x0 {
                VC_CORERESET @ 0 rw survives(Warm);
                VC_MMERR @ 4 rw survives(Warm);
                VC_NOCPERR @ 5 rw survives(Warm);
                VC_CHKERR @ 6 rw survives(Warm);
                VC_STATERR @ 7 rw survives(Warm);
                VC_BUSERR @ 8 rw survives(Warm);
                VC_INTERR @ 9 rw survives(Warm);
                VC_HARDERR @ 10 rw survives(Warm);
                MON_EN @ 16 rw;
                MON_PEND @ 17 rw;
                MON_STEP @ 18 rw;
                MON_REQ @ 19 rw;
                TRCENA @ 24 rw survives(Warm);
            }
            /// `DAUTHCTRL`: reads 0 and ignores writes without the Security Extension (debug.md §1.4)
            /// [DDI0553 rB.z §D1.2.20 p.1495-1497].
            DAUTHCTRL @ 0xEE04 reset 0x0 {
                SPIDENSEL @ 0 ro;
                INTSPIDEN @ 1 ro;
                SPNIDENSEL @ 2 ro;
                INTSPNIDEN @ 3 ro;
            }
            /// `DSCSR`: RES0 without the Security Extension [DDI0553 rB.z §D1.2.51 p.1551].
            DSCSR @ 0xEE08 reset 0x0 {
                SBRSELEN @ 0 ro;
                SBRSEL @ 1 ro;
                CDS @ 16 ro;
                CDSKEY @ 17 ro;
            }

            /// `STIR.INTID`, write-only [DDI0553 rB.z §D1.2.239 p.1851].
            STIR @ 0xEF00 reset 0x0 { INTID @ 0:9 wo; }

            /// `FPCCR` without the Security Extension bits, reset ASPEN, LSPEN [DDI0553 rB.z §D1.2.100
            /// p.1633-1638] [100230 r1p0-08 §6.3.1 p.52] (system-registers.md §6); without an FPU the core's reset
            /// method gives 0 (`fpccr_reset`).
            FPCCR @ 0xEF34 reset 0xC000_0000 {
                LSPACT @ 0 rw;
                USER @ 1 rw;
                THREAD @ 3 rw;
                HFRDY @ 4 rw;
                MMRDY @ 5 rw;
                BFRDY @ 6 rw;
                MONRDY @ 8 rw;
                SPLIMVIOL @ 9 rw;
                UFRDY @ 10 rw;
                CLRONRET @ 28 rw;
                LSPEN @ 30 rw;
                ASPEN @ 31 rw;
            }
            /// `FPCAR.ADDRESS` [DDI0553 rB.z §D1.2.99 p.1632].
            FPCAR @ 0xEF38 reset 0x0 { ADDRESS @ 3:29 rw; }
            /// `FPDSCR`: AHP, DN, FZ, `RMode` [DDI0553 rB.z §D1.2.102 p.1641].
            FPDSCR @ 0xEF3C reset 0x0 {
                RMODE @ 22:2 rw;
                FZ @ 24 rw;
                DN @ 25 rw;
                AHP @ 26 rw;
            }
            /// `MVFR0`, FPU present [100230 r1p0-08 §3.2 p.36] (u585-core-config.md §6).
            MVFR0 @ 0xEF40 reset 0x0 { VALUE @ 0:32 ro; }
            /// `MVFR1` [100230 r1p0-08 §3.2 p.36].
            MVFR1 @ 0xEF44 reset 0x0 { VALUE @ 0:32 ro; }
            /// `MVFR2` [100230 r1p0-08 §3.2 p.36].
            MVFR2 @ 0xEF48 reset 0x0 { VALUE @ 0:32 ro; }
        } }
    };
}
