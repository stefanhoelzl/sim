# Study: hal

Status: reader's notes, input to the report.

Read only, nothing built or run. Paths are relative to each project's root at the commit given. The fact base is
[facts/firmware.md](../../../facts/firmware.md), cited as "facts §n, pattern X". ESP-IDF v6 moved the peripheral
`hal`/`ll` code out of `components/hal` into `components/esp_hal_<peripheral>`; those are read as its hal layer.

| Suite | Commit | Subsystems read |
|---|---|---|
| stm32cubeu5 | d88042df24f16799957c24f00c2b234c9e306188 (v1.9.0) | `Drivers/STM32U5xx_HAL_Driver/{Src,Inc}`: `hal_uart.c`, `hal_dma.c`, `hal_dma_ex.c`, `hal_flash.c`, `hal_crc.c`, `hal_hash.c`, `hal_gpio.c`, `ll_usb.c`, `hal_def.h`, `hal_rcc.h`; `Drivers/CMSIS/Device/ST/STM32U5xx/{Include/stm32u5xx.h, Source/Templates/gcc/startup_stm32u585xx.s, Source/Templates/system_stm32u5xx.c}` |
| mcuxsdk-core | c6f4223f45fdab59509f25ee3ea63a71bd29d8aa (release/26.09.00) | `drivers/lpuart/fsl_lpuart.c`, `drivers/lpspi/fsl_lpspi.c`, `drivers/edma/fsl_edma.{c,h}`, `drivers/dma3/fsl_edma.c`, `drivers/wdog32/fsl_wdog32.{c,h}`, `drivers/common/fsl_common_arm.{c,h}` |
| nrfx | 5822caf07442042310103c391dd91cbcaaaa1beb (v4.7.1) | `drivers/src/nrfx_uarte.c`, `nrfx_gpiote.c`, `nrfx_saadc.c`, `nrfx_pwm.c`; `hal/nrf_common.h`, `hal/nrf_uarte.h`, `haly/nrfy_uarte.h` |
| pico-sdk | 079c6f39023649b154152db30f1d781e884879bc (2.3.1) | `src/rp2_common/hardware_{base,flash,spi,pio,dma,irq,divider,sync_spin_lock}`; what they call: `pico_divider/divider_hardware.S`, `pico_crt0/crt0.S`, `pico_runtime_init/runtime_init.c`, `pico_bootrom/include/pico/bootrom.h` |
| esp-idf | 051e4c4eb20346e043cdd47bc388fde75ff8af63 (v6.1.1) | `components/hal/{linker.lf,platform_port/include/hal/misc.h}`, `components/esp_hal_uart`, `esp_hal_dma/include/hal/dma_types.h`, `esp_hal_regi2c/esp32c6/regi2c_impl.c`; `components/esp_hw_support/{intr_alloc.c,include/spinlock.h,include/esp_memory_utils.h,linker.lf,sleep_retention.c}`; for the descriptors' use, `esp_driver_dma/src/gdma_link.c` |
| mspm0-sdk | e6793f41ce464fe78f03f100e715d5e30b43f25a (2.11.00.07) | `source/ti/driverlib` only: `dl_common.h`, `dl_uart.c`, `dl_flashctl.c`, `dl_mathacl.{c,h}`, `dl_timer.h`, `dl_uart_main.h` |

Licenses at these commits are not rechecked here (the corpus pins carry them).

## Patterns

### H1 Per-item transfer through a driver handle
An interrupt handler or a polled loop moves one data item between a RAM buffer and a data register, and keeps the
buffer pointer, the remaining count, and the state in a handle struct in RAM, read and written back per item.
- **Where:** stm32cubeu5 `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_hal_uart.c:4141-4156` (TX ISR),
  `:4313-4318` (RX ISR), `:4206-4224` (FIFO variant, loops `NbTxDataToProcess` items per interrupt), `:1151-1180`
  (polled TX, pointer in a local, count in the handle); mcuxsdk-core `drivers/lpuart/fsl_lpuart.c:2051-2080`
  (`handle->rxData`, `rxDataSize`); pico-sdk `src/rp2_common/hardware_spi/spi.c:84-104` (pointers and counts in
  registers, no handle); mspm0-sdk `source/ti/driverlib/dl_uart.c:198-227` (FIFO drain and fill, no handle);
  esp-idf `components/esp_hal_uart/esp32c3/include/hal/uart_ll.h:462-470`.
- **Accesses:** per item: one byte or halfword load from (or store to) the buffer, sequential, natural alignment of
  the item; one data-register access (facts §1, pattern D); in Cube, 5-7 handle accesses of mixed width at fixed
  offsets from one base: word `gState`, halfword `TxXferCount` (load, decrement, store), word `pTxBuffPtr` (load,
  increment, store), word `Instance` (then the register at an offset from it). The interrupt path adds the
  dispatcher's three register reads (`hal_uart.c:2351-2353`), a call through a handle function pointer (H9), and
  exception entry and return.
- **Weight:** [S] per item of every interrupt-driven or polled transfer: about 6-8 RAM accesses and 1-4 register
  accesses per byte in Cube's interrupt path; 2 RAM and 1-2 register accesses in the handle-less loops (pico,
  MSPM0, ESP). Bytes per second set by the application (needs [M]).
