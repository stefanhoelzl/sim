#!/usr/bin/env python3
"""Static peripheral-touch analysis of the firmware corpus against the STM32U585 SVD.

Produces crates/sim-board-stm32u585/spec/ref/inventory.toml (all data) and regenerates the tables between the
GENERATED markers in crates/sim-board-stm32u585/spec/ref/inventory.md. The prose and the priority decisions
(PRIORITY below) are maintained by hand; everything else is derived from the inputs.

Run inside the dev container (objdump/nm from the pinned toolchain); the SVD lives outside /cache,
so copy it in first:

    mkdir -p ~/.cache/sim-dev/cache/scratch/inventory
    cp ~/.cache/sim-dev/sources/keil-stm32u5xx-dfp-3.2.0-extract/CMSIS/SVD/STM32U585.svd \\
       ~/.cache/sim-dev/cache/scratch/inventory/
    ./x env python3 -I legacy/tools/inventory/analyze.py \\
        --svd /cache/scratch/inventory/STM32U585.svd \\
        $(./x corpus --keys | awk '{print $2}')

Inputs are untrusted data: the ELFs are only read (objdump/nm/own ELF parser), never executed;
the SVD is parsed with the stdlib XML parser (expat, no external entities).

Evidence kinds per (ELF, peripheral), all static:
  lit   32-bit words in literal pools inside code (objdump '.word' via $d mapping symbols)
  data  aligned 32-bit words in allocated non-code sections (.rodata/.data: config structs, tables)
  movw  MOVW+MOVT pairs to the same register whose combined value is in the window
  imm   32-bit MOV immediates (Thumb-2 modified immediate, e.g. mov.w r3, #0xe000e000)
  dt    Zephyr devicetree node names '<name>@<hexaddr>' in strings (device names)
  sym   linked symbols naming the peripheral family/instance (HAL_/LL_, Zephyr *_stm32*, embassy_stm32)
A value counts for a peripheral if it falls inside the peripheral's register window (RM0456 Table 6
boundary; non-secure 0x4xxx_xxxx or secure alias 0x5xxx_xxxx), or inside a core-private PPB block.
Values that are unaligned (SoC windows only) or in WEAK_VALUES (bit masks / float constants that equal a
window base) are recorded as 'weak' and do not count as a touch.
"""
import argparse
import json
import re
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "crates/sim-board-stm32u585/spec/ref"
OBJDUMP = "arm-none-eabi-objdump"
NM = "arm-none-eabi-nm"

ACCEPTANCE = {("zephyr", "sample.basic.helloworld")} | {("stm32cubeu5", "*")}

# Register windows from RM0456 Rev 7, Table 6 (section 2.3.2, pp.144-149) where the SVD addressBlock is
# smaller than the RM boundary (or splits one RM window). Default: max(SVD block, 1 KB).
WINDOW_OVERRIDE = {
    "PKA": 0x2000,       # RM: 0x420C2000-0x420C3FFF 8K (SVD block 0xC)
    "OTG_FS": 0x80000,   # RM: 0x42040000-0x420BFFFF 512K on U575/585
    "ADC1": 0x300,       # RM: ADC12 window 0x42028000-0x420283FF; SVD splits ADC1 / ADC12 common at +0x300
    "ADC12": 0x100,
    "DMA2D": 0xC00,      # RM: 3K
    "FDCAN1_RAM": 0x400, # message RAM (SRAMCAN), RM: 0x4000AC00-0x4000AFFF
}

# Not in the SVD but in RM0456 Table 6 for STM32U575/585.
EXTRA_WINDOWS = [
    ("BKPSRAM", 0x40036400, 0x800, "RM0456 Table 6 (backup SRAM, 2K); not in SVD"),
]

# IRQ corrections against RM0456 Rev 7 Table 186 (vector table, section 22.3, pp.913-917).
IRQ_ADD = {"IWDG": [("IWDG", 27)], "RCC": [("LSECSS", 125)]}
IRQ_DROP = {
    "FDCAN1": {71},          # SVD lists TIM17 (71) on FDCAN1: copy/paste error; FDCAN1 lines are 39/40 on FDCAN1_RAM
    "EXTI": {95, 125, 132, 133},  # 95 = FPU (core), 125 = LSECSS (RCC; reserved on U575/585 rev X), 132/133 = GPU2D (not on U585)
}

