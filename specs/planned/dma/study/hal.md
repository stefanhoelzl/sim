# Study: hal

Status: reader's notes, input to the report

Marks as in [dma-profile.md](../dma-profile.md#weights): **[S]** bounded by source (a constant, an example's
configuration), **[E]** estimate with its derivation, "needs [M]" where neither bounds it. Paths are relative to each
project's tree at its pin. A transfer is one programmed block (one start or one list node); a unit is one beat. For
DMA2D a unit is one pixel, and bytes per unit count the destination's bytes, so that a copy, a blend, and a channel's
beat weigh alike; the input bytes stand beside them. A HAL has no single deployment: STM32CubeU5, ESP-IDF, and MSPM0
take the mean of examples named in [Each program's steady state](#each-programs-steady-state); MCUXpresso, nrfx, and
pico-sdk carry no example in their trees and take one configuration each, marked **[E]**.

| Suite | Commit | Subsystems read |
|---|---|---|
| stm32cubeu5 | d88042df24f16799957c24f00c2b234c9e306188 (v1.9.0) | `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_hal_dma.c`, `stm32u5xx_hal_dma_ex.c`, `stm32u5xx_hal_dma2d.c`, `stm32u5xx_hal_uart.c`, `stm32u5xx_hal_uart_ex.c`, `stm32u5xx_hal_spi.c`, `stm32u5xx_hal_adc.c`, `stm32u5xx_hal_sai.c` (their DMA paths); `Drivers/BSP/B-U585I-IOT02A/b_u585i_iot02a_audio.c`; `Utilities/lpbam`; `Projects/NUCLEO-U575ZI-Q/Examples/{DMA,UART,ADC,DAC,SPI,I2C}` (the `*DMA*` examples), `Projects/NUCLEO-U575ZI-Q/Examples_LL/DMA`, `Projects/NUCLEO-U575ZI-Q/Applications/LPBAM/LPBAM_LPUART_TransmitReceive`; `Projects/STM32U575I-EV/Examples/{DMA,DMA2D,SAI/SAI_AudioPlay}`; `Projects/STM32U5x9J-DK/Examples/DSI`; `Projects/B-U585I-IOT02A/Examples/BSP/Src/audio_record.c`; a search of `Projects` for DMA2D calls and for buffer sections |
| mcuxsdk-core | c6f4223f45fdab59509f25ee3ea63a71bd29d8aa (release/26.09.00) | `drivers/edma/fsl_edma.c`, `drivers/lpc_dma/fsl_dma.c`, `drivers/lpuart/fsl_lpuart_edma.c`, `drivers/lpspi/fsl_lpspi_edma.c`, `drivers/sai/fsl_sai_edma.c`, `drivers/sai/fsl_sai.h` |
| nrfx | 5822caf07442042310103c391dd91cbcaaaa1beb (v4.7.1) | `drivers/src/nrfx_uarte.c`, `nrfx_saadc.c`, `nrfx_pwm.c`, `nrfx_i2s.c`, `nrfx_spim.c`, `nrfx_twim.c`, `nrfx_pdm.c`; `drivers/include/nrfx_pwm.h`; `hal/nrf_common.h` |
| pico-sdk | 079c6f39023649b154152db30f1d781e884879bc (2.3.1) | `src/rp2_common/hardware_dma`, `src/rp2_common/pico_cyw43_driver/cyw43_bus_pio_spi.c`, `src/rp2_common/pico_sha256/sha256.c`; a search of `src` and `test` for DMA users |
| esp-idf | 051e4c4eb20346e043cdd47bc388fde75ff8af63 (v6.1.1) | `components/esp_driver_dma/src/gdma_link.c`, `esp_dma_utils.c`; `components/esp_adc/adc_continuous.c`; `components/esp_driver_i2s/i2s_common.c` and its `include/driver/i2s_common.h`; `components/esp_driver_spi/src/gpspi/{spi_master.c,spi_common.c}`; `components/esp_driver_uart/src/uhci.c`; `components/soc/*/include/soc/soc_caps.h` (ADC bytes per conversion); `examples/peripherals/adc/continuous_read`, `examples/peripherals/i2s/i2s_basic/i2s_std` |
| mspm0-sdk | e6793f41ce464fe78f03f100e715d5e30b43f25a (mspm0_sdk_2_11_00_07) | `source/ti/driverlib/dl_dma.{c,h}`; `examples/nortos/LP_MSPM0G3507/driverlib/{dma_block_transfer,dma_fill_data,dma_table_transfer,adc12_max_freq_dma,dac12_dma_sampletimegen,uart_tx_console_multibyte_repeated_fifo_dma}` |

Absent from the trees:
- STM32CubeU5's BSP of the boards with a display (`Drivers/BSP/STM32U575I-EV`, `STM32U5x9J-DK`, `STM32U5G9J-DK2`
  are empty), so the LCD drivers behind `BSP_LCD_FillRGBRect` and `UTIL_LCD_FillRect` are not read; `Utilities/lcd`
  calls no DMA2D. No Cube example uses DMA2D's register-to-memory fill, its pixel format conversion, or a CLUT load (a
  search of `Projects`, `Middlewares`, and `Utilities` for `DMA2D_R2M`, `DMA2D_M2M_PFC`, and the CLUT calls is empty).
  Only three examples call DMA2D at all (H13, H14).
- MCUXpresso's core repository holds drivers only, no boards and no examples; nrfx holds drivers only; pico-sdk's
  examples (`pico-examples`) are a separate repository, so the control-channel pattern (a channel that reprograms
  another from a list in RAM) has no user in the pinned tree: pico-sdk calls neither `channel_config_set_chain_to`
  nor the DMA pacing timers outside `hardware_dma/include/hardware/dma.h` and two tests.
- ESP-IDF's DMA code is in `components/esp_driver_dma` and `components/esp_hal_dma` at this pin, not in
  `components/esp_hw_support/dma` and `components/hal` as the brief names them.

## Patterns

