# Hardware and firmware facts

Status: reference data of the planned design `A-reactive-state`; leaves with it
Item: `A-reactive-state`
Crates: `sim-board-stm32u585`, `sim-periph-stm32`, `sim-cortex-m`
Read first: [reactive state](README.md)

The cross-cutting facts about the STM32U585 that the design of reactive state and the memory access path rests
on: the masters and their master ports, the bus matrix, the memory access middleware on each path, the error
responses, the latencies and busy targets, and the catalog of firmware access patterns A to K with their cost.
The facts come from an analysis of the vendor documents and of open-source firmware; this file keeps them in a
cleaned form (paraphrased, final values, cited by document, revision, and section or page) while the phases are
built. It is input with a lifecycle: when a model spec or the machine description of `sim-board-stm32u585` states a
fact, the fact lives there and its line here goes; the whole file leaves with the planned design when its last
phase ships. Per-peripheral data is not here. A fact the documents do not settle is marked UNCLEAR and collected
in [open questions](#open-questions).

Analysis sources named as "analysis: `<file>`" are files of the analysis run under `target/periph-tree/`
(`access/*.json` per topic, `dma-patterns/*.json`, `sites/*.json`) and its pattern summary `patterns.md`; they are
not kept in the repository. Document short names: RM0456 r7 (reference manual), PM0264 r8 (Cortex-M33 programming
manual), TRM 100230 (Arm Cortex-M33 technical reference manual, issue 08), DS13086 r10 (datasheet), ES0499 r12
(errata).

## Masters and master ports

A master port is the place where a master's accesses enter the interconnect. The STM32U585 has these; the
Cortex-M33's own paths are split by address before the bus matrix.

| Master port | Reaches | Attributes it carries | Cite |
|---|---|---|---|
| Cortex-M33 C-AHB, fast (ICACHE master1, 128 bit) | FLASH through a private refill path outside the matrix; SRAM1-3 through the matrix in the code aliases | security from IDAU/SAU, privilege, MPU memory attributes, exclusive | RM0456 r7 Table 1 p.129, Figure 1 p.131, §2.1.1 p.131 |
| Cortex-M33 C-AHB, slow (ICACHE master2, 32 bit) | OCTOSPI1, OCTOSPI2, FSMC through ICACHE remap regions with `MSTSEL` = 1 | as above; address from the remap | RM0456 r7 §2.1.2 p.131, §8.4.9 p.374 |
| Cortex-M33 S-AHB (three matrix ports S1, S2, S3) | S1: SRAM1; S3: SRAM3; S2: SRAM2, AHB1 with APB1, APB2, and BKPSRAM, AHB2, SRD (SRAM4, AHB3, APB3); never FLASH | security, privilege, Device type for the peripheral region | RM0456 r7 Table 1 p.129, Figure 1 p.131, §2.1.3 p.132; PM0264 r8 §2.3.5 Table 18 p.23 |
| Cortex-M33 S-AHB through DCACHE1 (fourth S port) | OCTOSPI1, OCTOSPI2, FSMC in 0x6000_0000-0xAFFF_FFFF | security, privilege, MPU cache attributes | RM0456 r7 §2.1.4 p.132, §9.3 p.383 |
| Cortex-M33 PPB | SCS, DWT, ITM, ETM, and the other debug components; never on the bus matrix | core-internal | PM0264 r8 §2.3.1 p.21; RM0456 r7 §75.2.1 p.3499 |
| Debugger (SWJ-DP, AHB-AP, core D-AHB) | the memory map as the core sees it: C-AHB below 0x2000_0000, S-AHB above, the PPB inside the core; no matrix port of its own | security from AP_CSWR PROT, downgraded to nonsecure without secure debug (DHCSR.S_SDE); privilege from AP_CSWR; memory attributes from the AP, never from the MPU | RM0456 r7 §75.4.1 p.3514-3517; TRM 100230 §9.2 p.69-70 |
| GPDMA1 port 0 | every matrix slave: FLASH, SRAM1-3, AHB1 (APB1, APB2, BKPSRAM), AHB2, SRD (SRAM4, AHB3, APB3), OCTOSPI1/2, FSMC | per channel and side: SECCFGR, SSEC/DSEC, PRIVCFGR; port per side by `SAP`, `DAP`, `LAP` | RM0456 r7 Figure 1 p.131, §2.1.5 p.132, §3.5.5 p.162-163 |
| GPDMA1 port 1 | the same slaves as port 0 | as port 0 | RM0456 r7 Figure 1 p.131, §2.1.5 p.132 |
| LPDMA1 | only SRD: SRAM4 and AHB3 with APB3 | per channel: LPDMA_SECCFGR, PRIVCFGR | RM0456 r7 §2.1.13 p.133, Figure 2 p.134, §18.2 p.765 |
| DMA2D | FLASH, SRAM1-3, OCTOSPI1/2, FSMC; no peripherals, BKPSRAM, or SRAM4 | securable master per TZSC DMA2DSEC, DMA2DPRIV (UNCLEAR) | RM0456 r7 Figure 1 p.131, §19.3.13 p.837, §5.6.2 p.212 |
| SDMMC1 IDMA, SDMMC2 IDMA | FLASH, SRAM1-3, OCTOSPI1/2, FSMC; no peripherals, BKPSRAM, or SRAM4 | securable master per TZSC SECCFGR2, PRIVCFGR2 | RM0456 r7 §2.1.10 p.133, §3.5.4 p.158, §31.5.6 p.1209-1211 |
| ICACHE refill (master1, master2) | as the C-AHB port it serves | attributes of the missing request; WRAP burst of one 16-byte line, critical word first; remapped regions WRAP or INCR per `HBURST` | RM0456 r7 §8.4.7-8.4.8 p.371-373 |
| DCACHE1 refill and write-back | as the DCACHE1 port | refill: attributes of the missing request; write-back: INCR burst with fixed attributes and the line's privilege bit | RM0456 r7 §9.4.6 p.388-390 |

Not masters on the bus: OTG_FS (slave-mode FIFOs; RM0456 r7 Table 1 lists only OTG_HS of larger parts, Table 1
p.129, §72.12 p.3157), the FDCAN Tx/Rx handler (only its message RAM, RM0456 r7 §70.3.1 p.3024), the PKA
core (only PKA RAM, RM0456 r7 §53.3.3 p.2060), the RAMCFG erase engine (inside the SRAM interface, RM0456 r7 §6.3.5
p.280-281), and the flash prefetch (inside the flash interface, RM0456 r7 §7.3.3 p.296). The design serves each of
them with a `Transfer` on an internal port or as model state.

The core has at most one access in flight per port; exception entry runs the vector fetch on C-AHB in parallel with
stacking on S-AHB (TRM 100230 §2.7.1; PM0264 r8 §2.4.7.1 p.40).

## Bus matrix and interconnects

```text
 Cortex-M33 C-AHB ─► ICACHE ─┬─ master1 (fast) ─┬────────────────────────► FLASH 2:1 mux
                             │                  └─► BusMatrix column
                             └─ master2 (slow) ───► BusMatrix column
 Cortex-M33 S-AHB ─► address demux ─┬─ S1, S2, S3 ─► BusMatrix columns
                                    └─ DCACHE1 ────► BusMatrix column
 debugger ─► AHB-AP ─► D-AHB ─► (core C-AHB, S-AHB, PPB)
 GPDMA1 port 0, port 1, DMA2D, SDMMC1 IDMA, SDMMC2 IDMA ─► BusMatrix columns
                                    (port 0 also: direct leg to the APB1/APB2 bridge)

 BusMatrix rows: FLASH, SRAM1, SRAM2, SRAM3, AHB1, AHB2, SRD, OCTOSPI1, OCTOSPI2, FSMC
 BusMatrix SRD row ─► SRD matrix ◄─ LPDMA1
                      ├─► SRAM4
                      └─► AHB3 ─► APB3 bridge
 AHB1 ─► APB1 bridge, APB2 bridge, BKPSRAM
```

The `BusMatrix` connects each master column to the rows it has a crosspoint on; accesses to different rows run in
parallel. A fast bus multiplexer connects one master to one row with no latency; the master's other rows take at
least one cycle per access (RM0456 r7 §2.1.11 p.133, §2.1.3 p.132). The C-AHB fast port reaches FLASH over a
private 128-bit refill path into a 2:1 multiplexer in front of FLASH, not over the matrix (RM0456 r7 Figure 1
p.131). The SRD matrix is a second interconnect; the main matrix is one of its masters (RM0456 r7 §2.1.13 p.133,
Figure 2 p.134).

| Output (row) | Address range by region | Reached from (F = fast multiplexer) | Cite |
|---|---|---|---|
| FLASH | main 0x0800_0000 (nonsecure), 0x0C00_0000 (secure); bank 2 at 0x0810_0000 on the 2-MB part; system memory 0x0BF9_0000, OTP 0x0BFA_0000, RSS 0x0FF8_0000 | C fast (private path), GPDMA1 0/1, DMA2D, SDMMC | RM0456 r7 Figure 4 p.142, Table 52 p.293-294, §7.3.1 p.292 |
| SRAM1, SRAM2, SRAM3 | contiguous at 0x2000_0000 / 0x3000_0000, code aliases 0x0A00_0000 / 0x0E00_0000 | C fast (F on SRAM1), S1 (F), S2 (F on SRAM2), S3 (F), GPDMA1 0/1 (port 1 F on SRAM1), DMA2D (F on SRAM3), SDMMC (F on SRAM1) | RM0456 r7 Figure 4 p.142, §2.3.3 Table 7 p.149, Figure 1 p.131 |
| AHB1 (APB1, APB2, BKPSRAM at 0x4003_6400 / 0x5003_6400) | peripherals 0x4000_0000-0x4FFF_FFFF nonsecure, 0x5000_0000-0x5FFF_FFFF secure; bus bases per RM0456 r7 Table 6 | S2, GPDMA1 0 (F), GPDMA1 1 | RM0456 r7 Table 6 p.145-148, §2.1.12 p.133 |
| AHB2 | as AHB1 | S2, GPDMA1 0/1 | RM0456 r7 Table 6 p.145-148 |
| SRD (SRAM4, AHB3, APB3) | SRAM4 0x2800_0000 / 0x3800_0000; AHB3 and APB3 in the peripheral region | S2, GPDMA1 0/1; LPDMA1 inside the SRD matrix | RM0456 r7 §2.1.13 p.133, Figure 4 p.142 |
| OCTOSPI2, FSMC, OCTOSPI1 | FSMC bank 1 0x6000_0000, OCTOSPI2 0x7000_0000, FSMC bank 3 0x8000_0000, OCTOSPI1 0x9000_0000; no secure alias | C slow (F on FSMC), DCACHE1 (F on OCTOSPI1), GPDMA1 0/1, DMA2D, SDMMC | RM0456 r7 §2.1.4 p.132, Figure 4 p.142, §2.2 p.134 |

Arbitration: round-robin per row (RM0456 r7 §2.1.11 p.133); cycle costs are unstated. The SRD matrix's policy and
the 2:1 multiplexer in front of FLASH have no stated policy (UNCLEAR). The design models no contention between
masters on ordinary accesses; it arbitrates only colliding actions on one target.

## Memory access middleware per path

In path order per master port. Middleware inside the core (IDAU, SAU, MPU) comes with the core model; the rest
comes from the machine description.

| Master port | Memory access middleware, in path order |
|---|---|
| C-AHB fast | IDAU + SAU, MPU, ICACHE (remap, lookup), then FLASH: flash security, latency, read buffer, RWW stall; or SRAM1-3: MPCBB1-3, RAMCFG |
| C-AHB slow | IDAU + SAU, MPU, ICACHE (remap, lookup), BusMatrix, MPCWM, OTFDEC (OCTOSPI only), OCTOSPI or FMC |
| S-AHB | IDAU + SAU, MPU, address demux, BusMatrix, then MPCBB1-3 and RAMCFG (SRAM); or RCC clock gate, TZSC firewall, APB bridge (peripherals); or MPCWM4 (BKPSRAM); or SRD matrix, MPCBB4 or TZSC (SRD) |
| S-AHB through DCACHE1 | IDAU + SAU, MPU, DCACHE1, BusMatrix, MPCWM, OTFDEC (OCTOSPI only), OCTOSPI or FMC |
| debugger D-AHB | secure-debug downgrade, IDAU + SAU (no MPU), then the core's C-AHB or S-AHB path by address with the caches; RDP and debug authentication at the targets |
| GPDMA1 port 0/1 | channel attributes, BusMatrix, the target's guard (TZSC, MPCBB, MPCWM, flash security), RCC clock gate, APB bridge; no SAU, MPU, or cache |
| LPDMA1 | channel attributes, SRD matrix, MPCBB4 or TZSC, APB3 bridge |
| DMA2D, SDMMC IDMA | securable-master attributes, BusMatrix, MPCBB, MPCWM, flash security |

DMA masters never pass DCACHE1 or ICACHE (RM0456 r7 §9.3 p.383, §8.4.5 p.369); DWT matches no debugger or DMA access
(TRM 100230 §9.2; analysis: `access/debug.json`). Behind ICACHE and DCACHE1 the table has acting middleware (flash
security, MPCBB1-3, RAMCFG, MPCWM) in front of memory targets: the design's cache build check looks at the targets
only, and a cache hit (`CacheRoute::bypass()`) passes only the pure data transforms behind (OTFDEC); the acting
middleware, latencies, and refusals apply to the refill.

| Middleware | Kind | What it decides | Timing | Cite |
|---|---|---|---|---|
| IDAU | route, attribute | NS or NSC per address range; the higher of IDAU and SAU wins; secure aliases 0x0400_0000 or 0x1000_0000 above the nonsecure ones | unstated | RM0456 r7 §2.2 Table 3 p.134-135, §3.5.3 Table 8 p.157 |
| SAU | guard, attribute | S, NS, or NSC; uncovered = secure; nonsecure access to secure = SecureFault, no bus transaction | unstated | PM0264 r8 §4.5.1-4.5.6 p.207-210, §2.6.1 p.43-44 |
| MPU (secure and nonsecure banks, 8 regions each) | guard, attribute | MemManage on violation; memory type and cache attributes the caches use; a fetch is checked by the bank of the address's security, a load or store by the current state | unstated | PM0264 r8 §2.3.4 p.23, §4.5.9-4.5.18 p.212-218, §4.5.20.1 p.219-220 |
| default map XN | guard | a fetch from the peripheral, external device, or system region is MemManage, even without the MPU | none | PM0264 r8 §2.3.2 p.22, §2.3.5 Table 18 p.23 |
| ICACHE | cache, translate | remap of up to 4 regions (`HADDR_out = REMAPADDR[31:RI] : HADDR_in[RI-1:0]`); hit, miss, or bypass by the MPU cacheable attribute; 8 KB, 2-way, 16-byte lines, pLRU-t; while `BUSYF` = 1 every access is noncacheable | hit 0 wait states; bypass and remap add none | RM0456 r7 §8.2 p.364-365, §8.4.3-8.4.8 p.367-373 |
| DCACHE1 | cache | 4 KB, 2-way, 16-byte lines; write-back or write-through by the bufferable attribute; dirty eviction before refill | hit 0 wait states | RM0456 r7 §9.2 p.382, §9.4.2-9.4.6 p.385-390 |
| BusMatrix decode | route, guard | the row by address; an address without a row or crosspoint (UNCLEAR: an AHB error is implied) | fast multiplexer 0, else >= 1 cycle | RM0456 r7 §2.1.11 p.133, §8.6 p.376, §31.5.6 p.1211 |
| TZSC firewall (securable peripherals) | guard | nonsecure to secure: reads 0, writes ignored, TZIC event; unprivileged to privileged: same without event; fetch: bus error | no wait state stated | RM0456 r7 §3.5.4 p.158-160, §5.4.1-5.4.2 p.200-201 |
| TrustZone-aware peripheral | guard per register or field | as the firewall, per field (GPIO pins, RCC bits, DMA channels) | unstated | RM0456 r7 Table 5 p.138-139, §3.5.5 p.161-168 |
| MPCBB (SRAM1-4, 512-byte blocks) | guard | as the firewall; a secure access to a nonsecure block is illegal unless `SRWILADIS` = 1 (data only) | no wait state stated | RM0456 r7 §5.4.4 p.202-203, Table 10 p.159 |
| MPCWM (external memories, BKPSRAM) | guard | sub-regions with SEC and PRIV; outside them secure and privileged with TZEN = 1 | unstated | RM0456 r7 Table 9 p.159, §5.4.3 p.201-202, §5.6.8 p.220 |
| flash security (SECWM, SECBB, HDP, PRIVBB, WRP, RDP) | guard, side effect | per page: fetch bus error, read RAZ, write ignored with WRPERR, FLASH illegal-access event; RDP 1 with debug intrusion: fetch and read bus error | unstated | RM0456 r7 §7.5.1-7.5.6 p.308-312, Table 68 p.325, §7.6.2 p.316-321 |
| FLASH interface | delay, cache | wait states by `LATENCY`; a read buffer; prefetch of the next line with `PRFTEN`; ECC per 128 bits | see [latencies](#latencies-and-busy-targets) | RM0456 r7 §7.3.2-7.3.3 p.294-297 |
| RAMCFG | delay, translate, guard | SRAM read wait states `WSC`; ECC on SRAM3 (sub-word write = read-modify-write); SRAM2 page write protection; erase busy | see [latencies](#latencies-and-busy-targets) | RM0456 r7 §6.3.2-6.3.5 p.277-281 |
| OTFDEC (OCTOSPI1, OCTOSPI2) | translate | read data XOR an AES keystream from key, nonce, version, and address; outside regions unchanged; key or config error: reads 0 without bus error | up to 11 AHB cycles for the keystream | RM0456 r7 §52.3.3-52.3.6 p.2038-2041 |
| APB bridge | translate, delay | an 8- or 16-bit access becomes 32-bit with the data duplicated on all lanes; synchronous at PCLK | PCLK cycles unstated | RM0456 r7 §2.1.12 p.133 |
| RCC clock gate | guard | an access to a peripheral or memory whose clock is off is "not supported" (UNCLEAR what it answers); clock active 2 bus cycles after its enable bit | 2 peripheral bus cycles after enable | RM0456 r7 §11.4.24 p.503 |
| backup domain write protection (DBP) | guard | writes to the backup domain blocked while DBP = 0 (UNCLEAR: ignored or error); PWR_BDCR1 is not covered (erratum) | unstated | RM0456 r7 §10.4.7 p.408, §10.10.11 p.458; ES0499 r12 §2.2.13 p.12 |
| OCTOSPI memory-mapped | route, delay | an AHB access becomes a command frame; linear reads from the prefetch FIFO | external phases at FCLK | RM0456 r7 §28.4.15 p.1073-1074, §28.4.11 p.1068 |
| DWT comparators (core paths) | observe | data address and value match on core accesses | none | TRM 100230 §9.2; analysis: `access/debug.json` |
| GTZC TZIC | observe | one flag per illegal-access source; the secure interrupt GTZC if unmasked; no effect on the access | unstated | RM0456 r7 §5.4.5 p.203, §5.5 Table 38 p.204 |

## Error responses

What a refusing middleware or target answers:

| Refused by | Answer | Cite |
|---|---|---|
| SAU or IDAU (core) | SecureFault (SFSR AUVIOL and others), no bus transaction; for the debugger an error to the DAP, no core fault | PM0264 r8 §2.6.1 Table 28 p.43-44, §4.5.7-4.5.8 p.210-212; analysis: `access/debug.json` |
| MPU, default XN | MemManage: DACCVIOL with MMFAR for data, IACCVIOL for a fetch when issued | PM0264 r8 §4.5.9-4.5.18 p.212-218, §2.3.2 p.22 |
| TZSC, MPCBB, MPCWM (data, nonsecure or unprivileged) | silent refusal: reads 0, writes ignored; TZIC event for security, none for privilege; no bus error | RM0456 r7 §5.4.2 p.201, §3.5.5 Table 11 p.163 |
| TZSC, MPCBB, MPCWM (fetch) | bus error | RM0456 r7 §5.4.2 p.201 |
| flash security | fetch: bus error; read: RAZ with event; write or erase: ignored with WRPERR and event | RM0456 r7 Table 68 p.325 |
| flash RDP 1 with debug intrusion | fetch and read: bus error and HardFault | RM0456 r7 §7.6.2 p.317, Table 68 p.325 |
| FLASH wrong key sequence | bus error and HardFault; FLASH_NSCR or FLASH_SECCR locked until the next system reset | RM0456 r7 §7.3.5 p.298-299 |
| FLASH program sequence errors | flags only (PGSERR, SIZERR, PGAERR, PROGERR, WRPERR), no bus error | RM0456 r7 §7.3.9 p.302-303 |
| ECC double error (flash, SRAM) | flags and NMI (FLASH ECCD; RAMCFG DED with NMI or interrupt); no bus error stated; returned data UNCLEAR | RM0456 r7 §7.3.2 p.294-295, §6.3.2 p.277-278 |
| OCTOSPI memory-mapped (mode not memory-mapped, address beyond DEVSIZE, write wrap, other cases) | AHB error; no status bit | RM0456 r7 §28.4.11 p.1068, §28.4.17 p.1075 |
| FMC disabled bank | AHB error | RM0456 r7 §27.4 p.992 |
| OTFDEC register access not a word | AHB error, write ignored | RM0456 r7 §52.6.2 p.2046 |
| PKA RAM while BUSY | access ignored, RAMERRF set; reads 0 while RAMERRF is set | RM0456 r7 §53.3.7 p.2066 |
| ICACHE, DCACHE1 | pass every error of a refill back to the requesting port; an error on a DCACHE1 write-back sets ERRF (interrupt if enabled), the CPU access does not fault | RM0456 r7 §8.6 p.376, §9.6 p.393 |
| reserved address, no crosspoint, clock off, peripheral in reset, SRAM powered down | UNCLEAR (see [open questions](#open-questions)) | RM0456 r7 Table 6 p.145, §11.4.24 p.503 |

How each master maps an error answer:

| Master | Reaction | Cite |
|---|---|---|
| Cortex-M33 load or store | precise BusFault (BFSR.PRECISERR, BFAR); escalates to HardFault (HFSR.FORCED) when BusFault is disabled or of equal or lower priority; no imprecise bus error on the M33 | PM0264 r8 §4.3.12.2 Table 77 p.200-201, §2.6.2 p.44; TRM 100230 §1.4.1 p.13 |
| Cortex-M33 fetch | IBUSERR only when the faulting instruction is issued; BFAR not written | PM0264 r8 §4.3.12.2 p.201 |
| Cortex-M33 stacking, unstacking, lazy FP | STKERR, UNSTKERR, LSPERR (BusFault); MSTKERR (MemManage) | PM0264 r8 §2.6.2 p.45, §2.4.7.1 p.36-40 |
| Cortex-M33 vector fetch | HardFault VECTTBL | PM0264 r8 §2.4.4 p.32-34 |
| GPDMA1, LPDMA1 | data beat: channel stops, EN cleared, IDLEF and DTEF set; linked-list load: IDLEF and ULEF; invalid setting: USEF, no transfer; a silent refusal is no error, the transfer goes on | RM0456 r7 §17.4.16 p.728-730, §18.4.16 p.799, §3.5.5 Table 11 p.163 |
| SDMMC IDMA | IDMATE; further IDMA transfers disabled; reserved address included | RM0456 r7 §31.5.6 p.1211 |
| DMA2D | TEIF (interrupt if TEIE); whether it stops is UNCLEAR | RM0456 r7 §19.3.16 p.837 |
| debugger | STICKYERR in DP CTRL/STAT, cleared by ABORT.STKERRCLR; no core fault | TRM 100230 §A.4.2.4 p.98-99 |

## Latencies and busy targets

A latency is a count of edges of a clock node; a busy target stalls the access until an end event. Model
decisions are marked; they hold until the named item of `ops/hw-capture-queue.md` measures them.

| Case | Value | Kind | Cite or decision |
|---|---|---|---|
| flash read | `LATENCY` + 1 HCLK cycles per 128-bit read; 0-4 wait states in normal mode (range 1 at 160 MHz: 4); up to 15 with `LPM`; 0 at reset (4 MHz); too few wait states read wrong data | latency from configuration | RM0456 r7 §7.3.3 Table 54-55 p.295-296, §7.9.1 p.330 |
| flash prefetch | next sequential line read during a refill; only with >= 1 wait state; cycles saved unstated | latency from history | RM0456 r7 §7.3.3 p.296 |
| flash register access | `FLASH_ACR` 0 wait states only with no flash read ongoing; key registers 1 wait state | latency per register | RM0456 r7 §7.9.1-7.9.4 p.329-332 |
| flash read while its bank programs or erases | stall until the operation ends: quad-word program 118 us (48 us per quad-word in burst); 8-KB page erase 1.5 ms typical, 2.4 ms max; mass erase of a bank 195 ms typical | busy until end | RM0456 r7 §7.3.5 p.298, §7.3.10 p.304; DS13086 r10 §5.3.11 Table 88 p.228 |
| FLASH_NSCR or FLASH_SECCR write while BSY | stall until BSY clears | busy until end | RM0456 r7 §7.3.5 p.299 |
| flash bank in power-down | wake-up on access, at least 5 us | busy until end | RM0456 r7 §7.3.4 p.297 |
| SRAM read | `WSC` wait states: 0 up to 160, 110, 55, 16 MHz in range 1, 2, 3, 4; 1 in range 4 up to 25 MHz and in Stop with DMA | latency from configuration | RM0456 r7 §6.3.4 Table 47 p.280 |
| SRAM3 ECC byte or half-word write | `WSC` + 2 AHB cycles | latency per size | RM0456 r7 §6.3.2 p.277-278 |
| SRAM erase (software, reset, tamper) | stall for N AHB cycles, N = SRAM size in words (SRAM1: 49152, SRAM3: 131072) | busy until end | RM0456 r7 §6.3.5 p.280-281 |
| bus matrix | fast multiplexer 0 cycles; other rows >= 1 cycle per access | latency from history | RM0456 r7 §2.1.11 p.133 |
| APB bridge | synchronous at PCLK = HCLK / 1..16; cycles per access unstated; an access between two PCLK edges waits for the next | latency from configuration; the count is a model decision (UNCLEAR) | RM0456 r7 §2.1.12 p.133, §11.8.8 p.524-525 |
| PWR registers | + 14 AHB cycles | latency per register | RM0456 r7 §10.10.1 p.443 |
| RCC_BDCR | 0 to 3 wait states on successive accesses | latency from history | RM0456 r7 §11.8.49 p.597 |
| RCC_CFGR1; RCC_CFGR2/3 | 0 to 2 wait states during a clock switch; 0 to 15 during a prescaler update | latency from state | RM0456 r7 §11.8.6 p.520, §11.8.7-11.8.8 p.522-525 |
| peripheral clock enable | registers usable 2 peripheral bus cycles after the enable bit | busy until end | RM0456 r7 §11.4.24 p.503 |
| I2C register write during a previous write | up to 2 x i2c_pclk + 6 x i2c_ker_ck | latency from state | RM0456 r7 §65.9.1 p.2739 |
| HASH_DIN while busy; AES data insertion | wait states until ready (AES up to 3) | busy until end | RM0456 r7 §51.6.2 p.2029, p.1957 |
| CORDIC_RDATA during a calculation | wait states until the result is ready | busy until end | RM0456 r7 CORDIC chapter p.956, p.961 |
| ICACHE hit; bypass | 0 wait states; data in the same cycle | none | RM0456 r7 §8.4.8 p.373, §8.4.5 p.369 |
| ICACHE miss | the latency of one word from the target, critical word first, the rest of the line in the background; hit under miss served as the word arrives | model decision: a miss from flash costs `LATENCY` + 1 HCLK; the M33's fetch-ahead hides nothing (no public source); item 33 | RM0456 r7 §8.4.8 p.373, Table 54 p.295 |
| ICACHE dual master | a refill from external memory on master2 runs in parallel with fetches on master1 | parallel transfer | RM0456 r7 §8.4.9 p.374 |
| DCACHE1 miss; eviction | one-word latency of the external memory; write-through and eviction timing unstated | latency from history (UNCLEAR part) | RM0456 r7 §9.4.6 p.388-389 |
| ICACHE and DCACHE1 invalidate | `BUSYF` until done, duration unstated; ICACHE treats accesses as noncacheable meanwhile | busy until end | RM0456 r7 §8.4.11 p.374, §9.4.8 p.390 |
| OTFDEC | up to 11 AHB cycles per 128-bit keystream | latency per access | RM0456 r7 §52.3.4 p.2039 |
| OCTOSPI memory-mapped | command, address, dummy, and data phases at FCLK; sequential reads from the prefetch FIFO; stall until the external data arrives (end not known in advance) | busy until an output changes | RM0456 r7 §28.4.11 p.1068, §28.4.15 p.1073 |
| oscillator start for a DMA request in Stop | HSI16 2.5 us typical, 3.6 us max | busy until end | DS13086 r10 §5.3.9 Table 82 p.220; RM0456 r7 §11.4.24 p.503-505 |
| GPDMA1 own cycles per beat | model decision G-GPDMA-1: one bus access per HCLK slot over the whole GPDMA, a beat = read slot + write slot; item 18 | master's own cost | RM0456 r7 §17.4.11 p.720-724 |
| access instant of a read or clear on an edge | model decision: the exact edge offset per bus; item 31 | completion | none in the documents |
| DMA acknowledge with "last transfer" | ADC one-shot and HASH with MDMAT = 0 react to the end of the DMA transfer; the GPDMA chapter names no such signal; model decision; item 32 | handshake | RM0456 r7 §33.4.26, §51.4.5 |

GPDMA1 arbitration: priority 3 is fixed priority with round-robin inside; priorities 0-2 share by weighted
round-robin; re-arbitration after every single, burst, and linked-list word (RM0456 r7 §17.4.11 p.720-724); LPDMA1
the same, one grant covering a read single and the write single after it (RM0456 r7 §18.4.11 p.790-791).

## Firmware access-pattern catalog

From 15 open-source projects (579 access sites), 7 running scenarios (218 sites), the corpus calibration, and the
pattern workloads P1-P4 (analysis: `patterns.md`, `sites/*.json`). Cost today is the simulator before this
design, in callgrind instructions (Ir), gate profile (analysis: `patterns.md`, `access/sim-cost.json`). The design
mechanisms are the ones of the planned design: entries of the engine cache served from cells, timeline formulas
of `Instant`, actions, `Transfer` in bulk, `block_latency` of `MemoryCacheMiddlewareMut`.

| Pattern | What firmware does | How often | Cost today | Design mechanism |
|---|---|---|---|---|
| A. flag poll | polls a flag hardware sets after some time: USART TXE/TC, FLASH BSY, ADC ADRDY/EOC, RNG DRDY, PLL RDY, I2C/SPI flags, FDCAN IR.TFE, DMA2D CR.START, GPDMA IDLEF, SPI TXP; also as whole repeated transactions (OCTOSPI flash RDSR loops) | TXE/TC in 11/10 projects; about 2,400 reads per character at 115,200 baud; FDCAN 3,750-5,700 reads per frame; SPI frame flush about 770,000 reads; OCTOSPI erase 400-475 k reads + 275 k writes per 4-KB sector; embassy PWR_SVMSR about 65 k reads per 100 ms | P1 about 460 Ir per poll read | a register view memoized until its next change (`Step`, `Latch`), served from the cache entry without a model call; repeated transactions are actions |
| B. progress counter | reads a counter of hardware progress: SysTick CVR and CSR, TIM CNT, DWT CYCCNT, DMA BNDT/NDTR for circular RX rings | 95 % of the corpus MMIO (Zephyr elapsed()); SysTick CVR 135-197 k reads per 100 ms; TIM CNT up to 430 k reads/s (ODrive) | P2 about 1,180 Ir per time-base read; CVR misses on every read | a counter view returning a `Counter` timeline, served as a formula of `Instant`; a CSR read that clears COUNTFLAG is an action only while set; BNDT through the transfer master's progress call |
| C. status re-read in a handler | re-reads status in an ISR: TIM SR (8 per interrupt), GPDMA CxSR (7 per entry), OTG_FS (34 per interrupt), FDCAN (12), RNG SR (4 per DR read); constant ID registers | per interrupt | P3 about 490 Ir per read | memoized views from the cache entry; constants as storage |
| D. data with a side effect | one access per item with a read or write effect: USART RDR/TDR, ADC DR/JDR, I2C, SPI, OCTOSPI DR, OTG_FS FIFO windows, SDMMC FIFO, CAN message RAM, FDCAN PSR read-clear | per data item: OTG 16 accesses per 64-byte packet; CAN 4-66 per frame | learned route about 229 Ir before the model; about 600-613 Ir per access in S2 | an action (a call) by design: the goals' third kind |
| E. write stream | writes without reads: GPIO BSRR/BRR bit-bang, CCR updates, IWDG KR in idle loops, NVIC ICER/ISER per main-loop pass | display bit-bang about 260 k writes per frame; soft SPI about 120 per word; TinyUSB about 1,800 accesses per idle ms | P4 about 610 Ir per GPIO write | a storage write without a watched reader costs a kind test and a masked memory store; a write with an action or a watched reader is a call |
| F. DMA reprogrammed per operation | 12-30 register accesses per transfer | Zephyr SAI 27 reads + 12 writes per block; SPI display about 60 transfers per frame; Zephyr ADC 28 reads + 38 writes per sample | not measured as a pattern; per access as C and E | configuration writes as storage while the channel is off; the EN write forms the `Transfer` (a basis change) |
| G. timer-tied control loop | an ISR at 8-30 kHz reads TIM SR/CR1.DIR, ADC JDR/DR or polls EOSMP, encoder CNT or SPI, writes 3-6 CCR and BDTR | ODrive, VESC, moteus, SimpleFOC | not measured as a pattern | patterns B, C, D, E combined; the ISR wake-up from an `#[on]` on a counter timeline |
| H. hardware without the CPU | PWM pins at 16-70 kHz, encoder counting, timer to ADC each PWM period, circular ADC to DMA scans, DMA writing peripheral registers, LPBAM chains, bulk DMA, OCTOSPI auto-polling | VESC 375 k transfers/s; SD 512 B per block; audio 8 KB per half buffer; display about 300 KB per frame; auto-polling about 37 k status frames per erase | DMA beat: read 131 Ir, peripheral write 1,075 Ir; memory copy 7,677 Ir per 4 KB | `Transfer` in bulk with per-access actions in the framework's tight loop; `Link` for linked lists; unwatched outputs (an unread PWM pin) cost nothing; auto-polling as model state over a timeline |
| I. edge interrupt at high rate | EXTI per encoder or step edge, about 7 accesses each | about 400 k/s (SimpleFOC) | not measured | sampled inputs with an `#[on(.., when)]` filter; the accesses as C and E |
| J. level interrupt that stays asserted | the handler re-enters until a hardware event: OCTOSPI FTF one byte per interrupt; SDMMC TXFIFOHE | 4,097 interrupts per 4 KB; SDMMC about 500 empty entries per block (UNCLEAR, RM0456 does not settle it) | not measured | a sampled level at the NVIC; status reads as C, data as D |
| K. memory window served by a peripheral | data loads from OCTOSPI memory-mapped; no analyzed source executes from it | 4,096 byte loads or about 1,024 word loads per 4 KB | not measured | a call per access without a cache; behind ICACHE or DCACHE1 `CacheRoute::bypass()` and `block_latency` over memory or a derived page (OTFDEC), the cost of a memory access |

Two firmware facts bear on timing: some timeouts count loop iterations, not time (Cube
`HAL_PWREx_ControlVoltageScaling`, RIOT I2C with 0xFFFF), so a flag modeled too late breaks firmware that works on
silicon; and real firmware reads far more than it writes, 500:1 (Zephyr kernel) to 7,000:1 (embassy)
(analysis: `patterns.md`, `real-load.md`).

## Open questions

UNCLEAR, each with where the documents stop:
- Response of the bus matrix to a reserved address and to a master without a crosspoint (LPDMA1 to SRAM1, DMA2D to
  a peripheral): only the caches' "address decoding" errors and the SDMMC IDMA reserved-address error imply an AHB
  error (RM0456 r7 Table 6 p.145, §8.6 p.376, §31.5.6 p.1211).
- Response of an access with the bus clock off, the peripheral in reset, the SRAM powered down or unclocked,
  `FLASHEN` = 0, `DCACHE1EN` = 0, an SRAM2 write-protected page, the SRAM3 ECC area with ECC on, a backup write with
  DBP = 0, or a flash blocked by a wrong OEM key (RM0456 r7 §11.4.24 p.503, §10.10.1 p.443, §6.3.3 p.280).
  Until measured, the answer is a decision in the RCC, PWR, or RAMCFG spec.
- Read data and bus response on a double ECC error, flash and SRAM (RM0456 r7 §7.3.2 p.294, §6.3.2 p.278).
- What a load that gets a precise bus error writes to its destination register (PM0264 r8 §4.3.12.2 p.201).
- A secure access to an MPCWM sub-region with SEC = 0, and a refused secure data access to a nonsecure MPCBB block:
  RAZ/WI or bus error (RM0456 r7 §5.6.8 p.220, §5.4.2 p.201).
- A nonsecure CPU data read of a secure flash or SRAM area that the SAU allows: RAZ as for other masters, or a bus
  error (RM0456 r7 §5.4.2 p.201, §7.5.1 p.309).
- What the secure aliases decode to with TZEN = 0 (RM0456 r7 §2.2 p.134, §3.5.7 p.169).
- Whether DMA2D master transactions follow TZSC DMA2DSEC and DMA2DPRIV; whether DMA2D stops on TEIF (RM0456 r7
  §5.6.2 p.212, §19.3.16 p.837).
- The fast-multiplexer slaves and the DMA2D and S-leg crosspoints are read from the rendered Figure 1; a zoomed
  render would confirm them (RM0456 r7 Figure 1 p.131).
- GPDMA1 port 0's direct leg to the APB1/APB2 bridge in Figure 1: no text describes it, and its latency is unstated
  (RM0456 r7 Figure 1 p.131, §2.1.5 p.132).
- Arbitration and delay of the SRD matrix and of the 2:1 multiplexer in front of FLASH; cycle cost of the main
  matrix's round-robin (RM0456 r7 §2.1.11, §2.1.13 p.133).
- APB access latency in PCLK cycles (RM0456 r7 §2.1.12 p.133; DS13086 r10 gives none).
- Whether GTZC firewalls, MPCBB, MPCWM, IDAU, SAU, or MPU add wait states (RM0456 r7 §5.4 p.200-204; TRM 100230
  §1.5 p.16, §4.1 p.43).
- MPCWM numbering: RM0456 r7 Tables 9 and 31 and the TZIC flag names disagree on MPCWM2, MPCWM3, MPCWM4 (§3.5.4
  p.159, §5.3 p.198, §5.7.8 p.244).
- TrustZone in the caches: the tags hold no security bit; whether a nonsecure access hits a line a secure access
  filled, and how an unprivileged access treats a DCACHE1 line with its privilege bit set (RM0456 r7 §8.4.10 p.374,
  §9.4.3 p.385-386).
- DCACHE1: write-back of dirty lines on EN 1 to 0, fate of a line on a write-back error, stall or bypass during a
  full invalidate (RM0456 r7 §9.4.3 p.385, §9.6 p.393, §9.4.8 p.390).
- ICACHE: refill beats on the 128-bit master1 (one beat or WRAP4), cost of a fetch miss against a literal-pool miss,
  pLRU-t update rule, whether a cacheable write still reaches memory besides ERRF (RM0456 r7 Table 80 p.365,
  §8.4.8 p.373, §8.6 p.376). M33 fetch width, fetch-ahead depth, and branch penalty: no public source; item 33.
- Flash read buffer and prefetch buffer: size, and invalidation by program or erase (RM0456 r7 §7.3.2 p.295).
- Whether a global exclusive monitor exists, so that a DMA write can fail a STREX; whether plain stores by other
  masters clear the M33 local monitor (PM0264 r8 Table 62 p.185; Armv8-M ARM DDI0553 B.z §B9.2 p.271-272).
- Debugger: what a blocked access returns (DEVICEEN = 0, RDP 1 for SRAM2 and backup registers, RDP 0.5 secure
  memory); whether read-to-clear registers other than FDCAN keep their side effect on a debugger read (RM0456 r7
  p.3516, p.317, p.3034).
- How fast a frozen GPDMA or LPDMA channel stops in debug (next beat, burst, or block) (RM0456 r7 §17.5 p.731).
- Whether OTG_FS is a bus master: Table 1 lists none, its chapter mentions an AHB master state machine (RM0456 r7
  Table 1 p.129, §72 p.3171); treated as not a master.
- SDMMC TXFIFOHE re-entry rate in pattern J (RM0456 does not settle it).
- Not covered by the firmware data: execution from external flash (XIP), DMA2D cycle timing (not in RM0456), and
  firmware load beyond the analyzed projects.
