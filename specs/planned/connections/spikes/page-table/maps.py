"""The route maps' seven chip shapes rebuilt for the bench machine (route-maps.md, "The maps"), as Rust for the scratch
machine: `maps.py INVENTORY OUT_DIR` writes `map-<name>.rs`, each the constants `MEMORY` and `DUMMIES` that the
scratch `machine.rs` includes, and prints each map's target count.

Every map keeps the flash, the SRAM, membench's five blocks, and sigbench's six as targets; the rest are dummies that
answer a bus fault. Map 1 is exact from the inventory; 2 to 4 are as approximate as the route maps' were; 5 is the
bench machine's own; 6 is xorshift32 from the seed 0x5EED2026.
"""
import pathlib, sys, tomllib

FLASH, FLASH_SIZE = 0x0800_0000, 2 * 1024 * 1024
SRAM, SRAM_SIZE = 0x2000_0000, 768 * 1024
# The fixed targets of the bench machine besides the memories: membench's blocks and sigbench's six.
FIXED = [(0x4040_0000 + o, 0x1000) for o in (0x1000, 0x2000, 0x3000, 0x4000, 0xD000)] + \
        [(0x4041_0000 + o, 0x1000) for o in (0x0000, 0x1000, 0x2000, 0x3000, 0x6000, 0x8000)]
PPB = (0xE000_0000, 0xE010_0000)


def overlaps(a, b):
    return a[0] < b[0] + b[1] and b[0] < a[0] + a[1]


def clean(windows, memories):
    """The windows sorted, those over a fixed target, a memory, or the PPB, or over an earlier one, left out."""
    taken = FIXED + memories
    out = []
    for w in sorted(set(windows)):
        if w[1] == 0 or w[0] + w[1] > 1 << 32:
            continue
        if PPB[0] <= w[0] < PPB[1] or any(overlaps(w, t) for t in taken + out):
            continue
        out.append(w)
    return out


def u585(inventory):
    data = tomllib.loads(pathlib.Path(inventory).read_text())
    w = []
    for p in data["peripheral"]:
        w.append((p["base"], p["size"]))
        if p.get("secure_alias"):
            w.append((p["secure_alias"], p["size"]))
    # The memories' secure and C-bus aliases, SRAM4 and its alias, the external memories' 256 MB windows.
    w += [(0x0C00_0000, FLASH_SIZE), (0x3000_0000, SRAM_SIZE), (0x2802_0000, 0x4000), (0x3802_0000, 0x4000),
          (0x6000_0000, 0x1000_0000), (0x7000_0000, 0x1000_0000), (0x9000_0000, 0x1000_0000)]
    return w


def nrf53():
    ids = range(42)
    return [(0x4000_0000 + i * 0x1000, 0x1000) for i in ids] + [(0x5000_0000 + i * 0x1000, 0x1000) for i in ids]


def rp2040():
    w = [(0x4000_0000 + k * 0x4000, 0x4000) for k in range(27)]
    w += [(0x5000_0000 + k * 0x10_0000, 0x1000) for k in range(6)]
    w += [(0xD000_0000, 0x1000), (0x0000_0000, 0x4000), (0x2100_0000, 0x4_0000)]
    w += [(0x1000_0000 + k * 0x100_0000, 0x100_0000) for k in range(4)] + [(0x1500_0000, 0x4000)]
    return w


def g0():
    slots = (0, 1, 2, 3, 4, 5, 10, 11, 12, 14, 17, 18, 19, 20, 21, 22, 23, 24)
    return [(0x4000_0000 + k * 0x400, 0x400) for k in slots] + [(0x5000_0000 + k * 0x400, 0x400) for k in range(3)]


def synthetic():
    x = 0x5EED2026

    def rand():
        nonlocal x
        x ^= (x << 13) & 0xFFFF_FFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFF_FFFF
        return x

    w, at = [], 0x4000_0000
    for _ in range(100):
        at += 1 << (2 + rand() % 21)  # a gap of 4 B to 4 MB
        size = 1 << (2 + rand() % 15)  # 4 B to 64 KB
        w.append((at, size))
        at += size
    return w


def rust(name, memories, dummies):
    lines = [f"// The scratch map {name}: {len(memories) + len(dummies) + len(FIXED)} targets.",
             f"const MEMORY: [Target<BenchMachine>; {len(memories)}] = ["]
    for base, size in memories:
        if (base, size) == (FLASH, FLASH_SIZE):
            lines.append("    Target { base: FLASH, shape: Shape::of::<Flash<FLASH_SIZE>>(), "
                         "read: |m: &mut BenchMachine, view, access| sim::memory::read(&mut m.memories.flash, view, access), "
                         "write: |m: &mut BenchMachine, view, access, value| sim::memory::write(&mut m.memories.flash, view, access, value) },")
        else:
            lines.append(f"    Target {{ base: {base:#x}, shape: Shape::of::<Ram<{size:#x}>>(), "
                         f"read: |_, view, access| sim::memory::read(&mut Ram::<{size:#x}>, view, access), "
                         f"write: |_, view, access, value| sim::memory::write(&mut Ram::<{size:#x}>, view, access, value) }},")
    lines.append("];")
    lines.append(f"const DUMMIES: [Target<BenchMachine>; {len(dummies)}] = [")
    lines += [f"    Target {{ base: {b:#x}, ..Dummy::<{s:#x}>::TARGET }}," for b, s in dummies]
    lines.append("];")
    return "\n".join(lines) + "\n"


def main(inventory, out):
    out = pathlib.Path(out)
    out.mkdir(parents=True, exist_ok=True)
    whole = [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE)]
    split = [(FLASH, FLASH_SIZE), (SRAM, 0x3_0000), (SRAM + 0x3_0000, 0x1_0000), (SRAM + 0x4_0000, 0x8_0000)]
    maps = {"1": (whole, u585(inventory)), "1b": (split, u585(inventory)), "2": (whole, nrf53()),
            "3": (whole, rp2040()), "4": (whole, g0()), "6": (whole, synthetic())}
    for name, (memories, windows) in maps.items():
        dummies = clean(windows, memories)
        (out / f"map-{name}.rs").write_text(rust(name, memories, dummies))
        print(name, len(memories) + len(dummies) + len(FIXED))


if __name__ == "__main__":
    main(*sys.argv[1:])