# Core-private / PPB blocks (Armv8-M ARM DDI0553B.z, Cortex-M33 TRM 100230 issue 08 table of PPB).
CORE_WINDOWS = [
    ("ITM", 0xE0000000, 0x1000),
    ("DWT", 0xE0001000, 0x1000),
    ("FPB", 0xE0002000, 0x1000),
    ("SCS base/ICTR/ACTLR", 0xE000E000, 0x10),  # SCS base constant; code adds offsets (SysTick at +0x10)
    ("SCS.SysTick", 0xE000E010, 0xF0),
    ("SCS.NVIC", 0xE000E100, 0xC00),
    ("SCS.SCB", 0xE000ED00, 0x90),
    ("SCS.MPU", 0xE000ED90, 0x40),
    ("SCS.SAU", 0xE000EDD0, 0x20),
    ("SCS.DCB", 0xE000EDF0, 0x110),
    ("SCS.STIR/FPU/ID", 0xE000EF00, 0x100),
    ("SCS_NS alias", 0xE002E000, 0x1000),
    ("TPIU", 0xE0040000, 0x1000),
    ("DBGMCU", 0xE0044000, 0x1000),  # ST vendor block on the external PPB; in the SVD
    ("ROM table", 0xE00FF000, 0x1000),
]

# Values that are also very common non-address constants; counted separately as 'weak', not as touch.
WEAK_VALUES = {0x40000000, 0x42000000, 0x44000000, 0x46000000, 0x48000000, 0x50000000, 0x52000000,
               0x56000000, 0xE0000000, 0x40400000, 0x40800000, 0x40A00000, 0x40C00000, 0x41000000}

# Symbol token -> peripheral family (prefix of instance names).
FAMILY_TOKENS = {
    "rcc": ["RCC"], "clock": ["RCC"], "clk": ["RCC"], "pwr": ["PWR"], "pwrex": ["PWR"],
    "flash": ["FLASH"], "flashex": ["FLASH"], "gpio": ["GPIO"], "exti": ["EXTI"],
    "usart": ["USART", "UART", "LPUART"], "uart": ["USART", "UART", "LPUART"], "lpuart": ["LPUART"],
    "tim": ["TIM"], "timer": [], "lptim": ["LPTIM"], "icache": ["ICache"], "dcache": ["DCACHE"],
    "rng": ["RNG"], "entropy": ["RNG"], "aes": ["AES"], "cryp": ["AES", "SAES"], "cryp_ex": ["AES"],
    "saes": ["SAES"], "hash": ["HASH"], "pka": ["PKA"], "cordic": ["CORDIC"], "fmac": ["FMAC"],
    "crc": ["CRC"], "adc": ["ADC"], "dac": ["DAC"], "spi": ["SPI"], "i2c": ["I2C"], "rtc": ["RTC"],
    "tamp": ["TAMP"], "iwdg": ["IWDG"], "wwdg": ["WWDG"], "gpdma": ["GPDMA"], "lpdma": ["LPDMA"],
    "dma": ["GPDMA", "LPDMA"], "syscfg": ["SYSCFG"], "dbgmcu": ["DBGMCU"], "octospi": ["OCTOSPI"],
    "ospi": ["OCTOSPI"], "sdmmc": ["SDMMC"], "comp": ["COMP"], "opamp": ["OPAMP"], "vrefbuf": ["VREFBUF"],
    "ucpd": ["UCPD"], "fdcan": ["FDCAN"], "sai": ["SAI"], "mdf": ["MDF"], "adf": ["ADF"], "dcmi": ["DCMI"],
    "pssi": ["PSSI"], "dma2d": ["DMA2D"], "ramcfg": ["RAMCFG"], "gtzc": ["GTZC"], "otfdec": ["OTFDEC"],
    "fmc": ["FMC"], "crs": ["CRS"], "tsc": ["TSC"], "usb": ["OTG_FS"], "otg": ["OTG_FS"],
    "pcd": ["OTG_FS"], "dlyb": ["DLYB"], "lpgpio": ["LPGPIO"],
}
# Zephyr symbols without a family token.
EXTRA_SYMBOL_RULES = [
    (re.compile(r"^cache_instr_(enable|disable|invd|flush)"), ["ICache"]),
    (re.compile(r"^cache_data_(enable|disable|invd|flush)"), ["DCACHE"]),
    (re.compile(r"^(sys_clock_driver_init|sys_clock_isr|sys_clock_set_timeout|sys_clock_elapsed)$"), ["@tick"]),
    (re.compile(r"^reset_stm32_"), ["RCC"]),
    (re.compile(r"^pinctrl_configure_pins$"), ["GPIO"]),
]