- **Time:** item rate set by the peripheral (baud rate, SPI clock); polled loops spin on a flag between items
  (facts §1, pattern A).
- **Working set:** the buffer (the transfer size, typically 1-256 bytes [E]) plus a 64-150 byte handle.
- **Notes:** `TxXferCount`, `RxXferCount`, `gState`, `RxState`, `ErrorCode` are `volatile` in the handle
  (`Inc/stm32u5xx_hal_uart.h:218-258`), so each mention is a memory access at any optimization level. The handle
  layout is the same across Cube drivers (SPI, I2C), and NXP's `lpuart_handle_t` plays the same role.

### H2 Software receive ring filled by an interrupt
The receive interrupt pops bytes from the peripheral FIFO into a RAM ring with a head and a tail index, wrapping at
the ring size; the application copies out from the tail.
- **Where:** mcuxsdk-core `drivers/lpuart/fsl_lpuart.c:2088-2155` (fill), `:242-275` (length and full test),
  `:1805-1843` (copy out to the user buffer).
- **Accesses:** RAM: per byte, the full test reads size, head, tail (halfword indices, word size); one byte (or
  halfword) store at `ring[head]`, then the head read, compared with the size, written back (wrap to 0). Copy-out:
  byte loads at `ring[tail]`, byte stores to the user buffer, tail read-modify-write per byte. Register: one FIFO
  count read per interrupt (`base->WATER`), one data read per byte.
- **Weight:** [S] per received byte: about 8-10 RAM accesses (the full test is evaluated twice per byte,
  `:2094`, `:2103`) plus one data register read.
- **Time:** none in the code; the rate is the line rate.
- **Working set:** the ring (user-sized; 16-256 bytes in SDK examples [E]) plus the handle.
- **Notes:** only NXP has it in this group; the RTOS group's rings (Zephyr `ring_buf`, NuttX `circbuf`) are the same
  shape, so it counts across kinds.

### H3 Bytes gathered into a word for a register, and a word scattered back to bytes
A loop builds a 16- to 32-bit value from 1-4 byte loads with shifts and writes it to a data register, or splits a
read register value into byte stores, to send byte streams through word-wide FIFOs.
- **Where:** stm32cubeu5 `Src/stm32u5xx_hal_crc.c:443-449` (4 bytes per `DR` write, big-endian order);
  mcuxsdk-core `drivers/lpspi/fsl_lpspi.c:2275-2330` (`LPSPI_CombineWriteData`, 1-4 bytes, optional byte swap),
  `:2358-2400` (`LPSPI_SeparateReadData`).
- **Accesses:** RAM byte loads, sequential, 4 per word; one 32-bit register write per word; on receive, one 32-bit
  register read and 1-4 byte stores.
- **Weight:** [S] per word of payload: 4 byte loads + 1 register write (CRC over a buffer: `BufferLength/4` words);
  LPSPI per frame of `bytesPerFrame`.
- **Time:** none.
- **Working set:** the payload buffer.
- **Notes:** an optimizing compiler may merge the four byte loads into one word load plus `rev` when alignment is
  known; it is not known here (a `uint8_t[]` parameter), so byte loads are likely [E].

### H4 Word access to byte buffers at any alignment
Word loads or stores whose address is a byte pointer the caller chose, so it may be unaligned: copying a byte
buffer to or from a word FIFO, and feeding a hash engine.
- **Where:** stm32cubeu5 `Src/stm32u5xx_ll_usb.c:1128` (`__UNALIGNED_UINT32_READ` from the packet buffer into the
  OTG FIFO), `:1157`, `:1168` (`__UNALIGNED_UINT32_WRITE` from the FIFO to the buffer), `:3234`, `:3291`;
  `Src/stm32u5xx_hal_hash.c:1846` (`*(uint32_t *)inputaddr` with `inputaddr` from a `uint8_t *`), `:1910-1914`.
- **Accesses:** RAM 32-bit loads (TX) or stores (RX), sequential with stride 4, unaligned whenever the user's buffer
  is; the other side a 32-bit register (facts §1, pattern D, "OTG 16 accesses per 64-byte packet").
- **Weight:** [S] one RAM word access per 4 payload bytes: 16 per 64-byte full-speed USB packet.
- **Time:** none in the copy; packets come at the bus's rate.
- **Working set:** the packet (8-64 bytes full speed, up to 512 high speed) or the hash input.
- **Notes:** `__UNALIGNED_UINT32_READ` is a packed-struct access in CMSIS; on Armv8-M Mainline GCC emits a plain
  `ldr`, which the core performs unaligned (unless `CCR.UNALIGN_TRP`). The HASH case is the same access by a cast.

