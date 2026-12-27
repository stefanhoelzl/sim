"""The lines of dmabench's kernels, computed without a DMA and without a simulator (specs/architecture/benchmarks.md,
"dmabench"): what each transfer's data and counts fix, written from the kernels' description and from the 2D unit's
arithmetic (specs/architecture/bench-dma.md), not from the firmware's code. test_dmabench.py holds
bench/firmware/dmabench/expected.txt to them, so an expected line never comes from a run.

  uv run --no-project python -I tools/bench/dmabench_lines.py    prints the file's lines"""
MASK, SEED, FACTOR = 0xFFFFFFFF, 0x811C9DC5, 0x9E3779B1  # membench_common.h's checksum


def mix(h, *values):
    for v in values:
        h = (h ^ v) * FACTOR & MASK
        h ^= h >> 15
    return h


def hashed(i):
    """MB_HASH: the constant data of an index."""
    x = i * FACTOR & MASK
    return (x ^ x >> 13) * 0x85EBCA6B & MASK


def sum_bytes(h, data):
    return mix(h, *(b + (i << 8) for i, b in enumerate(data)))


def sum_words(h, words):
    for i, w in enumerate(words):
        h = mix(h + i & MASK, w)
    return h


def ended(h, count):
    """The end of every kernel's line: its count, then its failures, none."""
    return mix(h, count, 0)


def copy():
    """Four blocks of 2 048 words, of the block n every 64th word from n on; one of 32 words, the source's last."""
    source = [hashed(k) for k in range(2048)]
    h = mix(SEED, *(w for n in range(4) for w in source[n::64]))
    return ended(sum_words(h, source[-32:]), 5)


def exchanges(lengths, size):
    """The received bytes of the exchanges of LENGTHS: a constant buffer whose first byte is the message's number."""
    h, sent = SEED, [hashed(i) & 0xFF for i in range(size)]
    for number, n in enumerate(lengths):
        h = sum_bytes(h, [number, *sent[1:n]])
    return h


def message_irq():
    """A long exchange after each ten short ones; the four transmit blocks are only counted."""
    return ended(exchanges([*[60] * 10, 404] * 4, 512), 48)


def message_poll():
    return ended(exchanges([60, 404, 1500], 1500), 3)


def ring_in():
    """512 bytes of a counting sequence in 4 blocks, then 31 laps of 32 words of BenchFifo's own."""
    h = mix(mix(SEED, *(k & 0xFF for k in range(1 + 64 + 191 + 256))), 4)
    return ended(mix(h, mix(SEED, *range(31 * 32))), 62)


def ring_out():
    """What arrived at the wire's other end: a lap of 4 096 halfwords, two of 512 words."""
    h = mix(SEED, *((k * FACTOR & MASK) >> 16 for k in range(4096)))
    return ended(mix(h, *(k * FACTOR & MASK for k in range(2 * 512))), 6)


def periph():
    """The four registers' values after each frame: its last request's."""
    h = SEED
    for frame, requests in enumerate([17] * 4 + [19] * 8):
        h = mix(h, *(hashed(128 * frame + i) for i in range(4 * requests - 4, 4 * requests)))
    return ended(h, 12)


def list_():
    """Per block its number and its words, a counting sequence over all of them."""
    h, item = SEED, 0
    for block in range(24):
        n = 14 if block % 3 == 2 else 148
        h = sum_words(mix(h, block), range(item, item + n))
        item += n
    return ended(h, 24)


def from_565(p):
    """R, G, B of 8 bits."""
    r, g, b = p >> 11, p >> 5 & 0x3F, p & 0x1F
    return r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2


def to_565(r, g, b):
    return r >> 3 << 11 | g >> 2 << 5 | b >> 3


def channels(argb):
    return argb >> 16 & 0xFF, argb >> 8 & 0xFF, argb & 0xFF


def blend(foreground, alpha, background):
    """R, G, B of FOREGROUND over the RGB565 pixel BACKGROUND, as one."""
    return to_565(*((f * alpha + b * (255 - alpha)) // 255 for f, b in zip(foreground, from_565(background))))


def rectangle(x, y, width, lines, stride):
    """The indices of a rectangle's pixels, in order."""
    return [(y + v) * stride + x + u for v in range(lines) for u in range(width)]


def poll_2d():
    """A frame of LVGL's: the background, an opaque and a translucent widget, an icon; then Cube's copy, with 20 pixels
    skipped after each line. Every 61st pixel of the one buffer, every 31st of the other."""
    image = [hashed(i) for i in range(64 * 64)]
    buffer, screen = [0x2945] * (128 * 102), [0] * (60 * 32)
    for at in rectangle(8, 8, 64, 51, 128):
        buffer[at] = 0xFD20
    for at in rectangle(56, 40, 64, 51, 128):
        buffer[at] = blend((0x30, 0xA0, 0xE0), 0x80, buffer[at])
    for at, pixel in zip(rectangle(32, 20, 64, 64, 128), image):
        buffer[at] = blend(channels(pixel), pixel >> 24, buffer[at])
    for at, pixel in zip(rectangle(0, 0, 40, 32, 60), image):
        screen[at] = pixel
    return ended(mix(SEED, *buffer[::61], *screen[::31]), 5)


def irq_2d():
    """Two areas of 128 x 51 pixels, each drawn while the other is copied: of the first copy every 67th pixel, of the
    second every one, two to a word; of each drawn area every 67th."""
    areas = [[(base + i * step) & MASK for i in range(128 * 51)]
             for base, step in ((0xFF102030, 0x00030507), (0xFF805010, 0x00070205))]
    shown = [[to_565(*channels(p)) for p in area] for area in areas]
    h = mix(SEED, *shown[0][::67], *areas[1][::67])
    pairs = zip(shown[1][::2], shown[1][1::2])
    return ended(mix(h, *(low | high << 16 for low, high in pairs), *areas[0][::67]), 2)


def head():
    """The heads, a type and a length, of four packets, and the bytes of the three kept, type 3 dropped."""
    heads, kept, at = SEED, SEED, 0
    for kind, n in ((0, 3), (3, 10), (2, 27), (5, 34)):
        heads = mix(heads, kind | n - 2 << 8)
        if kind != 3:
            kept = sum_bytes(kept, [kind, n - 2, *(hashed(at + i) & 0xFF for i in range(2, n))])
        at += n
    return ended(mix(SEED, heads, kept, 4), 3)


# In the order of the mix's sequence.
KERNELS = {"copy": copy, "message-irq": message_irq, "message-poll": message_poll, "ring-in": ring_in,
           "ring-out": ring_out, "periph": periph, "list": list_, "2d-poll": poll_2d, "2d-irq": irq_2d, "head": head}


def lines():
    """[(ELF, line)] of expected.txt: each kernel's, then the mix's, which prints its kernels' own."""
    own = [f"checksum: 0x{kernel():08x}" for kernel in KERNELS.values()]
    return [*((f"dmabench-{name}", line) for name, line in zip(KERNELS, own)), *(("dmabench", line) for line in own)]


if __name__ == "__main__":
    print("\n".join(" ".join(pair) for pair in lines()))