# Hand-maintained v1 priority (judgment on top of the evidence; see inventory.md for the reasoning).
# value: (class, reason). Instances not listed: STUB if any corpus evidence, else UNTOUCHED.
PRIORITY = {}  # filled in by the PRIORITY_TABLE below

PRIORITY_TABLE = """
RCC      | MODEL | All 6 acceptance ELFs: MSI(PLL-mode)->PLL1 160 MHz, HSI48/LSE on (Zephyr DT), bus enables/resets; HAL/LL/Zephyr poll RDY flags and SWS.
PWR      | MODEL | All 6: VOS range 1 + VOSRDY/boost poll before PLL switch (HAL_PWREx_ControlVoltageScaling), DBP for LSE, UCPD dead-battery, SMPS/LDO.
FLASH    | MODEL | All 6: ACR.LATENCY write with read-back loop before raising SYSCLK (HAL_RCC_ClockConfig, LL_SetFlashLatency).
ICache   | MODEL | All 6: enable + BUSYF/BSYENDF wait (HAL_ICACHE_Enable, Zephyr cache_instr_enable); behavior transparent, status flags must complete.
EXTI     | MODEL | 5 of 6: Cube GPIO_EXTI/RCC_ClockConfig PC13 falling edge -> EXTI13 (IRQ 24) via EXTICR; Zephyr exti/gpio-intc init. Pin-edge to IRQ path is the observable.
GPIOA    | MODEL | One GPIO model, 9 instances. Zephyr inits all DT ports (gpio@ names); Cube RCC_ClockConfig MCO PA8 AF0; USART1 PA9/PA10 pinctrl.
GPIOB    | MODEL | GPIO model instance (Zephyr DT port init).
GPIOC    | MODEL | GPIO model instance: Cube PC13 USER button EXTI input.
GPIOD    | MODEL | GPIO model instance: Zephyr USART3 pinctrl PD8/PD9.
GPIOE    | MODEL | GPIO model instance (Zephyr DT port init).
GPIOF    | MODEL | GPIO model instance (Zephyr DT port init).
GPIOG    | MODEL | GPIO model instance (Zephyr DT port init).
GPIOH    | MODEL | GPIO model instance: Cube LED6/LED7 PH6/PH7 = pass/fail observable of every Cube example.
GPIOI    | MODEL | GPIO model instance (Zephyr DT port init).
USART1   | MODEL | Zephyr hello_world: zephyr,console node, uart_stm32_init configures BRR/CR1 and polls ISR.TEACK/REACK (hangs on a zero-reading stub). scope-v1: modeled, not connected.
USART3   | MODEL | Same USART model, 2nd instance: DT-enabled (serial@40004800), uart_stm32_init polls TEACK/REACK at boot.
UART4    | MODEL | Same USART model, 3rd instance: DT-enabled (bt-hci serial@40004c00), uart_stm32_init polls TEACK/REACK at boot.
AES      | MODEL | Cube CRYP_AES_GCM self-checks AES-128-GCM ciphertext/tag: pass LED needs a functional AES (GCM phases, CCF flag).
USART2   | STUB  | hello_world: base address only in a literal pool of the LL/uart_stm32 instance->clock lookup (compare), no DT node, never accessed.
UART5    | STUB  | As USART2 (instance compare constant only).
LPUART1  | STUB  | As USART2 (instance compare constant only).
LPGPIO1  | STUB  | Cube HAL_GPIO_Init compares the port against LPGPIO1 (instance check); not accessed by the examples.
SAES     | STUB  | Cube CRYP_AES_GCM links HAL CRYP, which also handles SAES (symbol evidence only); the example uses AES.
"""


