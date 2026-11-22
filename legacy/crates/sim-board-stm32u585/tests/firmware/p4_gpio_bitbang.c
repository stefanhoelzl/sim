/* Pattern P4, write-only GPIO stream (tools/bench/README.md "The gate's speed check"): the 8-bit parallel TFT bus of
 * DLO-138 (src/TFTLib/Adafruit_TFTLCD_8bit_STM32.h, write8 with TFT_DATA_NIBBLE 8 and WR_STROBE): per byte one BSRR
 * write that sets the data bits and resets the others, then the write strobe as BRR (WR low) and BSRR (WR high).
 * Data on PA8..PA15, WR on PA6, so the platform's PA5 stays as plat_init leaves it. No GPIOA reads in the loop. */
#include "bench.h"

#define GPIO_BRR 0x28u
#define TFT_DATA_NIBBLE 8u
#define TFT_WR_MASK (1u << 6)
#define OUTPUT_PINS ((0xFFu << TFT_DATA_NIBBLE) | TFT_WR_MASK)

#define G(off) REG(GPIOA_BASE + (off))

/* MODER with the pins of `mask` as general-purpose outputs (01). */
static uint32_t moder_outputs(uint32_t moder, uint32_t mask) {
    for (unsigned pin = 0; pin < 16u; pin++) {
        if (mask & (1u << pin)) {
            moder = (moder & ~(3u << (2u * pin))) | (1u << (2u * pin));
        }
    }
    return moder;
}

int main(void) {
    plat_init();
    *G(GPIO_MODER) = moder_outputs(*G(GPIO_MODER), OUTPUT_PINS);
    *G(GPIO_BSRR) = TFT_WR_MASK; /* WR idle high */
    for (uint8_t c = 0;; c++) {
        *G(GPIO_BSRR) = ((((uint32_t)c ^ 0xFFu) << 16) | c) << TFT_DATA_NIBBLE;
        *G(GPIO_BRR) = TFT_WR_MASK;
        *G(GPIO_BSRR) = TFT_WR_MASK;
    }
}