### H5 Narrow writes to a word register, and the opposite rule
A driver writes 8 or 16 bits to a 32-bit data register on purpose, so the peripheral takes one or two bytes; another
family forbids any access narrower than 32 bits, and its HAL forces word accesses.
- **Where:** stm32cubeu5 `Src/stm32u5xx_hal_crc.c:455-470` (byte and halfword stores to `CRC->DR` for the tail);
  253 sites of `(__IO uint8_t *)` or `(__IO uint16_t *)` casts over 7 drivers (`hal_spi.c`, `hal_ospi.c`,
  `hal_xspi.c`, `hal_pssi.c`, `hal_nor.c`, `hal_nand.c`, `hal_crc.c`); esp-idf
  `components/hal/platform_port/include/hal/misc.h:20-55` (`HAL_FORCE_MODIFY_U32_REG_FIELD`,
  `HAL_FORCE_READ_U32_REG_FIELD`: "the peripheral bus only allows 32-bit read/writes"),
  `components/esp_hal_uart/esp32c3/include/hal/uart_ll.h:464-468` (the FIFO written as `.val` to avoid a narrow
  access).
- **Accesses:** STM32: 8- or 16-bit stores to a register address, the width carrying meaning (a byte store pushes
  one byte). ESP: every field access to a register is a 32-bit load, field insert in a register, 32-bit store.
- **Weight:** [S] STM32: per transfer tail (0-3 bytes) for CRC; per data item in 8-bit SPI and OCTOSPI modes.
- **Time:** none.
- **Working set:** one register.
- **Notes:** the width of a register access is part of what firmware means; a narrower access than the register's
  is not equivalent to a word access with a mask.