def _load_priority():
    for line in PRIORITY_TABLE.strip().splitlines():
        name, cls, reason = (s.strip() for s in line.split("|", 2))
        PRIORITY[name] = (cls, reason)


_load_priority()


# ------------------------------------------------------------------------------------------- SVD

def load_svd(path):
    root = ET.parse(path).getroot()
    raw = {}
    order = []
    for p in root.find("peripherals").findall("peripheral"):
        name = p.findtext("name").strip()
        raw[name] = p
        order.append(name)

    def block_size(p):
        sizes = [int(b.findtext("offset"), 0) + int(b.findtext("size"), 0) for b in p.findall("addressBlock")]
        if not sizes and p.get("derivedFrom") in raw:
            return block_size(raw[p.get("derivedFrom")])
        return max(sizes) if sizes else 0

    periphs = {}
    for name in order:
        p = raw[name]
        base = int(p.findtext("baseAddress").strip().lower(), 16)
        irqs = [(i.findtext("name").strip(), int(i.findtext("value").strip(), 10)) for i in p.findall("interrupt")]
        periphs[name] = {
            "name": name,
            "base": base,
            "svd_size": block_size(p),
            "irqs": irqs,
            "derived_from": p.get("derivedFrom"),
            "group": (p.findtext("groupName") or "").strip(),
        }
    return periphs


def build_windows(svd):
    """Merge SEC_<X> aliases into <X>; return instance table and a sorted window list."""
    inst = {}
    for name, p in svd.items():
        if name.startswith("SEC_"):
            continue
        size = WINDOW_OVERRIDE.get(name, max(p["svd_size"], 0x400 if p["base"] < 0xE0000000 else p["svd_size"]))
        sec = svd.get("SEC_" + name)
        irqs = [i for i in p["irqs"] if i[1] not in IRQ_DROP.get(name, ())] + IRQ_ADD.get(name, [])
        inst[name] = {
            "name": name,
            "base": p["base"],
            "size": size,
            "svd_size": p["svd_size"],
            "irqs": irqs,
            "sec_base": sec["base"] if sec else None,
            "sec_irqs": sec["irqs"] if sec else [],
            "kind": "core" if p["base"] >= 0xE0000000 else "soc",
            "note": "",
        }
    for name, base, size, note in EXTRA_WINDOWS:
        inst[name] = {"name": name, "base": base, "size": size, "svd_size": 0, "irqs": [], "sec_base": base + 0x10000000,
                      "sec_irqs": [], "kind": "soc", "note": note}
    # core blocks (DBGMCU/DCB from the SVD are folded into the core table)
    core = {}
    for name, base, size in CORE_WINDOWS:
        core[name] = {"name": name, "base": base, "size": size, "irqs": [], "sec_base": None, "sec_irqs": [],
                      "kind": "core", "svd_size": 0, "note": ""}
    for n in [n for n, v in inst.items() if v["kind"] == "core"]:
        del inst[n]
    windows = []
    for v in list(inst.values()) + list(core.values()):
        windows.append((v["base"], v["base"] + v["size"], v["name"], False))
        if v["sec_base"]:
            windows.append((v["sec_base"], v["sec_base"] + v["size"], v["name"], True))
    windows.sort()
    # overlap sanity check (SVD + overrides must not overlap)
    for a, b in zip(windows, windows[1:]):
        if a[1] > b[0]:
            sys.exit(f"overlapping windows: {a} {b}")
    return inst, core, windows