### H1 Memory-to-memory block started by software, waited for on a RAM flag
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/DMA/DMA_FLASHToRAM/Src/main.c:51-63, 141-157, 277-289`;
  `Projects/STM32U575I-EV/Examples/DMA/DMA_RepeatedBlock/Src/main.c:231, 448-472`; the HAL path
  `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_hal_dma.c:525-595` (start), `:1587-1610` (addresses and count),
  `:897-1130` (interrupt). mspm0-sdk `examples/nortos/LP_MSPM0G3507/driverlib/dma_block_transfer/dma_block_transfer.c:35-41, 61-73`;
  `source/ti/driverlib/dl_dma.h:772-775, 908-911`. pico-sdk `src/rp2_common/hardware_dma/include/hardware/dma.h:640-647, 715-717, 940-944`.
- **What firmware and the DMA do:** firmware writes source, destination, count, and enable, then software-requests the
  block; the DMA copies it; the transfer-complete interrupt's callback sets a RAM flag that `main` spins on (Cube) or
  waits for with `WFE` (MSPM0); then firmware compares the buffers once.
- **Endpoints:** flash to SRAM (Cube's constant table), SRAM to SRAM; Cube's repeated-block variant gathers and
  scatters 16-byte blocks with address offsets per block (`DMA_RepeatedBlock/Inc/main.h:62-70`).
- **Pacing:** memory to memory, software request.
- **Transfers per second, units, bytes [S]:** once after start-up; 32 words of 4 B (Cube, `DMA_FLASHToRAM/Inc/main.h:62`),
  16 words (MSPM0, `dma_block_transfer.c:35`).
- **Core accesses while it runs:** none to the buffers; the spin reads the flag in RAM, one read per loop pass
  (`DMA_FLASHToRAM/Src/main.c:148`).
- **Start and finish [S]:** Cube `HAL_DMA_Start_IT` 3 reads and 6 writes (`CBR1` read-modify-write, `CFCR`, `CSAR`,
  `CDAR`, `CCR` interrupt enables read-modify-write, `CCR` enable read-modify-write), one more of each when a
  half-transfer callback is set; its interrupt reads the global flag and `CSR` once per flag (7), `CCR` once, `CLLR`
  and `CBR1` once or twice, and writes `CFCR`: about 11 reads and 1 write. MSPM0: 3 writes and 2 read-modify-writes.
  Instructions **[E]**: 60-90 to start, 120-180 for the Cube interrupt path, from the counted C.
- **Completion observed by:** the transfer-complete interrupt, then a RAM flag.
- **Mode:** single. **Widths:** equal. **Buffers lie:** static; the Cube source is a `const` table in flash.
- **Channels at once:** one.
- **Polled form:** yes: `HAL_DMA_PollForTransfer` reads `CSR` once per loop pass for `IDLEF` (or `HTF`) and the tick,
  then writes `CFCR` (`stm32u5xx_hal_dma.c:725-895`), and refuses circular lists (`:744-749`); Cube's
  `DMA_Trigger` example uses it (`STM32U575I-EV/Examples/DMA/DMA_Trigger/Src/main.c:357`). pico-sdk's
  `dma_channel_wait_for_finish_blocking` reads the channel's `CTRL` for `BUSY` once per loop pass (`dma.h:940-944`).
- **Notes:** the examples stop after the check and toggle an LED every 250 ms; no steady state.

### H2 Source and destination widths that differ, and byte exchange
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/DMA/DMA_DataHandling/Src/main.c:38-63, 140-151, 422-434, 511-532, 572-593, 633-655, 696-717`;
  `Drivers/BSP/B-U585I-IOT02A/b_u585i_iot02a_audio.c:1186-1205` (unpack, the upper half of the filter's data word).
  pico-sdk `src/rp2_common/pico_cyw43_driver/cyw43_bus_pio_spi.c:264-275` (byte swap on both channels),
  `src/rp2_common/pico_sha256/sha256.c:49-54` (byte units into a word register).
  mspm0-sdk `dma_table_transfer/ti_msp_dl_config.c:100-106` (64-bit source, 32-bit destination),
  `adc12_max_freq_dma/adc12_max_freq_dma.c:35-51` (two 16-bit results per 32-bit beat).
- **What firmware and the DMA do:** Cube's example runs seven 8-unit blocks, one per data handling setting: byte to
  half-word with zero padding and with sign extension, half-word to byte keeping the low or the high byte, word with
  bytes exchanged in the source, and exchange of bytes or half-words in the destination; it checks each result.
  pico's Wi-Fi bus swaps the bytes of every word moved to and from the PIO FIFOs.
- **Endpoints:** SRAM to SRAM (Cube), memory to a PIO FIFO and back (pico), a filter's data register to SRAM (Cube audio).
- **Pacing:** software request (Cube); PIO DREQ (pico); SHA-256 DREQ (pico); ADC FIFO (MSPM0).
- **Transfers per second, units, bytes [S]:** Cube once, 8 units of 1, 2, or 4 B; pico per Wi-Fi bus transaction (H10).
- **Core accesses while it runs:** none.
- **Start and finish:** as H1 plus `HAL_DMAEx_ConfigDataHandling` (`stm32u5xx_hal_dma_ex.c:3258-3297`, one
  `CTR1` read-modify-write).
- **Completion observed by:** interrupt and RAM flag (Cube); `BUSY` poll (pico).
- **Mode:** single. **Widths:** the point of the pattern: padding, sign extension, truncation, byte and half-word
  exchange; a plain copy does not reproduce any of them.
- **Buffers lie:** `__ALIGNED(32)` statics (Cube); the caller's buffers (pico). **Channels at once:** one; two in pico.
- **Polled form:** pico's is the only form. **Notes:** none.

### H3 Linked list of nodes built in RAM before the start
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/DMA/DMA_LinkedList/Src/linked_list.c:28-31, 91-138`,
  `main.c:122-138`; `Examples_LL/DMA/DMA_LinkedList/Src/main.c:35, 173-300`; the HAL
  `stm32u5xx_hal_dma_ex.c:3713-3940` (node build), `:883-960` (`HAL_DMAEx_List_Start_IT`). mcuxsdk-core
  `drivers/lpc_dma/fsl_dma.c:64-81` (the descriptor table), `:128-144` (its base register), `:269-348`
  (descriptor set-up), `:737-760` (load the head), `:794-810` (three linked descriptors). esp-idf
  `components/esp_driver_dma/src/gdma_link.c:146-260` (mount buffers into items, set the owner bit to the DMA).
- **What firmware and the DMA do:** firmware fills each node (Cube: up to 8 words: `CTR1`, `CTR2`, `CBR1`, `CSAR`,
  `CDAR`, `CTR3`, `CBR2`, `CLLR`) and links them, then writes the head address and enables the channel; the DMA loads
  each node's registers from RAM in turn. Cube's peripheral drivers also write the head node's count, source, and
  destination in RAM before each start (`stm32u5xx_hal_uart.c:1492-1495, 3638-3643`, `stm32u5xx_hal_adc.c:2520-2524`,
  `stm32u5xx_hal_sai.c:1580-1586`, `stm32u5xx_hal_spi.c:2563, 2628`).
- **Endpoints:** the nodes are plain memory the DMA reads; the data endpoints are those of the channel.
- **Pacing:** as the channel's (software request in the examples).
- **Transfers per second, units, bytes [S]:** Cube example once, three nodes of 8, 16, and 24 words.
- **Core accesses while it runs:** none: every node is written before the start.
- **Start and finish [S]:** node build per node about 8 RAM writes and 150-300 instructions **[E]**; start 3-4 reads
  and 4-5 writes (`CCR` read, interrupt enables read-modify-write, `CLBAR`, `CLLR`, enable read-modify-write).
- **Completion observed by:** the interrupt of the last node (`DMA_TCEM_LAST_LL_ITEM_TRANSFER`) and a RAM flag.
- **Mode:** linked list; circular when the last node points to the first (H6, H7, H8, H9).
- **Widths:** equal. **Buffers lie:** static; LPC's descriptor table aligned and in a non-cacheable section
  (`fsl_dma.c:64-77`); ESP's items in DMA-capable internal RAM (`gdma_link.c:78-97`).
- **Channels at once:** one. **Polled form:** `HAL_DMA_PollForTransfer` on a list that is not circular.
- **Notes:** the descriptors are data the DMA reads, so a transfer's source range includes RAM the core wrote just
  before.

### H4 Descriptors in RAM written by the core while the channel runs
- **Where:** mcuxsdk-core `drivers/edma/fsl_edma.c:1160-1296` (submit into the TCD queue), `:1299-1340` (start),
  `:1415-1520` (interrupt: release finished TCDs), `:88-117` (install a TCD into the registers);
  `drivers/sai/fsl_sai_edma.c:184-207, 424-514` (four TCDs, `drivers/sai/fsl_sai.h:226-228`). esp-idf
  `components/esp_driver_uart/src/uhci.c:115-160, 315-403` (continuous receive re-mounts the items from the callback).
- **What firmware and the DMA do:** eDMA: each submit writes a whole TCD (8 fields) into a ring of four in RAM, then
  sets the previous TCD's scatter-gather enable and link address, both in RAM, while the channel may be running that
  TCD; it then reads the channel's `CSR` and `DLAST_SGA` to learn whether the engine already loaded the previous TCD,
  and if so links the registers too or installs the new TCD whole. ESP: the receive callback re-arms the item chain
  and restarts the channel.
- **Endpoints:** TCDs in RAM; the data endpoints are the SAI's data register and the caller's buffers.
- **Pacing:** the peripheral's (SAI frame clock, UART).
- **Transfers per second, units, bytes [E]:** one TCD per audio buffer: at 48 kHz stereo 16-bit and 1 024-byte
  buffers, 187.5 TCDs per second, 256 units of 4 B. No example states it.
- **Core accesses while it runs:** per transfer about 10 RAM writes into the new TCD and the previous one, and 2-4
  reads of the live TCD registers (`fsl_edma.c:1205-1278`); none per unit.
- **Start and finish [S]:** submit as above plus `EDMA_InstallTCD`'s 13 register writes when the queue was empty;
  start one `SERQ` write after an `ERQ` and `CSR` read (`:1316-1330`); the interrupt reads `DLAST_SGA` and `CSR`,
  writes `CINT` and `CDNE`.
- **Completion observed by:** the major-loop interrupt per TCD.
- **Mode:** linked list (scatter-gather), descriptors appended while running.
- **Widths:** equal. **Buffers lie:** TCD pool 32-byte aligned (`fsl_edma.c:92`), in the handle (SAI).
- **Channels at once:** one per direction. **Polled form:** no.
- **Notes:** the pattern is the one the milestone asks about: list descriptors in RAM that the core writes while the
  channel runs, and a race the driver resolves by reading the channel's registers.

### H5 Next buffer queued in a double-buffered pointer register while the current one fills
- **Where:** nrfx `drivers/src/nrfx_uarte.c:1305-1350` (`rx_buffer_set`: the second buffer goes into `RXD.PTR` and
  `RXD.MAXCNT` while the first fills, with the `ENDRX` to `STARTRX` short), `:342-353` (`RXSTARTED`);
  `nrfx_saadc.c:616-660, 917-940` (secondary buffer latched on `STARTED`); `nrfx_i2s.c:368-412` (next buffers on
  `RXPTRUPD` and `TXPTRUPD`); `nrfx_pdm.c:254-305`.
- **What firmware and the DMA do:** EasyDMA latches the pointer and length at each start; firmware writes the next
  buffer's pointer into the same registers as soon as the start event fires, so the next block begins without the core.
- **Endpoints:** the peripheral's FIFO or sample to RAM, RAM to I2S.
- **Pacing:** UART RX, SAADC's internal timer, I2S and PDM frame clocks.
- **Transfers per second, units, bytes [E]:** SAADC with internal timer CC 2 000 at 16 MHz: 8 000 samples per second
  of 2 B, in buffers set by the application; UARTE at 115 200 baud up to 11 520 units of 1 B per second. No source in
  nrfx bounds a buffer size.
- **Core accesses while it runs:** 2 register writes per transfer, before the current one ends; none to the buffers.
- **Start and finish [E]:** 2-4 register writes and an event clear per buffer; the end reads `RXD.AMOUNT` (H7).
- **Completion observed by:** the `END`/`ENDRX` event's interrupt; blocking modes poll the event (SAADC
  `nrfx_saadc.c:752`).
- **Mode:** double buffer. **Widths:** equal (SAADC 16-bit). **Buffers lie:** RAM only (H16); PDM word aligned.
- **Channels at once:** one per peripheral. **Polled form:** SAADC blocking mode polls `END`.
- **Notes:** the ST equivalent is a two-node circular list; nrfx needs no descriptor in RAM.

### H6 Circular peripheral-to-memory ring with half and full interrupts
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/ADC/ADC_DMA_Transfer/Src/main.c:63-65, 105-131, 233-248, 385-398`,
  `linked_list.c:59-84`, `stm32u5xx_hal_msp.c:99-100`; `Drivers/BSP/B-U585I-IOT02A/b_u585i_iot02a_audio.c:440-460, 1148-1240`
  with `Projects/B-U585I-IOT02A/Examples/BSP/Src/audio_record.c:33-35, 70, 109-111, 124-137`. esp-idf
  `components/esp_adc/adc_continuous.c:59, 65-115, 170-241` with
  `examples/peripherals/adc/continuous_read/main/continuous_read_main.c:28, 102-108, 170`;
  `components/esp_driver_i2s/i2s_common.c:819, 1642-1694`.
- **What firmware and the DMA do:** one circular node (Cube) or a ring of descriptors (ESP: five buffers of one frame)
  takes each conversion from the data register into the next word of the buffer; the half and full interrupts (Cube)
  or each buffer's end-of-frame interrupt (ESP) tell firmware a half is complete. Cube's ADC example's callbacks are
  empty; ESP's interrupt copies the finished frame into a byte ring buffer, from which a task reads 256 B.
- **Endpoints:** a data register (`ADC4->DR`, the filter's data register, the I2S FIFO) to RAM.
- **Pacing:** ADC continuous conversion; a digital filter at the audio rate; ESP's ADC controller at 20 kHz; I2S.
- **Transfers per second, units, bytes:** Cube ADC **[E]**: 4 MHz ADC clock (HSI / 4, `main.c:233`,
  `stm32u5xx_hal_msp.c:100`), 79.5 + 12.5 cycles per conversion (`main.c:247`): 43 478 units of 4 B per second,
  1 359 wraps of 32 units, 173 900 B/s. Cube audio **[S]**: 11 025 Hz, 2 B, 16 384 B ring: 22 050 B/s, 1.35 wraps per
  second. ESP ADC **[S]**: 20 000 conversions of 4 B (`soc/esp32c3/include/soc/soc_caps.h:112`), frames of 256 B:
  312.5 frames, 80 000 B/s.
- **Core accesses while it runs [S]:** Cube: none (empty callbacks; the audio callbacks only count). ESP: per frame 256
  reads of the finished buffer behind the DMA (one per byte, as `memcpy`) while the other four fill.
- **Start and finish [S]:** Cube `HAL_ADC_Start_DMA` (`stm32u5xx_hal_adc.c:2389-2581`): enable with the `ADRDY` poll,
  `CFGR1` read-modify-write, `ISR` clear, `IER` read-modify-write, three node words in RAM, the list start (H3), and
  `CR` start: about 8 reads and 9 writes, once.
- **Completion observed by:** half and full interrupts (Cube 2 718 per second, ESP 312.5 per second).
- **Mode:** circular. **Widths:** equal; the audio channel takes the upper half of a 32-bit register.
- **Buffers lie:** static (Cube); ESP's DMA buffers and descriptors on the heap with `MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA`
  (`adc_continuous.c:195, 204`).
- **Channels at once:** one; two with both microphones. **Polled form:** no.
- **Notes:** none.

### H7 Circular UART receive, position read from the remaining count
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/UART/UART_ReceptionToIdle_CircularDMA/Src/main.c:54-60, 320, 413, 440-505`,
  `linked_list.c:59-84`, `Inc/main.h:63`; the HAL `stm32u5xx_hal_uart.c:2520-2575` (idle line: read the count),
  `:3836, 3884` (full and half), `stm32u5xx_hal_uart_ex.c:888`. nrfx `drivers/src/nrfx_uarte.c:1503-1507, 1595-1625`
  (`RXD.AMOUNT`). mcuxsdk-core `drivers/lpuart/fsl_lpuart_edma.c:388-402` with `drivers/edma/fsl_edma.c:739-770`.
- **What firmware and the DMA do:** a one-node circular list moves each received byte into a 20-byte ring; at each
  idle line, half, and full event the HAL reads the remaining count (`CBR1.BNDT`), turns it into a position, and the
  callback copies the bytes from the last position to the new one into a second buffer, then echoes them by writing
  `TDR` with a `TXE` poll per byte.
- **Endpoints:** `USART1->RDR` to RAM. **Pacing:** UART RX at 115 200 baud (`main.c:320`).
- **Transfers per second, units, bytes [S]:** at most 11 520 units of 1 B per second, 576 wraps of 20; typed input is
  far below **[E]**.
- **Core accesses while it runs:** per event one read of the count register; per unit one read of the ring behind
  the DMA, at most 20 bytes before the DMA overwrites them.
- **Start and finish:** start as H3 plus `CR1`/`CR3` enables, once; per event the UART interrupt (`ISR`, `CR1`,
  `ICR`), the count read, and 150-400 instructions **[E]**.
- **Completion observed by:** the idle-line, half, and full interrupts, then a read of the remaining count.
- **Mode:** circular. **Widths:** equal. **Buffers lie:** static. **Channels at once:** one.
- **Polled form:** the count is readable at any time (`__HAL_DMA_GET_COUNTER`; MCUX
  `LPUART_TransferGetReceiveCountEDMA`), but the Cube HAL reads it only from its interrupt paths; nrfx's blocking
  receive polls `ENDRX` and then reads `RXD.AMOUNT` (`nrfx_uarte.c:1595-1625`).
- **Notes:** the fact base's pattern B (`BNDT` read for circular receive, [firmware.md](../../../facts/firmware.md)
  line 51) holds for the HAL too, at one read per event, not per character.

### H8 Circular memory-to-peripheral stream, the core refilling the half the DMA left
- **Where:** stm32cubeu5 `Projects/STM32U575I-EV/Examples/SAI/SAI_AudioPlay/Src/main.c:52, 150-200, 307, 372-379, 518-535`,
  `Inc/main.h:67-72`; `stm32u5xx_hal_sai.c:1524-1645`. esp-idf `components/esp_driver_i2s/i2s_common.c:839-864, 1588`,
  `include/driver/i2s_common.h:25-26`, `examples/peripherals/i2s/i2s_basic/i2s_std/main/i2s_std_example_main.c:34, 95-100, 120-121, 159-160`.
  nrfx `drivers/src/nrfx_pwm.c:401-440`, `drivers/include/nrfx_pwm.h:130-160` (sequence end events to refresh values).
  mcuxsdk-core `drivers/sai/fsl_sai_edma.c:424-514` (through H4).
- **What firmware and the DMA do:** Cube: a circular list plays a 4 096 half-word buffer into the SAI; the half and
  full callbacks set a RAM word to the half the DMA just left, `main` spins on that word, then copies 2 048 half-words
  from the audio file in flash into that half while the DMA plays the other one. ESP: the driver copies the caller's
  data into the DMA buffer the end-of-frame interrupt released. nrfx: firmware rewrites one PWM sequence in RAM while
  the PWM plays the other.
- **Endpoints:** RAM to `SAI_Block_B1->DR`, to the I2S FIFO, to the PWM's compare values.
- **Pacing:** SAI at 22 050 Hz stereo (Cube); I2S at 16 kHz (ESP); the PWM period (nrfx).
- **Transfers per second, units, bytes:** Cube **[S]**: 44 100 units of 2 B per second, 88 200 B/s, 10.8 wraps of 4 096.
  ESP **[S]**: 16 000 frames of 2 x 4 B, 128 000 B/s, descriptors of 240 frames: 66.7 per second.
- **Core accesses while it runs [S]:** Cube: 2 048 writes of 2 B per half, one per unit, ahead of the channel, within
  46 ms; ESP: 2 048 B written every 200 ms (`i2s_std_example_main.c:95-100`), a tenth of what the DMA plays.
- **Start and finish [S]:** `HAL_SAI_Transmit_DMA`: three node words in RAM, the list start, `IMR` and `CR1`
  read-modify-writes, then a poll of `SR.FLVL` until the DMA's first beats reach the FIFO (`stm32u5xx_hal_sai.c:1614-1617`).
- **Completion observed by:** half and full interrupts, then a RAM word the core spins on (`main.c:176`).
- **Mode:** circular (double buffer by halves). **Widths:** equal.
- **Buffers lie:** static (Cube); DMA-capable heap (ESP). **Channels at once:** one. **Polled form:** no.
- **Notes:** the SAI start polls a FIFO level that only the DMA changes.

### H9 Circular memory-to-peripheral table, paced by a timer, no core access
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Examples/DAC/DAC_SignalsGeneration_DMA/Src/main.c:51, 68, 324, 443-468, 528, 569`,
  `linked_list.c:59-84`. mspm0-sdk `dac12_dma_sampletimegen/dac12_dma_sampletimegen.c:36, 48-62`,
  `ti_msp_dl_config.c:95-111, 122-126`, `README.md:3-5`. nrfx `drivers/src/nrfx_pwm.c:357-400` (simple playback with loop).
- **What firmware and the DMA do:** a constant table (a sine of 128 words, of 64 half-words) goes to the DAC's data
  register one entry per trigger, forever; the core sleeps or waits for a button.
- **Endpoints:** RAM to `DAC1->DHR12R1`, to `DAC0->DATA0`.
- **Pacing:** TIM1 update at 160 MHz / 5 001 (Cube); the DAC's sample timer at 1 Msps (MSPM0).
- **Transfers per second, units, bytes [S]:** Cube 31 994 units of 4 B, 128 000 B/s, 250 blocks of 128; MSPM0
  1 000 000 units of 2 B, 2 000 000 B/s, 15 625 blocks of 64.
- **Core accesses while it runs:** none. **Start and finish:** once (H3 for Cube; 2 reads and 5 writes for MSPM0).
- **Completion observed by:** none needed. **Mode:** circular (Cube), repeated single (MSPM0).
- **Widths:** Cube word to a 12-bit right-aligned register; MSPM0 half-words.
- **Buffers lie:** a static RAM table (Cube), a `const` table in flash (MSPM0). **Channels at once:** one.
- **Polled form:** not needed. **Notes:** MSPM0's rate is the highest steady DMA rate in this study.

### H10 One peripheral transfer per message, started and finished by the driver
- **Where:** stm32cubeu5 `stm32u5xx_hal_uart.c:1440-1530`, `stm32u5xx_hal_spi.c:2433-2693`,
  `Projects/NUCLEO-U575ZI-Q/Examples/UART/UART_TwoBoards_ComDMA/Src/main.c:54-58, 142-199, 383`,
  `SPI/SPI_FullDuplex_ComDMA_Master/Src/main.c:38-45, 143-155, 378`, `I2C/I2C_TwoBoards_ComDMA/Src/main.c:158-171, 449`.
  mcuxsdk-core `drivers/lpuart/fsl_lpuart_edma.c:228-324, 448-460`, `drivers/lpspi/fsl_lpspi_edma.c:346-610`,
  `drivers/edma/fsl_edma.c:1122-1159`. nrfx `drivers/src/nrfx_spim.c:772-881`, `nrfx_twim.c:450-560`,
  `nrfx_uarte.c:650-680`. pico-sdk `src/rp2_common/pico_cyw43_driver/cyw43_bus_pio_spi.c:227-316`,
  `src/rp2_common/pico_sha256/sha256.c:44-90, 151-186`. esp-idf `components/esp_driver_spi/src/gpspi/spi_master.c:1174-1215, 1413-1425`.
  mspm0-sdk `uart_tx_console_multibyte_repeated_fifo_dma/uart_tx_console_multibyte_repeated_fifo_dma.c:35-36, 41-54, 74-84`,
  `ti_msp_dl_config.c:131-141`.
- **What firmware and the DMA do:** per message the driver programs one channel per direction for the buffer, enables
  the peripheral's DMA request, and the peripheral paces the beats; completion ends in an interrupt that sets a state
  the caller waits for.
- **Endpoints:** RAM to a data register (`TDR`, `TXDR`, `TXDATA`, a PIO FIFO, SHA-256 `WDATA`) and a data register
  to RAM (`RDR`, `RXDR`, a PIO FIFO).
- **Pacing:** UART TX/RX, SPI, I2C, PIO, SHA-256.
- **Transfers per second, units, bytes [S]:** the Cube examples once (110-150 B at 9 600 baud or 5 Mbit/s);
  MSPM0's console 1 message of 16 B per second (timer at 4 096 Hz, load 4 095); pico's Wi-Fi bus one transfer per
  bus transaction of up to a packet **[E]**.
- **Core accesses while it runs:** none to the buffers in any driver read.
- **Start and finish [S]:** Cube UART TX: `ICR` write, the channel start (H1: 3-4 reads, 6-7 writes), `CR3.DMAT`
  set with an exclusive read-modify-write: about 5 reads and 8 writes. Cube SPI full duplex: two channel starts and
  `CFG1` (3 read-modify-writes), `CR2`, `IER`, `CR1` (2 read-modify-writes), `AUTOCR` read: about 14 reads and 19 writes.
  MCUX eDMA submit without a queue: 3 reads to check the channel is idle, 8 TCD writes, 2 `CSR` read-modify-writes, then one
  `SERQ` write: about 5 reads and 11 writes. pico: 4 writes (`dma.h:640-647`), 2 for a buffer-only restart (`:669-697`).
  MSPM0: 2 reads and 5 writes.
- **Completion observed by:** Cube: interrupt, then a RAM flag spin (`SPI_FullDuplex_ComDMA_Master/Src/main.c:155`) or a
  HAL state poll (`I2C_TwoBoards_ComDMA/Src/main.c:171`); MSPM0: `WFE` on a RAM flag; pico: the `BUSY` poll
  (`cyw43_bus_pio_spi.c:280-281, 312`) and a poll of the PIO's stall flag (`:316`); nrfx blocking: a poll of `ENDTX`,
  `TXD.AMOUNT`, and `TXD.PTR` per pass (`nrfx_uarte.c:650-680`); ESP: a poll of the SPI's done flag
  (`spi_master.c:1422`).
- **Mode:** single. **Widths:** equal, except pico's byte swap (H2).
- **Buffers lie:** static, `ALIGN_32BYTES` in the Cube examples (`SPI_FullDuplex_ComDMA_Master/Src/main.c:42`);
  bounce copies where the caller's buffer is not DMA-capable (H16).
- **Channels at once:** two for full duplex (Cube SPI, pico, MCUX LPSPI with a third for the command word).
- **Polled form:** yes in pico, nrfx (blocking modes), and ESP (`spi_device_polling_end`).
- **Notes:** this is the fact base's pattern F, one channel reprogrammed per operation: 13-33 register accesses per
  message in the HALs read.

### H11 DMA writes a peripheral's configuration registers from a list in RAM
- **Where:** stm32cubeu5 `Utilities/lpbam/stm32_adv_lpbam_uart.c:420-560` (four configuration nodes, each moving one
  word from the descriptor's register table into an LPUART register: disable, clear flags, autonomous mode, enable),
  `Utilities/lpbam/stm32_adv_lpbam_uart.h:102-136`. mcuxsdk-core `drivers/lpspi/fsl_lpspi_edma.c:520-545` (a TCD that
  writes a saved command word into the LPSPI's `TCR` after the data). esp-idf `components/esp_driver_spi/src/gpspi/spi_master.c:1706-1730, 1793, 1856` (segmented transfers: a
  configuration buffer in DMA-capable RAM the DMA loads into the SPI's registers per segment).
- **What firmware and the DMA do:** firmware fills a table of register values in RAM; list nodes move them into a
  peripheral's control registers between data blocks, so a peripheral is reconfigured with no CPU.
- **Endpoints:** RAM to control registers (`CR1`, `ICR`, `AUTOCR`, `TCR`), not data registers.
- **Not this pattern:** MSPM0's table mode (`dma_table_transfer/dma_table_transfer.c:39-47`, `README.md:3-6`) writes
  each value at an address from a table of address and value pairs; its example's addresses are four SRAM words, so
  it reconfigures nothing. The mode could reach any address, a register among them, in one transfer; no example
  does.
- **Pacing:** software request or the previous node's end; LPTIM trigger in LPBAM.
- **Transfers per second, units, bytes [S]:** LPBAM: 4 single-word nodes per queue, once per scenario.
- **Core accesses while it runs:** none. **Start and finish:** as H3.
- **Completion observed by:** the queue's last node interrupt. **Mode:** linked list (LPBAM, eDMA).
- **Widths:** word.
- **Buffers lie:** in the descriptor structures (LPBAM in SRAM4, H12). **Channels at once:** one per queue.
- **Polled form:** no.
- **Notes:** the writes have side effects (a peripheral disabled and re-enabled); a model that treats the destination
  as memory misses them.

### H12 LPBAM: a chain of nodes run while the core is in Stop 2
- **Where:** stm32cubeu5 `Projects/NUCLEO-U575ZI-Q/Applications/LPBAM/LPBAM_LPUART_TransmitReceive/LPBAM/TxRx/lpbam_txrx_sendbypack_build.c:30-170`,
  `lpbam_txrx_sendbypack_config.c:215, 370-383, 447`, `lpbam_txrx_config.c:153-192`, `Core/Src/main.c:51-55, 208`,
  `Core/Inc/main.h:67-68`, `STM32CubeIDE/STM32U575ZITXQ_FLASH.ld:48`, `README.md`; `Utilities/lpbam`.
- **What firmware and the DMA do:** firmware builds a receive queue (one node of 130 B) and a transmit queue (two
  sequences, each four configuration nodes, H11, and a data node of 65 B), starts LPTIM1's PWM and both LPDMA
  channels, and enters Stop 2; each LPTIM rising edge makes the LPUART send one packet (8 B, then 4 B) from the DMA;
  the last node's interrupt wakes the core, which compares the buffers.
- **Endpoints:** SRAM4 to `LPUART1->TDR`, `RDR` to SRAM4, SRAM4 to LPUART control registers.
- **Pacing:** LPUART TX/RX paced by LPTIM1 (LSE 32 768 Hz / 641: 51.1 edges per second) at 9 600 baud.
- **Transfers per second, units, bytes [S]:** during sequence 1, 409 B/s (8 B per edge), sequence 2 204 B/s; one
  scenario per button press.
- **Core accesses while it runs:** none; the core is stopped.
- **Start and finish:** queue build about 15 nodes of 8 words in RAM; the starts as H3; one wake-up interrupt.
- **Completion observed by:** the transfer-complete interrupt waking Stop 2. **Mode:** linked list.
- **Widths:** byte data, word configuration. **Buffers lie:** the whole program's RAM is SRAM4 (`0x28000000`, 16 KB,
  `STM32U575ZITXQ_FLASH.ld:48`), retained in Stop 2 (`lpbam_txrx_config.c:153`); the demonstration places its nodes in a
  `.LPBAM_Section` in SRAM4 (`Projects/STM32U575I-EV/Demonstrations/Demo/Src/stm32u5xx_hal_msp.c:52-58`).
- **Channels at once:** two (LPDMA1, transmit and receive). **Polled form:** no; it exists for the stopped core.
- **Notes:** the nine other LPBAM applications (ADC, comparator, DAC, I2C, GPIO, LPTIM, SPI) build the same kind of
  queues; only this one is read in full.

### H13 DMA2D blend of two RGB565 images, waited for on a RAM flag
- **Where:** stm32cubeu5 `Projects/STM32U575I-EV/Examples/DMA2D/DMA2D_BlendingWithAlphaInversion/Src/main.c:157-204, 293-343, 394-420`,
  `Src/main.c:488-495` (callback sets the flag), `Inc/main.h:62-67`, `Inc/RGB565_240x130_1.h:25`; the HAL
  `stm32u5xx_hal_dma2d.c:238-300` (init), `:804-850` (blending start), `:1772-1880` (layers), `:2109-2176` (addresses
  and size), `:1543-1700` (interrupt).
- **What firmware and DMA2D do:** per loop pass firmware re-initializes DMA2D and both layers (alpha 0x32 on the
  foreground, alternately inverted), starts a blend of two 240 x 130 images from flash into SRAM at `0x20030000` with
  the interrupt, spins on a RAM flag the completion callback sets, copies the result to the display through the BSP,
  and waits 2 s.
- **Endpoints:** flash (two inputs) to SRAM. **Pacing:** memory to memory.
- **Transfers per second, units, bytes [S]:** at most 0.5 blends per second (`HAL_Delay(2000)`, `main.c:203`), 31 200
  pixels, input 2 + 2 B, output 2 B: 31 200 B/s of output, 62 400 B/s read.
- **Core accesses while it runs:** none to the buffers; the spin reads the RAM flag once per pass: about 30 000-80 000
  reads per blend **[E]** (31 200 pixels at 4-8 cycles each from flash with wait states, against a 3-4 cycle loop).
  Needs [M].
- **Start and finish [S]:** init 4 read-modify-writes; each layer 1 read-modify-write and 2-3 writes; blending start
  `NLR` read-modify-write, `OMAR`, `BGMAR`, `FGMAR`, interrupt enables and `START` (2 read-modify-writes): 3 reads and 6
  writes; the interrupt reads `ISR` and `CR`, clears the enable (read-modify-write) and `IFCR`: 3 reads and 2 writes.
- **Completion observed by:** the transfer-complete interrupt, then a RAM flag. **Mode:** single.
- **Widths:** RGB565 in, RGB565 out, with blending: not a copy. **Buffers lie:** inputs `const` in flash, output at a
  fixed SRAM address. **Channels at once:** DMA2D only. **Polled form:** `HAL_DMA2D_PollForTransfer` exists (H14).
- **Notes:** the fact base's 6 000 poll reads per blend ([firmware.md](../../../facts/firmware.md) line 50) does not
  come from this example: here the core polls a RAM word, not a register.

### H14 DMA2D copy into a frame buffer with a line offset, polled through the HAL
- **Where:** stm32cubeu5 `Projects/STM32U5x9J-DK/Examples/DSI/DSI_VideoMode_SingleBuffer/Src/main.c:50, 164-175, 293-325, 575-593`,
  `Inc/main.h:66-75`; `DSI_ULPM_DataClock/Src/main.c:383-415, 829-845` (the same copy around low-power entry); the HAL
  `stm32u5xx_hal_dma2d.c:677-711` (start), `:1415-1530` (poll).
- **What firmware and DMA2D do:** every 2 s firmware re-initializes DMA2D with an output offset of 160 pixels, copies
  a 320 x 240 ARGB8888 image from flash into the 480-pixel-wide frame buffer at `0x200D0000` that the LTDC scans, and
  waits in `HAL_DMA2D_PollForTransfer` with a 100 ms timeout.
- **Endpoints:** flash to SRAM (the displayed frame buffer). **Pacing:** memory to memory.
- **Transfers per second, units, bytes [S]:** 0.5 per second, 76 800 pixels, 4 B in and 4 B out: 153 600 B/s.
- **Core accesses while it runs:** none to the buffers; the poll reads `ISR` twice per pass and the tick once:
  about 6 000-15 000 passes per copy **[E]** (76 800 pixels at 2-4 bus cycles each, 150 000-300 000 cycles at 160 MHz,
  against a 20-25 cycle pass). Needs [M].
- **Start and finish [S]:** init 4 read-modify-writes; start `NLR` read-modify-write, `OMAR`, `FGMAR`, `CR` start
  read-modify-write: 2 reads and 4 writes; the poll's finish reads `CR` before, `FGPFCCR` and `BGPFCCR` after, and
  writes `IFCR`: 3 reads and 1 write.
- **Completion observed by:** a poll of `ISR.TCIF` (not `CR.START`).
- **Mode:** single. **Widths:** ARGB8888 to ARGB8888, with an output line offset (a 2D copy).
- **Buffers lie:** source `const` in flash, destination at a fixed SRAM address shared with the LTDC.
- **Channels at once:** DMA2D, and the LTDC reading the same buffer. **Polled form:** this is the polled form.
- **Notes:** the fact base names the DMA2D flag poll as `CR.START` with 1 200 reads per fill
  ([firmware.md](../../../facts/firmware.md) line 50); the Cube HAL polls `ISR.TCIF` (and `CTCIF` after a CLUT load),
  two reads per pass, and no Cube example runs a fill.

### H15 A channel triggered by another channel's completion
- **Where:** stm32cubeu5 `Projects/STM32U575I-EV/Examples/DMA/DMA_Trigger/Src/main.c:282-357`, `Inc/main.h:44-46`;
  `stm32u5xx_hal_dma_ex.c:3298-3342`. mcuxsdk-core `drivers/edma/fsl_edma.c:330-351` (minor and major channel link).
  pico-sdk `src/rp2_common/hardware_dma/include/hardware/dma.h:296` (chain), `:330` (ring) with
  `test/kitchen_sink/kitchen_sink.c:84-92` (ring of 8 KB, 16-bit, byte swap) and
  `test/pico_divider_test/pico_divider_nesting_test.c:62-68` (memory to memory paced by DMA timer 0).
- **What firmware and the DMA do:** Cube: channel 1 copies one 4-word burst each time channel 0 completes; firmware
  starts channel 0 eight times, each with a RAM-flag wait, then polls channel 1's completion.
- **Endpoints:** SRAM to SRAM. **Pacing:** the other channel's transfer-complete flag.
- **Transfers per second, units, bytes [S]:** once, 32 words.
- **Core accesses while it runs:** none. **Start and finish:** as H1, plus one `CTR2` write for the trigger.
- **Completion observed by:** interrupt and flag (channel 0), `HAL_DMA_PollForTransfer` (channel 1).
- **Mode:** single, two channels linked. **Widths:** equal. **Buffers lie:** static. **Channels at once:** two.
- **Polled form:** yes (`main.c:357`). **Notes:** pico's divider test uses DMA only to generate interrupts while it
  checks the divider's state saving.

### H16 Buffers limited to DMA-capable RAM, with bounce copies
- **Where:** nrfx `hal/nrf_common.h:322-340` (address check), `drivers/src/nrfx_uarte.c:748-770, 863-916` (copy into
  an internal cache buffer when the caller's is in flash), `nrfx_spim.c:780-783`, `nrfx_twim.c:450-461`,
  `nrfx_pwm.c:364, 409-410`, `nrfx_i2s.c:318-321, 388-391`, `nrfx_pdm.c:274`. esp-idf
  `components/esp_driver_spi/src/gpspi/spi_common.c:375-376, 444-470` (allocate with `MALLOC_CAP_DMA` and copy),
  `spi_master.c:1169` (copy received data back), `components/esp_driver_dma/src/esp_dma_utils.c:31-129` (split a
  receive buffer at cache-line edges). mcuxsdk-core `drivers/lpc_dma/fsl_dma.c:64-77`. stm32cubeu5 `ALIGN_32BYTES`
  in the UART and SPI examples; LPBAM in SRAM4 (H12).
- **What firmware and the DMA do:** EasyDMA reads and writes only RAM, so every nrfx driver checks the buffer address
  and copies flash data into a RAM buffer first; ESP's DMA reaches internal RAM (and PSRAM where configured), so the
  SPI driver allocates a DMA-capable bounce buffer and copies each transaction through it.
- **Endpoints, pacing, rates:** those of the channel the buffer serves; no transfer of its own.
- **Core accesses while it runs:** none; the copy happens before the start (transmit) or after the end (receive):
  one read and one write per byte.
- **Start and finish:** an address check (a few instructions); the copy when needed.
- **Completion observed by:** the channel's. **Mode:** any.
- **Buffers lie:** the subject: internal RAM, heap with a capability, aligned, or a section of its own; Cube's DMA
  reaches flash, so its examples DMA straight from `const` tables (H1, H13, H14).
- **Channels at once, polled form:** the channel's.
- **Notes:** none of the six projects DMAs into memory that code later runs from: a search of Cube's `Projects` for
  DMA starts in files that jump to an image or set the stack pointer is empty; its `.ramfunc` code (OpenBootloader) is
  copied by the startup code, not by DMA.

## Each program's steady state

Shares are bytes per second of DMA over the program's sum (transfers per second x units per transfer x bytes per
unit). A pattern with no transfer of its own (H3, H4, H5, H11, H16) rides on its channel's share, named in brackets.

| Program | Steady state | Shares |
|---|---|---|
| STM32CubeU5 | the mean of three examples, one per kind of pacing: `ADC_DMA_Transfer` (peripheral to memory, 173 900 B/s), `SAI_AudioPlay` (memory to peripheral, 88 200 B/s), `DSI_VideoMode_SingleBuffer` (2D memory to memory, 153 600 B/s); each holds one pattern | H6 0.33 [H3], H8 0.33 [H3], H14 0.33 |
| MCUXpresso | **[E]**: SAI transmit at 48 kHz stereo 16-bit through the TCD queue (192 000 B/s) and an LPUART log by eDMA (about 1 000 B/s) | H8 0.99 [H4], H10 0.01 |
| nrfx | **[E]**: SAADC in advanced mode at 8 kHz with two buffers (16 000 B/s) and UARTE receive at 115 200 baud with two buffers, typed input (about 1 000 B/s) | H6 0.94 [H5, H16], H7 0.06 [H5, H16] |
| pico-sdk | **[E]**: a Pico W moving network traffic over the CYW43 PIO bus (about 125 000 B/s at 1 Mbit/s); SHA-256 only when hashing | H10 1.0 [H2] |
| ESP-IDF | the mean of `continuous_read` (H6 1.0, 80 000 B/s) and `i2s_std` (transmit and receive at 128 000 B/s each: H8 0.5, H6 0.5) | H6 0.75 [H3, H16], H8 0.25 [H3, H16] |
| MSPM0 | the mean of the two examples with a steady state: `dac12_dma_sampletimegen` (H9 1.0, 2 000 000 B/s) and `uart_tx_console_multibyte_repeated_fifo_dma` (H10 1.0, 16 B/s) | H9 0.5, H10 0.5 |

Per example, for the report's choice of a different mean (all **[S]** unless marked):
- **STM32CubeU5:** `ADC_DMA_Transfer` H6 1.0 (173 900 B/s **[E]**); `SAI_AudioPlay` H8 1.0 (88 200 B/s);
  `DAC_SignalsGeneration_DMA` H9 1.0 (128 000 B/s); `UART_ReceptionToIdle_CircularDMA` H7 1.0 (up to 11 520 B/s, set
  by the input); BSP `audio_record` H6 1.0 (22 050 B/s); `DSI_VideoMode_SingleBuffer` H14 1.0 (153 600 B/s);
  `DMA2D_BlendingWithAlphaInversion` H13 1.0 (31 200 B/s of output; the BSP's display copy is unread);
  `LPBAM_LPUART_TransmitReceive` H12 1.0 with H11 on the same channels (409 B/s while running, once per press); the
  `DMA_*`, `*TwoBoards_ComDMA*`, and `SPI_FullDuplex_ComDMA*` examples: none (H1, H2, H3, H10, H15 run once after
  start-up, then the examples blink an LED).
- **ESP-IDF:** as in the table. **MSPM0:** `dma_block_transfer`, `dma_fill_data`, `dma_table_transfer`, and
  `adc12_max_freq_dma` run once (H1, the table mode of H11's note, H2) and then sleep: none.

DMA2D per operation (STM32CubeU5, the only project with it):

| Operation | Example | Pixels | In, bytes per pixel | Out, bytes per pixel | Rate | Wait |
|---|---|---|---|---|---|---|
| Blend, two layers, constant alpha | `DMA2D_BlendingWithAlphaInversion` | 240 x 130 = 31 200 | 2 + 2 (RGB565, flash) | 2 (RGB565) | at most 0.5 per second | interrupt, RAM flag |
| Copy with output offset 160 | `DSI_VideoMode_SingleBuffer`, `DSI_ULPM_DataClock` | 320 x 240 = 76 800 | 4 (ARGB8888, flash) | 4 | 0.5 per second | `HAL_DMA2D_PollForTransfer` on `ISR.TCIF` |
| Fill, pixel format conversion, CLUT load | none | | | | | |

## Interrupt or polled, per voting program
What each voting pattern's handler does, and what the core does until it runs. Accesses of the driver's registers only;
the exception's entry and return apart.

| Program, pattern (vote) | Form | Handler | The core meanwhile |
|---|---|---|---|
| Cube H6 (.333) | interrupt, half and full | H1's handler, about 11 R + 1 W **[S]**, 120-180 instructions **[E]**, then an empty callback (`ADC_DMA_Transfer/Src/main.c:385-398`) | `main` runs an empty loop (`:126-131`) |
| Cube H8 (.333) | interrupt, half and full | H1's, then the callback stores the half's start in a RAM word (`SAI_AudioPlay/Src/main.c:518-532`) | `main` spins on the word (`:176`), clears it, and refills that half (`:178-186`); a word set again by then is its error (`:194-198`) |
| Cube H14 (.333) | polled | none | 2 reads of `ISR` and one of the tick per pass (`stm32u5xx_hal_dma2d.c:1427-1468`), then `HAL_Delay` for 2 s (`DSI_VideoMode_SingleBuffer/Src/main.c:166-174`) |
| MCUXpresso H8, H4 (.99) | interrupt per TCD | 3 reads of the TCD (`CSR` twice, `DLAST_SGA`), a write of `CINT`, one of `CDNE` where a TCD follows **[S]** (`drivers/edma/fsl_edma.c:1415-1522`), then the SAI's callback, which frees the queue's entry and calls the application (`drivers/sai/fsl_sai_edma.c:95-131`); 150-300 instructions **[E]** | the application's, not in the tree |
| MCUXpresso H10 (.01) | interrupt | `CINT`, `CSR`, then the LPUART's DMA request off, the channel aborted, and the transmission-complete interrupt on (`drivers/lpuart/fsl_lpuart_edma.c:85-109`) | the application's, not in the tree |
| nrfx H6 (.94) | interrupt, `STARTED` and `END` | a read per event enabled and a clear per event set (`haly/nrfy_saadc.h:761-775`), then the application's handler, called for the next buffer at `STARTED` and for the filled one at `END` (`drivers/src/nrfx_saadc.c:917-1007, 1050-1110`); 100-250 instructions **[E]** | the application's, not in the tree |
| nrfx H7 (.06) | interrupt | about 8 event reads and 2-3 clears, a read of `RXD.AMOUNT` (`nrfx_uarte.c:1743-1756, 1966-2035`) | the application's, not in the tree |
| pico H10 (1.00) | polled | none | a read of the channel's `CTRL` per pass until `BUSY` clears, for each of the two channels in turn (`cyw43_bus_pio_spi.c:280-281, 312`, `dma.h:940-944`) |
| ESP H6, ADC (half of .75) | interrupt per frame | reads the end descriptor's address and the descriptors in RAM, copies the 256-byte frame into a ring buffer, and notifies the task (`adc_continuous.c:65-134`, `components/esp_hal_ana_conv/adc_hal.c:240-281`, `continuous_read_main.c:88-95`); 400-800 instructions **[E]**, the copy among them | the task blocks on the notification (`:167`); the example prints so slowly that it "barely" blocks (`:159-166`). The idle task waits for an interrupt (`components/esp_system/freertos_hooks.c:41-60`; `wfi` on RISC-V, `components/riscv/include/riscv/rv_utils.h:84`) |
| ESP H6 and H8, I2S (.25 and .25) | interrupt per descriptor | sends the finished buffer's address to a queue, and drops the oldest where it is full (`i2s_common.c:793-867`) | the task blocks on the queue (`:1629-1635, 1681-1687`) and sleeps 200 ms between its calls (`i2s_std_example_main.c:60, 100`) |
| MSPM0 H10 (.50) | interrupt | 1 read of `CPU_INT.IIDX` (`dl_uart.h:2863-2866`) and a store to a RAM flag, once for the DMA's end and once for the UART's (`uart_tx_console_multibyte_repeated_fifo_dma.c:89-101`) | `WFE` in a loop on each flag in turn (`:49-55`); `WFI` between messages (`:84`) |
| MSPM0 H9 (.50) | neither | none: the channel has no interrupt and nothing reads its state | `WFI` in a loop, for good, with sleep-on-exit enabled before it (`dac12_dma_sampletimegen.c:56-63`), a part that sim's core doesn't build ([interrupts](../../../architecture/interrupts.md#the-parts-built)); no handler runs here, so a plain `WFI` stands in |

## Properties that distinguish these programs
- **Circular streams dominate the steady state:** every program with a rate is a ring paced by a peripheral (H6, H7,
  H8, H9); start-and-wait transfers (H1, H10) run once in the examples or per message.
- **The core touches a running stream's buffer in three ways:** reads behind the DMA (H6 ESP's frame copy, H7's echo
  of at most 20 bytes), writes ahead of it (H8: one write per unit in the half just played), and descriptor writes
  while it runs (H4, eDMA's TCD queue); Cube's ADC, DAC, and audio examples touch nothing.
- **Completion goes through an interrupt that sets a RAM word the core spins on** (Cube, MSPM0 with `WFE`), or
  through a status register poll in the polled forms (`CSR.IDLEF`, `ISR.TCIF`, pico `BUSY`, nrfx events); no driver
  polls a descriptor's owner bit (ESP checks it only when mounting, `gdma_link.c:158-162`).
- **Destinations beyond data registers:** control registers from lists (H11), a FIFO level the start polls (H8), a
  frame buffer the LTDC scans (H14); MSPM0's table mode could reach any address, and its example writes SRAM.
- **Widths differ and bytes swap** in Cube's data handling, ST's audio unpack, pico's Wi-Fi bus, and MSPM0's packing
  (H2); DMA2D converts nothing in the examples but blends (H13).
- **Rates span four orders:** 16 B/s (MSPM0 console) to 2 000 000 B/s (MSPM0 DAC); Cube's streams 22 000-174 000 B/s.
- **Interrupt rates of the streams:** 2 718 per second (Cube ADC, 32-word ring), 312.5 (ESP ADC), 21.5 (Cube SAI),
  250 wraps with no interrupt (Cube DAC).

## Not read, or left out
- The Cube BSP LCD drivers (absent) and therefore how `BSP_LCD_FillRGBRect` moves the blended image to the display.
- Cube's eight other LPBAM applications, the `OSPI_*_DMA`, `SD_ReadWrite_DMALinkedList`, `JPEG_*_DMA`,
  `FMC_SRAM_ReadWrite_DMA`, `CORDIC_Sin_DMA`, `FMAC_IIR_PollingToDMA`, `I2C_*Autonomous*`, and the `Demonstrations`
  (TouchGFX and audio filtering) beyond their buffer sections.
- MCUXpresso's `edma_rev2`, `edma_unified`, `dma3`, `sdma`, and `smartdma`, and the LPC DMA's peripheral users; nrfx's
  `nrfx_qspi.c`, `nrfx_usbd.c`, and `nrfx_tdm.c`; ESP-IDF's `dma2d.c`, `async_memcpy_*`, `gdma.c`, the HAL layer
  `esp_hal_dma`, and the RMT, parallel I/O, and camera drivers.
- Rates needing [M]: the DMA2D poll and spin lengths (H13, H14); Cube's ADC rate depends on the conversion cycles taken
  from the reference manual, not from the source. Rates needing a deployment: every MCUXpresso, nrfx, and pico-sdk
  rate.
