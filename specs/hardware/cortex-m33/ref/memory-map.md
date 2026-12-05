# The default memory map and the faults of an instruction fetch

Paraphrased per `.claude/skills/distill-reference/SKILL.md`; register bit positions are cited from DDI0553 Part D1
(the STM32U585 SVD has no core peripherals, README "Conventions").

## 1. The regions of the system address map
- The 4 GB address space is cut into fixed regions, each with a memory type and an execute-never (XN) attribute
  [DDI0553 rB.z §B8.1 p.265 RFQSD]:
  - 0x0000_0000-0x1FFF_FFFF Code: Normal memory, executable [DDI0553 rB.z §B8.1 p.265 RFQSD].
  - 0x2000_0000-0x3FFF_FFFF SRAM: Normal memory, executable [DDI0553 rB.z §B8.1 p.265 RFQSD].
  - 0x4000_0000-0x5FFF_FFFF Peripheral: Device memory, XN [DDI0553 rB.z §B8.1 p.265 RFQSD].
  - 0x6000_0000-0x9FFF_FFFF two RAM regions: Normal memory, executable [DDI0553 rB.z §B8.1 p.265 RFQSD].
  - 0xA000_0000-0xDFFF_FFFF two Device regions (shared, and private to the PE): Device memory, XN
    [DDI0553 rB.z §B8.1 p.265 RFQSD].
  - 0xE000_0000-0xE00F_FFFF System, the PPB; 0xE010_0000-0xFFFF_FFFF System, Vendor_SYS: both Device memory, XN
    [DDI0553 rB.z §B8.1 p.265 RFQSD].
- `DefaultPermissions` gives the same XN split by address bits 31:29: XN for 0b010, 0b101, 0b110, 0b111; not XN for
  0b000, 0b001, 0b011, 0b100 [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29].
- A PPB access always uses the default map, and a fetch from the PPB gives IACCVIOL [DDI0553 rB.z §B10.1 p.282]
  (system-registers.md §5).

## 2. The faults of an instruction fetch
- The permission check of a fetch faults where the region is XN (`perms.xn` 1 and the access an IFETCH), before any
  memory access; on a PE with the Main Extension it sets MMFSR.IACCVIOL and raises a MemManage fault
  [DDI0553 rB.z §E2.1.48 p.1942 lines 8-9, 19-26].
- `MemI` reads the memory only where that check gave no fault; an error of the read itself sets BFSR.IBUSERR and
  raises a BusFault [DDI0553 rB.z §E2.1.296 p.2044 lines 9-18].
- The fault table of the Main Extension: exception 4, MemManage, on an instruction fetch: MMFSR.IACCVIOL; exception 5,
  BusFault, on an instruction fetch, precise: BFSR.IBUSERR [DDI0553 rB.z §B3.12 p.90 IKJPM].
- IACCVIOL is recorded only if the faulted instruction is executed [DDI0553 rB.z §D1.2.167 p.1742]; IBUSERR only if
  the instruction is issued for execution [DDI0553 rB.z §D1.2.7 p.1469].
- In CFSR, MMFSR is bits [7:0] and BFSR bits [15:8] [DDI0553 rB.z §D1.2.11 p.1477]; IACCVIOL is MMFSR bit 0
  [DDI0553 rB.z §D1.2.167 p.1741], IBUSERR BFSR bit 0 [DDI0553 rB.z §D1.2.7 p.1469]: CFSR bit 0 and bit 8.
- A disabled configurable-priority fault, at an execution priority below HardFault, escalates to HardFault
  [DDI0553 rB.z §B3.31 p.143 RTKCW]; the escalated fault keeps the original's return address behavior and sets
  HFSR.FORCED [DDI0553 rB.z §B3.31 p.143 RDQRR].
- UNCLEAR: whether the escalated fault still sets MMFSR.IACCVIOL or BFSR.IBUSERR. `CheckPermission` and `MemI` set
  the bit before the exception is created [DDI0553 rB.z §E2.1.48 p.1942 line 26] [§E2.1.296 p.2044 line 15], which
  reads as yes; no rule found that states it for an escalated fault.
