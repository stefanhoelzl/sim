/* dmabench-message-irq: messages of a driver, one channel per direction, reprogrammed for each, and waited for by
 * interrupt (the study's `msg-block`).
 * - Exchanges on two channels at once, whose two complete interrupts each set a done bit, and a thread that sleeps until
 *   both are there: Zephyr's SPI (R5, zephyr drivers/spi/spi_stm32.c:1769-1801, 1953-1990), PX4's IMU, 404 bytes, and
 *   ArduPilot's, 60 bytes (L4).
 * - Transmit blocks of 1 to 256 bytes, a flag and WFE: Embassy's UART (R2, embassy-stm32/src/dma/gpdma/mod.rs:548-610,
 *   embassy-executor/src/platform/cortex_m.rs:9-21, 110-116), and MSPM0's console, which waits for the DMA's end and
 *   then for the UART's (H10, uart_tx_console_multibyte_repeated_fifo_dma.c:49-55, 89-101).
 * - A block of 512 bytes in words, an SD card's sector, whose RAM flag main spins on: FatFs's driver (P10,
 *   sd_diskio_dma_standalone.c:144-147, 375-389).
 *
 * A call makes 44 exchanges over the wire of the two BenchFifos, a long one after each ten short ones; then with the
 * receiver's WIRE off, so that its items end on the wire, blocks of 1, 127, and 256 bytes and the sector. A message
 * starts at a tick, a fixed number of ticks after the one before it. The first byte of each message is its number.
 *
 * Every count of a call is fixed: 68 ticks, 48 messages in 92 blocks, 4 528 beats of channel 0 and 4 016 of channel 1. */
#include "dmabench.h"

#define SHORT 60u
#define LONG 404u
#define EXCHANGES 44u
#define EVERY 11u    /* one long exchange in it, the last */
#define SHORT_TICKS 1u
#define LONG_TICKS 5u /* 25 920 cycles of the wire, and the sum of 404 bytes on a core of up to 2.5 cycles each */
#define SECTOR_TICKS 2u
#define SECTOR 128u  /* words */
#define ITEM_CYCLES 64u   /* bench cycles an item: a line of 20 Mbit/s */
#define SENT 1u      /* the done bits */
#define RECEIVED 2u
#define ENDS (DMA_DONEIE | DMA_ERRIE)

static uint8_t tx[4u * SECTOR] __attribute__((aligned(4))), rx[LONG];
_Static_assert(sizeof(tx) + sizeof(rx) <= 2u * 1024u, "message-irq's RAM");
static const struct {
    uint16_t bytes, ticks;
} transmits[] = {{1, 1}, {127, 2}, {256, 3}};
#define TRANSMITS (sizeof(transmits) / sizeof(transmits)[0])
#define MESSAGES (EXCHANGES + TRANSMITS + 1u)
static volatile uint32_t done, interrupts;
static uint32_t checksum, calls, failures;

void dmabench_message_irq_line0(void);
void dmabench_message_irq_line0(void) {
    (void)dmabench_flags(0, &failures);
    interrupts = interrupts + 1u;
    done = done | SENT;
    dmabench_wake();
}
void dmabench_message_irq_line1(void);
void dmabench_message_irq_line1(void) {
    (void)dmabench_flags(1, &failures);
    interrupts = interrupts + 1u;
    done = done | RECEIVED;
    dmabench_wake();
}
DMABENCH_AT(Line0_Handler, dmabench_message_irq_line0)
DMABENCH_AT(Line1_Handler, dmabench_message_irq_line1)
DMABENCH_TICK(dmabench_message_irq)
DMABENCH_HANDLERS(dmabench_message_irq, .line = {[0] = dmabench_message_irq_line0, [1] = dmabench_message_irq_line1},
                  .tick = dmabench_message_irq_tick)

static void send(uint32_t size, uint32_t count) {
    dmabench_start(0, ENDS | DMA_SINC | size | DMA_REQ_TX(0), tx, &BFIFO->TX, count);
}

void dmabench_message_irq_init(void) {
    calls = checksum = failures = interrupts = 0;
    for (uint32_t k = 0; k < sizeof(tx); k++) tx[k] = (uint8_t)MB_HASH(k);
}

uint32_t dmabench_message_irq_call(void) {
    uint32_t h = MB_SEED, before = failures, message = 0;
    dmabench_periods(ITEM_CYCLES);
    BFIFO->CTRL = FIFO_DMAEN;
    BFIFO1->CTRL = FIFO_DMAEN | FIFO_WIRE;
    dmabench_lines_on(DMABENCH_LINE(0) | DMABENCH_LINE(1));
    ticks_start(DMABENCH_MESSAGE_IRQ_RELOAD);
    for (; message < EXCHANGES; message++) {
        uint32_t is_long = message % EVERY == EVERY - 1u, n = is_long ? LONG : SHORT;
        tx[0] = (uint8_t)message;
        done = 0;
        dmabench_start(1, ENDS | DMA_DINC | DMA_BYTE | DMA_REQ_RX(1), &BFIFO1->RX, rx, n);
        send(DMA_BYTE, n);
        DMABENCH_WFI_UNTIL(done == (SENT | RECEIVED));
        h = mb_sum_bytes(h, rx, n);
        wait_ticks(is_long ? LONG_TICKS : SHORT_TICKS);
    }
    BFIFO1->CTRL = 0;
    for (uint32_t k = 0; k < TRANSMITS; k++, message++) {
        tx[0] = (uint8_t)message;
        done = 0;
        send(DMA_BYTE, transmits[k].bytes);
        DMABENCH_WFE_UNTIL(done);
        dmabench_wire_empty();
        wait_ticks(transmits[k].ticks);
    }
    tx[0] = (uint8_t)message++;
    done = 0;
    send(DMA_WORD, SECTOR);
    while (!done) {}
    dmabench_wire_empty();
    wait_ticks(SECTOR_TICKS);
    irqbench_systick_stop();
    dmabench_lines_off(DMABENCH_LINE(0) | DMABENCH_LINE(1));
    dmabench_fifos_reset(&failures);
    calls++;
    return dmabench_same(dmabench_end(h, message, failures - before), &checksum, &failures);
}

int dmabench_message_irq_verify(void) {
    uint32_t h = MB_SEED;
    for (uint32_t m = 0; m < EXCHANGES; m++) {
        tx[0] = (uint8_t)m;
        h = mb_sum_bytes(h, tx, m % EVERY == EVERY - 1u ? LONG : SHORT);
    }
    return checksum == dmabench_end(h, MESSAGES, 0) && failures == 0 &&
           interrupts == calls * (2u * EXCHANGES + TRANSMITS + 1u) && dmabench_whole();
}