class Locator:
    def __init__(self, windows):
        self.w = windows
        self.starts = [w[0] for w in windows]

    def find(self, v):
        import bisect
        i = bisect.bisect_right(self.starts, v) - 1
        if i >= 0 and v < self.w[i][1]:
            return self.w[i][2], self.w[i][3]
        return None, None


# ------------------------------------------------------------------------------------------- ELF

def elf_data_words(path):
    """Aligned 32-bit words from SHF_ALLOC PROGBITS sections without SHF_EXECINSTR."""
    b = Path(path).read_bytes()
    if b[:4] != b"\x7fELF" or b[4] != 1 or b[5] != 1:
        raise ValueError(f"{path}: not ELF32 LE")
    shoff, = struct.unpack_from("<I", b, 0x20)
    shentsize, shnum = struct.unpack_from("<HH", b, 0x2E)
    out = []
    for i in range(shnum):
        _name, typ, flags, _addr, off, size = struct.unpack_from("<IIIIII", b, shoff + i * shentsize)
        if typ != 1 or not (flags & 0x2) or (flags & 0x4):
            continue
        sec = b[off:off + size]
        for j in range(0, len(sec) - 3, 4):
            out.append(struct.unpack_from("<I", sec, j)[0])
    return out, b


RX_WORD = re.compile(r"^\s*[0-9a-f]+:\s+[0-9a-f]{8}\s+\.word\s+0x([0-9a-f]{8})")
RX_MOV = re.compile(r"\t(movw|movt|movs|mov)(?:\.w)?\s+(\w+), #(\d+)")
RX_FUNC = re.compile(r"^[0-9a-f]+ <.*>:$")


def disasm_evidence(path):
    lit, movw, imm32 = [], [], []
    proc = subprocess.run([OBJDUMP, "-d", str(path)],
                          capture_output=True, text=True, check=True)
    pending = {}
    for line in proc.stdout.splitlines():
        if RX_FUNC.match(line):
            pending = {}
            continue
        m = RX_WORD.match(line)
        if m:
            lit.append(int(m.group(1), 16))
            continue
        m = RX_MOV.search(line)
        if m:
            op, reg, imm = m.group(1), m.group(2), int(m.group(3))
            if op == "movw":
                pending[reg] = imm
            elif op == "movt":
                if reg in pending:
                    movw.append((imm << 16) | pending.pop(reg))
            else:
                pending.pop(reg, None)
                if imm >= 0x40000000:   # Thumb-2 modified immediate, e.g. mov.w r3, #0xe000e000
                    imm32.append(imm)
    return lit, movw, imm32


RX_DT = re.compile(rb"[a-z][a-z0-9,_-]*@([0-9a-f]{8})\x00")


def dt_names(raw):
    return [int(m.group(1), 16) for m in RX_DT.finditer(raw)]


def symbols(path):
    proc = subprocess.run([NM, "-C", "--defined-only", str(path)], capture_output=True, text=True, check=True)
    names = []
    for line in proc.stdout.splitlines():
        parts = line.split(" ", 2)
        if len(parts) == 3 and parts[1] in "TtWwRrDdBb":
            names.append(parts[2])
    return names


RX_EMB_PERIPH = re.compile(r"embassy_stm32::_generated::peripherals::([A-Z][A-Z0-9_]+)")
RX_EMB_MOD = re.compile(r"embassy_stm32::([a-z0-9_]+)::")


def symbol_families(names, inst_names):
    fam = Counter()   # family prefix or instance name -> count
    for s in names:
        if s.startswith("CONFIG_") or s.startswith("__") or s.startswith("_") and "driver_api_list" in s:
            continue
        if "::" in s:
            for m in RX_EMB_PERIPH.finditer(s):
                if m.group(1) in inst_names:
                    fam["=" + m.group(1)] += 1
            for m in RX_EMB_MOD.finditer(s):
                for f in FAMILY_TOKENS.get(m.group(1), []):
                    fam[f] += 1
            continue
        base = s.split(".")[0]
        hit = False
        for rx, fams in EXTRA_SYMBOL_RULES:
            if rx.search(base):
                for f in fams:
                    fam[f] += 1
                hit = True
        if hit:
            continue
        toks = [t.lower() for t in re.split(r"[^A-Za-z0-9]+|_", base) if t]
        is_driver = base.startswith(("HAL_", "LL_")) or "stm32" in toks
        if not is_driver:
            continue
        for t in toks:
            if t in ("hal", "ll", "stm32", "msp"):
                continue
            for f in FAMILY_TOKENS.get(t, []):
                fam[f] += 1
    return fam