### H6 Read-modify-write of a register through a register-struct pointer
Configuration code reads a register, clears a field, inserts a value, and writes it back, reaching the register as
a field of a struct at a base address held in a pointer (often the handle's `Instance`).
- **Where:** stm32cubeu5 `Drivers/CMSIS/Device/ST/STM32U5xx/Include/stm32u5xx.h:185` (`MODIFY_REG`), about 1 400
  `MODIFY_REG` uses in `HAL_Driver/{Src,Inc}` and 1 848 `SET_BIT`/`CLEAR_BIT`/`MODIFY_REG` in the LL headers;
  `Src/stm32u5xx_hal_gpio.c:217-321` (per pin of the mask: `MODER`, `AFR[position >> 3]`, `OSPEEDR`, `OTYPER`,
  `PUPDR`, `EXTI->EXTICR[position >> 2]`, each read-modify-write); mspm0-sdk
  `source/ti/driverlib/dl_common.h:63-72` (`DL_Common_updateReg`, 400 uses); esp-idf `misc.h:34-41` and C bitfield
  assignments to `volatile` register unions (89 in `esp_hal_uart/esp32c3/include/hal/uart_ll.h`); mcuxsdk-core
  `drivers/lpuart/fsl_lpuart.c:2263` (`base->STAT = (base->STAT & mask) | flag`).
- **Accesses:** register: 32-bit read, then 32-bit write to the same address, the address a base register plus a
  constant offset; GPIO init indexes a register array (`AFR[]`, `EXTICR[]`) by the pin number.
- **Weight:** [S] at configuration: GPIO init 5-7 read-modify-writes per pin (up to 16 pins per call); a peripheral
  init 5-30. In run-time paths a few per transfer (interrupt enables, H7). Small share after start-up [E].
- **Time:** none.
- **Working set:** a peripheral's 10-40 register words.
- **Notes:** at `-O0` (Cube examples, facts §5) the read value goes through a stack slot. Compiled bitfield writes on
  ESP may be narrowed by GCC unless forced (H5).

### H7 Exclusive read-modify-write, of a register or of a lock word
A load-exclusive and store-exclusive pair, retried until the store succeeds, sets or clears bits in a register or
takes a lock word in RAM; or a lock taken by reading a hardware register whose read claims it.
- **Where:** stm32cubeu5 `stm32u5xx.h:189-213` (`ATOMIC_SET_BIT`, `ATOMIC_CLEAR_BIT`, `ATOMIC_MODIFY_REG` on
  registers), used in the UART interrupt path at `hal_uart.c:4146-4149`, `:4211-4214`; esp-idf
  `components/esp_hw_support/include/spinlock.h:74-150` (compare-and-set of `lock->owner` in RAM, recursion count
  read-modify-write, retried against the cycle counter for a timeout); pico-sdk
  `src/rp2_common/hardware_sync_spin_lock/include/hardware/sync/spin_lock.h:311-323` (read of a SIO spin-lock
  register until non-zero; the read claims the lock), used by `hardware_irq/irq.c:415`.
- **Accesses:** Cube: an exclusive 32-bit load and an exclusive store to a peripheral register, normally one pass.
  ESP: RAM word compare-and-set, plus 2-4 plain loads and stores of `owner` and `count`. Pico: a 32-bit register
  read with a side effect, repeated while held elsewhere, a 32-bit write to release.
- **Weight:** [S] Cube: 2 per interrupt-enable change (start and end of each interrupt transfer). ESP: per critical
  section (every `portENTER_CRITICAL`), so frequent in ESP-IDF; needs [M] for a rate.
- **Time:** ESP's timeout counts CPU cycles (`esp_cpu_get_cycle_count`).
- **Working set:** one register or an 8-byte lock.
- **Notes:** an exclusive pair on a device-memory register is unusual outside Cube; on RISC-V ESP uses its own
  atomic instructions (the C is the same).

### H8 Set, clear, and toggle through register aliases
Bits are changed by writing a mask to an alias address of the register (set, clear, XOR), without reading it; a
masked write reads the register once and writes the XOR alias.
- **Where:** pico-sdk `src/rp2_common/hardware_base/include/hardware/address_mapped.h:111-113`, `:135-173`
  (`hw_set_bits`, `hw_clear_bits`, `hw_xor_bits`, `hw_write_masked`), aliases at `+0x1000` (XOR), `+0x2000` (set),
  `+0x3000` (clear) (`src/rp2040/hardware_regs/include/hardware/regs/addressmap.h:18-21`); 79 `hw_set_bits`, 67
  `hw_clear_bits`, 37 `hw_write_masked` in `hardware_*`.
- **Accesses:** register: a 32-bit write to an address 4-12 KB above the register's; `hw_write_masked` a read at the
  register's address and a write at its XOR alias.
- **Weight:** [S] configuration and per-operation control writes (PIO, DMA, GPIO set-up); [E] like H6 in share.
- **Time:** none.
- **Working set:** one register, seen at four addresses.
- **Notes:** a write stream (facts §1, pattern E) but to an address that is not the register's own; MSPM0's
  `DOUTSET`/`DOUTCLR` and STM32's `BSRR` are separate registers, not aliases.

### H9 Calls through function pointers held in RAM
A driver's interrupt entry or completion path loads a function pointer from a handle or a table in RAM and calls it,
passing the handle; shared interrupts walk a linked list of such entries.
- **Where:** stm32cubeu5 `hal_uart.c:2369`, `:2649` (`huart->RxISR`, `huart->TxISR`), `hal_dma.c:985`, `:1090`
  (`hdma->XferHalfCpltCallback`, `XferCpltCallback`); mcuxsdk-core `drivers/lpuart/fsl_lpuart.c:2317-2323`
  (`s_lpuartIsr[instance](s_lpuartBases[instance], s_lpuartHandle[instance])`), `:2082` (`handle->callback`);
  esp-idf `components/esp_hw_support/intr_alloc.c:535-555` (per interrupt: walk the shared list, for each entry read
  `statusreg` from RAM and the register it points to, call `isr`); pico-sdk H14 (slots in RAM).
- **Accesses:** RAM word loads of the pointer and its arguments (handle, base, user data), then an indirect branch;
  the call pushes return state on the stack. ESP adds a register read at an address loaded from RAM (H12) and
  `next` pointer chasing, one node per handler on the line.
- **Weight:** [S] 1-3 indirect calls per interrupt (dispatcher, then completion callback at the end of a transfer);
  ESP shared: one list node per registered handler per interrupt.
- **Time:** none.
- **Working set:** tables of one word per instance (NXP: 3 tables); ESP 20-30 bytes per node [E].
- **Notes:** Cube's callbacks are weak functions unless `USE_HAL_UART_REGISTER_CALLBACKS=1`; the `RxISR`/`TxISR`
  pointers are always used. Call depth per interrupt: IRQ handler, driver dispatcher, ISR function, callback: 3-4
  frames [S].

### H10 Constant tables in flash, indexed or searched
A driver reads a constant table in flash: indexed by a register field to scale a clock, or searched linearly for the
index of a peripheral's base address.
- **Where:** stm32cubeu5 `Drivers/CMSIS/Device/ST/STM32U5xx/Source/Templates/system_stm32u5xx.c:169-171`
  (`AHBPrescTable`, `MSIRangeTable`), `:291`, `:347`; mcuxsdk-core `drivers/lpuart/fsl_lpuart.c:164`, `:213-233`
  (`LPUART_GetInstance`: compare `base` with each entry of `s_lpuartBases[]`), called at `:446`, `:697`, `:1519`.
- **Accesses:** flash: byte or word loads, one indexed (random) or a sequential scan of 1-10 words.
- **Weight:** [S] per clock query (`SystemCoreClockUpdate`, `HAL_RCC_GetHCLKFreq`, called from every baud-rate
  computation); per NXP init, deinit, and handle creation. Small [E].
- **Time:** none.
- **Working set:** 16-64 bytes.
- **Notes:** the static analysis of addresses (MINION) sees base addresses as constants; NXP converts them to an
  index at run time by this scan.

### H11 DMA descriptors built by the CPU in RAM
The CPU builds a list or ring of transfer descriptors in RAM (source, destination, count, control, next link) that
the DMA controller reads by itself, and walks or patches the list later.
- **Where:** stm32cubeu5 `Inc/stm32u5xx_hal_dma_ex.h:160-165` (a node of 8 register images plus info), `Src/
  stm32u5xx_hal_dma_ex.c:4388-4398` (`DMA_List_FillNode`, word copy of 9 words), `:4253-4300` (`DMA_List_FindNode`,
  walks the list: each next address is the 16-bit link field plus the queue's base), `:1209-1244` (link insertion);
  mcuxsdk-core `drivers/edma/fsl_edma.h:204-217` (32-byte TCD, 32- and 16-bit `volatile` fields),
  `drivers/edma/fsl_edma.c:1122-1280` (`EDMA_SubmitTransfer`: fill a TCD of a pool used as a ring, link the previous
  TCD's `DLAST_SGA` to it, set its `ESG` bit), `drivers/dma3/fsl_edma.c:124-145` (`EDMA_InstallTCD`: copy the TCD
  field by field into the channel's registers); esp-idf `components/esp_hal_dma/include/hal/dma_types.h:21-35`
  (12-byte descriptor, word 0 bitfields `size`, `length`, `owner`), `components/esp_driver_dma/src/gdma_link.c:
  226-256` (per buffer chunk: write `length`, `size`, `buffer`, `next`, then `owner`).
- **Accesses:** RAM: word and halfword stores to a 12-32 byte record, sequential within it; read-modify-write of
  bitfields in one word (ESP: three per descriptor; NXP: `CSR |= ESG`); the find walks node to node (pointer chasing
  with a base plus offset). NXP's install is a RAM-to-register copy of 10 fields of mixed width.
- **Weight:** [S] per DMA transfer set-up: 1 descriptor per chunk (ESP: per 4 095 bytes); NXP 10 register writes
  plus about 20 RAM accesses per submitted transfer; Cube's list functions at set-up only. Then the DMA reads the
  descriptor itself (facts §1, pattern H).
- **Time:** none in the CPU's part.
- **Working set:** Cube 36 bytes per node; NXP 32 bytes per TCD, pool sized by the user (4-16 [E]); ESP 12 bytes per
  descriptor.
- **Notes:** NXP's TCD in RAM is declared `volatile`, so each field store is a separate memory access. NXP requires
  32-byte alignment (`assert`, `dma3/fsl_edma.c:128`).

### H12 One access site, target decided at run time
The same function writes either a RAM struct or a peripheral's registers, depending on the pointer passed; or reads
a register at an address loaded from a RAM record.
- **Where:** mcuxsdk-core `drivers/edma/fsl_edma.c:243` (`EDMA_TcdSetTransferConfig` on `&base->TCD[channel]`, the
  registers) and `:1196` (the same function on `&handle->tcdPool[i]`, RAM); esp-idf
  `components/esp_hw_support/intr_alloc.c:542` (`*sh_vec->statusreg`); nrfx `hal/nrf_uarte.h:876-879` (a register
  at `p_reg` plus an event offset passed as an argument).
- **Accesses:** stores of 16 and 32 bits to RAM or to registers from one instruction sequence; register reads whose
  address comes from a load.
- **Weight:** [S] NXP per transfer configuration; ESP per shared interrupt per node.
- **Time:** none.
- **Working set:** 32 bytes (TCD), one register.
- **Notes:** facts §1 names run-time-address register access only for memory windows and DMA channel arrays; this
  adds a site whose target class (RAM or register) changes between calls.

### H13 Buffers handed to DMA: address checks, bounce copies, double buffers
A driver checks that a buffer lies in RAM the DMA can reach, copies it in chunks to a RAM staging buffer when it is
not (a string in flash), and hands the hardware a pointer and a length; continuous inputs swap two buffers.
- **Where:** nrfx `hal/nrf_common.h:322-342` (`nrf_dma_accessible_check`: address mask compare), `drivers/src/
  nrfx_uarte.c:760-767` (chunked `memcpy` into `tx.cache`), `:1156`, `:1195`, `:1219` (RX copies),
  `nrfx_saadc.c:702-740`, `:936` (primary and secondary buffers), `nrfx_pwm.c:364`, `:409` (duty sequences in RAM
  the PWM reads each period); esp-idf `components/esp_hw_support/include/esp_memory_utils.h:236`
  (`esp_ptr_dma_capable`); stm32cubeu5 `hal_uart.c:1495`, `:1513` (buffer address written into the DMA node or
  channel), `hal_dma.c:985`, `:1090` (half and full completion callbacks on a circular buffer).
- **Accesses:** RAM: `memcpy` of chunks (word copies when aligned, else bytes, library-dependent), source in flash or
  RAM, destination a RAM staging buffer of `tx_cache.length`; the address check is register arithmetic only. The
  hardware then reads or writes the buffer (facts §1, pattern H); the CPU reads each half of a circular buffer after
  its callback, sequentially.
- **Weight:** [S] nrfx TX from flash: every byte copied once, in chunks of the cache length; SAADC: one buffer swap
  per buffer of samples; Cube circular RX: the application reads each byte once per pass.
- **Time:** the hardware fills buffers at the peripheral's rate; the CPU must swap before the second fills.
- **Working set:** staging buffer (user-sized) plus the two halves (e.g. 2 x N samples).
- **Notes:** on nRF a pointer into flash given to EasyDMA is an error the driver avoids by copying; STM32's GPDMA reads
  flash directly, so Cube has no bounce copy.

### H14 Code written to memory at run time, then executed
Firmware writes instructions into RAM (or into a peripheral's instruction memory) and executes them: copied code,
code generated per call site, and code relocated on load.
- **Where:** pico-sdk `src/rp2_common/hardware_irq/irq.c:405-470` with `irq_handler_chain.S:33-47` (a shared
  interrupt's handlers chained as 3-instruction slots in RAM: `ldr r0, [pc, #4]; blx r0; b next`, the halfwords
  computed and stored by `irq_add_shared_handler`, entered from the RAM vector table); `hardware_flash/flash.c:40-63`
  (256 bytes of boot2 copied from flash to a RAM array, then called); `pico_crt0/crt0.S:508-517` (boot2 copied to
  the stack and called there); `hardware_pio/pio.c:155-172` (a PIO program written into the PIO's instruction
  memory, jump targets relocated by the load offset); `pico_runtime_init/runtime_init.c:212-224` and
  `hardware_irq/irq.c:166-168` (vector table copied to RAM, handler words stored into it).
- **Accesses:** RAM halfword stores of instructions, then instruction fetches from those addresses; the slot's
  `ldr` reads the handler address from the slot itself (data load from code in RAM). Per shared interrupt: the vector
  is a RAM load, each slot 3 fetches and one literal load. PIO: 16-bit register writes, one per instruction.
- **Weight:** [S] written once at set-up (per handler added, per program loaded); executed per interrupt of a
  shared line (one slot per handler) and per flash operation (boot2).
- **Time:** none.
- **Working set:** 8 bytes per slot (`PICO_MAX_SHARED_IRQ_HANDLERS` slots), 256 bytes boot2, up to 32 PIO
  instructions, a vector table of 48-68 words.
- **Notes:** a store into a range that is then executed: whatever models instruction fetch must see the new
  halfwords. RP2040 is Cortex-M0+; the same code runs on RP2350 (M33 and RISC-V encodings, `irq.c:426-431`).

### H15 Code placed in RAM
Functions are linked into a RAM section and copied there at start-up, either because they must run while the flash
is unavailable (erase, program, cache off) or because they must run fast or at a fixed timing.
- **Where:** pico-sdk `hardware_flash/flash.c:44-376` (15 `__no_inline_not_in_flash_func`, e.g. `flash_range_erase`
  `:214-238`: no flash access between `connect_internal_flash` and `flash_enable_xip_via_boot2`),
  `hardware_spi/spi.c:84-203` (6 blocking transfer loops), 42 such functions in the tree; mcuxsdk-core
  `drivers/wdog32/fsl_wdog32.h:206-395` (`AT_QUICKACCESS_SECTION_CODE`: the unlock and reconfiguration sequence must
  finish within the watchdog's configuration window, `fsl_wdog32.c:175-200`), `drivers/flash_k4/fsl_k4_flash.c:21-27`;
  mspm0-sdk `source/ti/driverlib/dl_flashctl.c:53-80` (`RAMFUNC`: start the flash command and poll `STATCMD` from
  RAM); esp-idf `components/esp_hw_support/linker.lf` (functions marked `noflash`), 519 `IRAM_ATTR` functions in 88
  files of `esp_hw_support`, `components/hal/linker.lf` (`mmu_hal`, `cache_hal` in IRAM), the interrupt dispatcher
  `intr_alloc.c:535`; stm32cubeu5 `Inc/stm32u5xx_hal_def.h:175-205` (`__RAM_FUNC` defined, used by no HAL source).
- **Accesses:** instruction fetches from RAM; their data accesses are ordinary (registers of the flash controller,
  the stack). While flash is disconnected, no access may go to flash, including literal pools and constant tables.
- **Weight:** [S] pico, NXP, MSPM0, Cube: only flash operations and watchdog configuration, rare. ESP: every
  interrupt handler registered IRAM-safe and its callees, critical-section code, clock code: a large share of
  instruction fetches in an interrupt-heavy ESP program; needs [M] (no ESP run in reach).
- **Time:** NXP's watchdog sequence is timed in bus clocks; flash operations take milliseconds, polled.
- **Working set:** pico 1-4 KB of `.time_critical` [E]; ESP IRAM tens of KB [E]; others under 1 KB.
- **Notes:** `PICO_COPY_TO_RAM` (crt0.S:599-603) runs the whole program from RAM.

### H16 Start-up copy and zero fill
Reset code copies initialized data (and, on pico, RAM code and per-core scratch regions) from flash to RAM word by
word and zeroes `.bss`.
- **Where:** stm32cubeu5 `Drivers/CMSIS/Device/ST/STM32U5xx/Source/Templates/gcc/startup_stm32u585xx.s:68-92`;
  pico-sdk `src/rp2_common/pico_crt0/crt0.S:524-545` (table-driven), `:570-584` (`data_cpy`), `:592-620` (table:
  `.data`, `scratch_x`, `scratch_y`, optionally `.text` and boot2).
- **Accesses:** flash 32-bit loads sequential, RAM 32-bit stores sequential, one word per iteration (pico
  `ldm r1!, {r0}` / `stm r2!, {r0}`, single registers); Cube reloads `_sidata` from the literal pool every
  iteration (a flash load besides the data load); zero fill one word store per iteration.
- **Weight:** [S] once per reset: `.data` size in word copies plus `.bss` size in word stores.
- **Time:** none.
- **Working set:** `.data` + `.bss` (program-sized; KB to tens of KB).
- **Notes:** outside the measurement window after start-up, but it is what a short run sees first.

### H17 Programming flash as stores
Firmware writes data into flash either by plain stores of consecutive words to the flash address (the controller
latches them), or by writing the data into the controller's data registers and a command, then polling.
- **Where:** stm32cubeu5 `Src/stm32u5xx_hal_flash.c:783-812` (quad-word: 4 word stores to the target address with
  interrupts masked), `:823-849` (burst: 32 words), `:723-735` (poll `BSY`/`WDW` with tick timeout); mspm0-sdk
  `dl_flashctl.c:765-797` (per 64 bits: unprotect sector, write `CMDDATA`, address, execute from RAM, poll),
  `:373-383`.
- **Accesses:** Cube: RAM word loads, flash-address word stores, sequential, 4 or 32 per operation; then status
  polls (facts §1, pattern A). MSPM0: register writes (2-4 per 64 bits) and polls.
- **Weight:** [S] per 16 (Cube) or 8 (MSPM0) bytes programmed; rare in steady state, frequent in loggers and
  MCUboot's swap.
- **Time:** completion polled with a tick timeout (Cube) or unbounded (MSPM0).
- **Working set:** the data written.
- **Notes:** a store to the flash address range that is not an error and changes what later loads return.

### H18 Arithmetic done by a peripheral
Firmware performs a division or a math function by writing operands to registers and reading results: on RP2040
every C integer division goes through the SIO divider; MSPM0's MATHACL does division, trig, and square roots.
- **Where:** pico-sdk `src/rp2_common/pico_divider/divider_hardware.S:103-125` (`__aeabi_idiv`: read `DIV_CSR`
  dirty flag, store dividend and divisor, wait 8 cycles by branches (`:45-53`), load remainder and quotient),
  `hardware_divider/include/hardware/divider.h:110-173`; mspm0-sdk `dl_mathacl.h:398-440` (`OP1`, `OP2`, `RES1`,
  `RES2`), `:504-507` (poll `STATUS.BUSY`).
- **Accesses:** register: 2 word stores and 2-3 word loads per division (pico), constant offsets from one base;
  MATHACL 2 stores, a poll, 1-2 loads.
- **Weight:** [S] per division in the program, inserted by the compiler on RP2040; needs [M] for a share (it scales
  with the program's divisions, not its I/O).
- **Time:** pico reads the result after a fixed count of 8 CPU cycles without polling: correct only if the result
  is ready by then in CPU cycles.
- **Working set:** 5 registers.
- **Notes:** RP2350 (M33) uses the core's divide instruction; this is RP2040 only.

### H19 Indirect register window
Registers of an internal analog block are reached through one control register: write the address (and data),
poll busy, read the value from the same register.
- **Where:** esp-idf `components/esp_hal_regi2c/esp32c6/regi2c_impl.c:112-180` (`_regi2c_impl_read`,
  `_write`, `_write_mask`).
- **Accesses:** register: poll busy (read), one 32-bit write of a command word, poll busy again, one read; a masked
  write is a read transaction then a write transaction.
- **Weight:** [S] per analog register access at clock and PLL configuration (`ESP_REGI2C_CTRL_FUNC_IN_IRAM`); rare.
- **Time:** each transaction waits on a busy flag.
- **Working set:** 2 registers.
- **Notes:** reported, not weighted (one project).

### H20 Write, then read back the same register
A driver writes a register and immediately reads it back, discarding the value, to make sure the write took effect
before the next step (clearing an event before returning from the interrupt, a clock enable before using the
peripheral).
- **Where:** nrfx `hal/nrf_common.h:250-256` (`nrf_event_readback`), `hal/nrf_uarte.h:876-879` (event clear: write
  0, read back); stm32cubeu5 `Inc/stm32u5xx_hal_rcc.h:874-880` (`SET_BIT` then `READ_BIT` into a `volatile` local),
  111 clock-enable macros of this form.
- **Accesses:** register write then read at the same address; Cube stores the read value into a stack slot
  (`__IO uint32_t tmpreg`).
- **Weight:** [S] nrfx per event cleared (one or more per interrupt); Cube per clock enable (start-up).
- **Time:** none.
- **Working set:** one register.
- **Notes:** the read's purpose is ordering; firmware does not depend on its value.

### H21 Event scan, one register per event
An interrupt handler tests a list of event registers, each a separate word, and clears those that are set.
- **Where:** nrfx `haly/nrfy_uarte.h:694-724` (12 events per UARTE interrupt); mspm0-sdk `dl_timer.h:4137-4141` (the
  opposite form: one `IIDX` read returns the index of the highest pending interrupt and clears it).
- **Accesses:** nrfx: 12 register reads at consecutive word addresses, a write of 0 and a read-back (H20) per set
  event. MSPM0: one read with a side effect, then a branch on the value.
- **Weight:** [S] per interrupt: 12 reads (nrfx), 1 read (MSPM0).
- **Time:** none.
- **Working set:** 12 words; 1 word.
- **Notes:** this is facts §1, pattern C (status re-read in ISR) in its nRF and MSPM0 forms; listed for the
  per-register layout and the read-to-clear index.

### H22 Per-pin flag tables and set-bit iteration
A driver keeps one halfword of flags per pin in RAM, updated by read-modify-write, and iterates the set bits of a
latched mask by count-trailing-zeros and clear.
- **Where:** nrfx `drivers/src/nrfx_gpiote.c:312-807` (`pin_flags[]`, `|=` and `&=`), `:1419-1440` (latch words,
  `NRF_CTZ` loop); pico-sdk `hardware_pio/pio.c:64-171` (`_used_instruction_space` bitmask per PIO); stm32cubeu5
  `hal_gpio.c:217` (loop over the bits of a pin mask).
- **Accesses:** RAM halfword read-modify-write at an index computed from the pin number (random within a small
  table); per set bit one table lookup.
- **Weight:** [S] per edge interrupt: one table read per set latch bit (facts §1, pattern I at the register side).
- **Time:** none.
- **Working set:** 2 bytes x pins (up to 48-96 pins).
- **Notes:** -

### H23 Peripheral state saved to RAM and restored around low power
Before a low-power mode that loses peripheral state, the driver copies a peripheral's configuration registers into a
RAM struct and writes them back on wake.
- **Where:** mspm0-sdk `dl_uart.c:229-280` (`DL_UART_Main_saveConfiguration`, `restoreConfiguration`: 11 registers
  each way), 8 driverlib files with such pairs; esp-idf `components/esp_hw_support/sleep_retention.c:174-180`
  (done by a register-DMA chain in hardware, not by the CPU).
- **Accesses:** register 32-bit reads with RAM word stores, sequential within the struct; then the reverse.
- **Weight:** [S] per sleep entry and exit: 2 x 11 accesses per UART.
- **Time:** per low-power cycle; its rate is the application's.
- **Working set:** 44-64 bytes per peripheral.
- **Notes:** -

## Properties of an access that distinguish these programs
- **Target class:** RAM, flash (constant tables, literal pools, start-up source, flash programming by stores),
  peripheral register, register alias (H8), peripheral instruction memory (H14), and the class decided per call at
  one site (H12).
- **Width as meaning:** 8- and 16-bit stores to a 32-bit register push 1 or 2 bytes (H5, Cube); on ESP any narrower
  access is wrong. Handles mix 8-, 16-, and 32-bit fields (H1, H11).
- **Alignment:** word accesses to caller-chosen byte buffers, unaligned when the caller's buffer is (H4).
- **Address formation:** a base loaded from a handle plus a constant offset (H1, H6), an index into a register array
  (`AFR[]`, `EXTICR[]`), an address loaded from a RAM record (H9, H12), a base plus a 16-bit link (H11).
- **Read-modify-write:** plain (H6), exclusive and retried (H7), via aliases without a read (H8), on bitfields in
  RAM descriptors (H11), on handle counters per item (H1).
- **Reads with effects and ordering reads:** read to claim a lock (H7), read to clear an interrupt index (H21), a
  read only to order a write (H20).
- **Code as data:** instructions stored then fetched (H14); code that must run while flash is unavailable (H15); a
  literal load from code in RAM (H14).
- **Cycle-exact assumptions:** RP2040's divider read after 8 cycles (H18), NXP's watchdog window (H15), ESP's
  spin-lock timeout in cycles (H7).
- **`volatile` RAM:** handle counters and states, NXP's RAM TCDs, Cube's `__IO` locals (`hal_hash.c:1838`,
  `hal_rcc.h:875`): memory accesses the compiler must keep at any optimization level.

## Patterns significant in one project alone
The share taken as significant: a pattern on a path the project runs per interrupt, per item, or per C operator,
rather than at set-up, so that it can be a few per cent of the project's accesses [E].
- **ESP-IDF, H15 (IRAM):** 519 IRAM functions in `esp_hw_support` alone, and every IRAM-safe interrupt path; a large
  share of an ESP program's instruction fetches come from RAM. Needs [M] on an ESP target (none in reach).
- **pico-sdk, H18 (hardware divider):** every integer division on RP2040 is 4-5 register accesses; division-heavy
  code (formatting, scaling) makes it a visible share. Needs [M].
- **pico-sdk, H14 (code written at run time):** every shared interrupt executes code written by the SDK at run time.
- **STM32Cube, H1 with `volatile` handle fields and `-O0` examples:** per byte several RAM handle accesses; the
  examples' `-O0` build (facts §5) adds stack traffic for every local.
- **nrfx, H13 (bounce copy):** every transmit of a constant string goes through a RAM copy.

## Not read
- MSPM0 start-up and device files: outside `source/ti/driverlib` (the brief's limit).
- NXP and nrfx start-up code: in device packs and the nRF MDK, not in the pinned trees' driver directories.
- ESP-IDF's start-up and drivers above the hal (except `gdma_link.c` for the descriptors' use); its assembly and
  instruction-level behavior on Xtensa and RISC-V.
- No weight here is [M]: none of these projects runs on the `mps2-an505` model.