def kconfig_drivers(cfg_path):
    if not cfg_path or not Path(cfg_path).exists():
        return []
    out = []
    for line in Path(cfg_path).read_text().splitlines():
        m = re.match(r"^CONFIG_(\w+)=y$", line)
        if m and (re.search(r"(^|_)STM32($|_)", m.group(1)) or m.group(1) in ("CORTEX_M_SYSTICK", "SEMIHOST_CONSOLE")):
            if not m.group(1).startswith(("SOC_", "HAS_", "DT_HAS")):
                out.append(m.group(1))
    return sorted(out)


# ------------------------------------------------------------------------------------------- main

def analyze(corpus_dirs, inst, core, loc):
    elfs = []
    for d in corpus_dirs:
        d = Path(d)
        man = json.loads((d / "manifest.json").read_text())
        suite = man["suite"]
        for t in man["tests"]:
            accept = (suite, t["name"]) in ACCEPTANCE or (suite, "*") in ACCEPTANCE
            elfs.append({"suite": suite, "name": t["name"], "elf": d / t["elf"],
                         "kconfig": d / t["kconfig"] if t.get("kconfig") else None, "acceptance": accept})
    inst_names = set(inst) | set(core)
    results = []
    for e in elfs:
        ev = defaultdict(Counter)   # periph -> kind -> count
        weak = Counter()
        data, raw = elf_data_words(e["elf"])
        lit, movw, imm32 = disasm_evidence(e["elf"])
        for kind, vals in (("lit", lit), ("data", data), ("movw", movw), ("imm", imm32), ("dt", dt_names(raw))):
            for v in vals:
                p, sec = loc.find(v)
                if p is None:
                    continue
                # Peripheral register addresses are word aligned; unaligned values in a SoC window are
                # almost always ASCII/test data (core blocks have byte registers, e.g. NVIC IPR).
                if kind != "dt" and (v in WEAK_VALUES or (v % 4 and p not in core)):
                    weak[p] += 1
                    continue
                ev[p][kind] += 1
                if sec:
                    ev[p]["sec_alias"] += 1
        fams = symbol_families(symbols(e["elf"]), inst_names)
        e.update(evidence=ev, weak=weak, sym=fams, kconfig_drivers=kconfig_drivers(e["kconfig"]))
        results.append(e)
        print(f"  {e['suite']}/{e['name']}: {sum(1 for p in ev)} windows", file=sys.stderr)
    return results


def sym_count(e, name):
    n = e["sym"].get("=" + name, 0)
    for fam, c in e["sym"].items():
        if fam.startswith("=") or fam.startswith("@"):
            continue
        if name.startswith(fam) and (name == fam or not name[len(fam):].isalpha()):
            n += c
    return n


ADDR_KINDS = ("lit", "data", "movw", "imm", "dt")


def addr_count(e, name):
    return sum(e["evidence"].get(name, Counter())[k] for k in ADDR_KINDS)


def classify(name, acc_elfs, any_elfs):
    if name in PRIORITY:
        return PRIORITY[name]
    if any_elfs:
        return ("STUB", "")
    return ("UNTOUCHED", "")


def fmt_irqs(v):
    irqs = sorted({n for _, n in v["irqs"]} | {n for _, n in v["sec_irqs"]})
    return ",".join(str(i) for i in irqs) if irqs else "-"


def toml_str(s):
    return json.dumps(s)


def emit(inst, core, results, out_toml, out_md):
    acc = [e for e in results if e["acceptance"]]
    tst = [e for e in results if not e["acceptance"]]

    def touched(elfs, name):
        return [e for e in elfs if addr_count(e, name) > 0]

    def symonly(elfs, name):
        return [e for e in elfs if addr_count(e, name) == 0 and sym_count(e, name) > 0]

    rows = []
    for name, v in sorted(inst.items(), key=lambda kv: kv[1]["base"]):
        ta, tt = touched(acc, name), touched(tst, name)
        sa, st = symonly(acc, name), symonly(tst, name)
        cls, reason = classify(name, ta + sa, ta + tt + sa + st)
        rows.append((name, v, ta, tt, sa, st, cls, reason))
    crow = []
    for name, v in sorted(core.items(), key=lambda kv: kv[1]["base"]):
        crow.append((name, v, touched(acc, name), touched(tst, name)))

    # ---- TOML
    L = ["# Generated by legacy/tools/inventory/analyze.py -- do not edit by hand.",
         "# Evidence counts are static heuristics (see crates/sim-board-stm32u585/spec/ref/inventory.md).", ""]
    L.append("[meta]")
    L.append(f"acceptance_elfs = {toml_str([e['suite'] + '/' + e['name'] for e in acc])}")
    L.append(f"test_corpus_elf_count = {len(tst)}")
    L.append("")
    for name, v, ta, tt, sa, st, cls, reason in rows:
        L.append("[[peripheral]]")
        L.append(f"name = {toml_str(name)}")
        L.append(f"base = 0x{v['base']:08X}")
        L.append(f"size = 0x{v['size']:X}")
        L.append(f"svd_block_size = 0x{v['svd_size']:X}")
        L.append(f"secure_alias = {('0x%08X' % v['sec_base']) if v['sec_base'] else toml_str('')}")
        L.append(f"irqs = {toml_str([[n, i] for n, i in v['irqs'] + v['sec_irqs']])}")
        L.append(f"priority = {toml_str(cls)}")
        if reason:
            L.append(f"reason = {toml_str(reason)}")
        if v["note"]:
            L.append(f"note = {toml_str(v['note'])}")
        L.append(f"acceptance_touch = {toml_str([e['suite'] + '/' + e['name'] for e in ta])}")
        L.append(f"acceptance_symbol_only = {toml_str([e['suite'] + '/' + e['name'] for e in sa])}")
        L.append(f"test_corpus_touch_count = {len(tt)}")
        L.append(f"test_corpus_symbol_only_count = {len(st)}")
        L.append("")
    for name, v, ta, tt in crow:
        L.append("[[core_block]]")
        L.append(f"name = {toml_str(name)}")
        L.append(f"base = 0x{v['base']:08X}")
        L.append(f"size = 0x{v['size']:X}")
        L.append(f"acceptance_touch = {toml_str([e['suite'] + '/' + e['name'] for e in ta])}")
        L.append(f"test_corpus_touch_count = {len(tt)}")
        L.append("")
    for e in results:
        L.append("[[elf]]")
        L.append(f"suite = {toml_str(e['suite'])}")
        L.append(f"name = {toml_str(e['name'])}")
        L.append(f"acceptance = {'true' if e['acceptance'] else 'false'}")
        if e["kconfig_drivers"]:
            L.append(f"kconfig_drivers = {toml_str(e['kconfig_drivers'])}")
        ev = {p: dict(c) for p, c in sorted(e["evidence"].items())}
        L.append("evidence = { " + ", ".join(
            f"{toml_str(p)} = {{ " + ", ".join(f"{k} = {n}" for k, n in sorted(c.items())) + " }"
            for p, c in ev.items()) + " }")
        if e["weak"]:
            L.append("weak = { " + ", ".join(f"{toml_str(p)} = {n}" for p, n in sorted(e["weak"].items())) + " }")
        L.append("symbol_families = { " + ", ".join(f"{toml_str(p)} = {n}" for p, n in sorted(e["sym"].items())) + " }")
        L.append("")
    out_toml.write_text("\n".join(L))

    # ---- Markdown tables
    M = []
    M.append(f"Acceptance ELFs ({len(acc)}): " + ", ".join(f"`{e['suite']}/{e['name']}`" for e in acc) + ".")
    M.append(f"Test corpus ELFs: {len(tst)} (" + ", ".join(
        f"{s} {sum(1 for e in tst if e['suite'] == s)}" for s in sorted({e['suite'] for e in tst})) + ").")
    M.append("")
    M.append("#### Per-ELF address evidence, acceptance firmware")
    M.append("")
    M.append("Counts `lit/data/movw/imm/dt` per touched window; `sym` = linked driver symbols naming the family.")
    M.append("")
    M.append("| ELF | Windows touched (lit/data/movw/imm/dt) | Driver symbol families (count) |")
    M.append("|---|---|---|")
    for e in acc:
        parts = []
        for p, c in sorted(e["evidence"].items(), key=lambda kv: (kv[0] in core, kv[0])):
            parts.append(f"{p} {c['lit']}/{c['data']}/{c['movw']}/{c['imm']}/{c['dt']}" + (" (S)" if c["sec_alias"] else ""))
        fam = ", ".join(f"{f.lstrip('=')} {n}" for f, n in sorted(e["sym"].items()))
        M.append(f"| `{e['suite']}/{e['name']}` | {'; '.join(parts)} | {fam or '-'} |")
    M.append("")
    M.append("#### All SVD peripheral instances")
    M.append("")
    M.append("`Acc` = acceptance ELFs with address evidence (of %d), `+s` = further acceptance ELFs with symbol "
             "evidence only; `Test` = test-corpus ELFs with address evidence (of %d), `+s` likewise. "
             "IRQ numbers include the secure-alias lines; size is the RM0456 Table 6 window." % (len(acc), len(tst)))
    M.append("")
    M.append("| Peripheral | Base | Size | IRQs | Acc | Test | v1 |")
    M.append("|---|---|---|---|---|---|---|")
    for name, v, ta, tt, sa, st, cls, reason in rows:
        a = f"{len(ta)}" + (f" +{len(sa)}s" if sa else "")
        t = f"{len(tt)}" + (f" +{len(st)}s" if st else "")
        M.append(f"| {name} | 0x{v['base']:08X} | 0x{v['size']:X} | {fmt_irqs(v)} | {a} | {t} | {cls} |")
    M.append("")
    M.append("#### Core-private blocks (PPB)")
    M.append("")
    M.append("| Block | Base | Size | Acc | Test |")
    M.append("|---|---|---|---|---|")
    for name, v, ta, tt in crow:
        M.append(f"| {name} | 0x{v['base']:08X} | 0x{v['size']:X} | {len(ta)} | {len(tt)} |")
    M.append("")
    M.append("#### Test-corpus-only touches")
    M.append("")
    M.append("| Peripheral | Test ELFs with address evidence |")
    M.append("|---|---|")
    for name, v, ta, tt, sa, st, cls, reason in rows:
        if tt and not ta:
            M.append(f"| {name} | " + ", ".join(f"`{e['suite']}/{e['name']}`" for e in tt) + " |")
    gen = "\n".join(M)

    md = out_md.read_text() if out_md.exists() else ""
    begin, end = "<!-- BEGIN GENERATED (legacy/tools/inventory/analyze.py) -->", "<!-- END GENERATED -->"
    if begin in md and end in md:
        md = md.split(begin)[0] + begin + "\n" + gen + "\n" + end + md.split(end, 1)[1]
    else:
        md = md + "\n" + begin + "\n" + gen + "\n" + end + "\n"
    out_md.write_text(md)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--svd", required=True)
    ap.add_argument("--out-dir", default=str(OUT_DIR))
    ap.add_argument("corpus_dirs", nargs="+", help="corpus cache-key dirs (each with manifest.json)")
    a = ap.parse_args()
    svd = load_svd(a.svd)
    inst, core, windows = build_windows(svd)
    loc = Locator(windows)
    results = analyze(a.corpus_dirs, inst, core, loc)
    out = Path(a.out_dir)
    emit(inst, core, results, out / "inventory.toml", out / "inventory.md")


if __name__ == "__main__":
    main()
