"""Run 1's counts of one window (../README.md, "Run 1"): the register accesses of access-counts.so's output, each
site classified by its context into the report's classes R1 to R6, and counted in events: a poll loop's entry is one
event whatever its polls, and every other execution of a register access is one event.

A register access is one to the peripheral region (0x4000_0000 to 0x5FFF_FFFF: the CMSDK UART, timers, GPIO, and
FPGA I/O) or to the system region (0xE000_0000 up: the SCS, with SysTick, the NVIC, and the SCB). Each site is
classified by the function it is in and its direction (CLASSES, from the disassembly and Zephyr's driver source); a
site that no entry names fails the count. A poll site is a loop head: a branch after it returns to it. The loop's
entries are the executions of the instruction before the site (the fall-through into the loop), its polls the
site's executions.

  uv run --no-project python -I registers.py COUNTS.tsv --elf ELF --objdump OBJDUMP [--nm NM] [--json]
"""
import argparse, bisect, collections, json, re, subprocess, sys

PERIPHERAL, SYSTEM = "2", "7"  # access-counts.so's regions: address >> 29
CLASS_NAMES = {"R1": "poll", "R2": "time base", "R3": "ISR status", "R4": "data path", "R5": "write stream",
               "R6": "setup"}

# function -> {direction: (class, poll loop, note)}; the direction "any" for both
CLASSES = {
    # drivers/serial/uart_cmsdk_apb.c
    "uart_cmsdk_apb_poll_out": {"load": ("R1", True, "STATE until TX not full"),
                                "store": ("R1", False, "DATA after the poll")},
    "uart_cmsdk_apb_irq_rx_ready": {"load": ("R3", False, "STATE and CTRL in the RX interrupt")},
    "uart_cmsdk_apb_fifo_read": {"load": ("R4", False, "STATE per byte and DATA pop"),
                                 "store": ("R3", False, "INTCLEAR, W1C of the RX interrupt")},
    # drivers/timer/cortex_m_systick.c: the kernel's time base
    "elapsed": {"any": ("R2", False, "SysTick VAL, CTRL, VAL: the wrap-safe read")},
    "sys_clock_set_timeout": {"any": ("R2", False, "SysTick VAL reads, LOAD and VAL writes at each idle entry")},
    "sys_clock_isr": {"any": ("R2", False, "SysTick in its interrupt")},
    # drivers/gpio/gpio_mmio32.c
    "gpio_mmio32_port_toggle_bits": {"any": ("R5", False, "FPGAIO LED register read-modify-write per period")},
    # arch/arm/core/cortex_m: the scheduler's PendSV through the SCB's ICSR
    "z_arm_int_exit": {"any": ("R5", False, "ICSR PENDSVSET read-modify-write at an interrupt's exit")},
    "z_swap_irqlock": {"any": ("R5", False, "ICSR PENDSVSET read-modify-write at a thread's swap")},
    "z_arm_pendsv": {"any": ("R5", False, "ICSR PENDSVCLR write in the switch")},
}
SCHEDULER = {"z_arm_int_exit", "z_swap_irqlock", "z_arm_pendsv"}  # the variant without the scheduler's SCS accesses


def read(path):
    rows = []
    for line in open(path):
        if line.startswith("#"):
            continue
        pc, region, size, d, n, execs = line.rstrip("\n").split("\t")
        rows.append((int(pc, 16), region, d, int(n), int(execs)))
    return rows


def disassembly(objdump, elf):
    out = subprocess.run([objdump, "-d", elf], capture_output=True, text=True, timeout=300, check=True).stdout
    insns = {}
    for line in out.splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s+(?:[0-9a-f]{4} ?){1,2}\s+(\S+)\s*(.*)", line)
        if m:
            insns[int(m[1], 16)] = (m[2], m[3])
    return insns


def symbols(nm, elf):
    """Sorted (address, name) of the text symbols; the assembly functions have no size, so a site's function is
    the nearest symbol at or before it."""
    out = subprocess.run([nm, "-n", "--defined-only", elf], capture_output=True, text=True, timeout=300,
                         check=True).stdout
    return [(int(m[1], 16) & ~1, m[2]) for m in re.finditer(r"^([0-9a-f]+) [tTwW] (\S+)$", out, re.M)]


def poll_entries(pc, insns, execs):
    """(entries, polls) of the poll loop whose head is PC, or None if no branch within 32 bytes after it returns to
    it."""
    addrs = sorted(insns)
    i = bisect.bisect_left(addrs, pc)
    for a in addrs[i + 1:]:
        if a > pc + 32:
            return None
        mnem, ops = insns[a]
        if mnem.startswith("b") and re.match(rf"\s*{pc:x}\b", ops):
            return execs.get(addrs[i - 1], 0), execs.get(pc, 0)
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("counts")
    ap.add_argument("--elf", required=True)
    ap.add_argument("--objdump", required=True)
    ap.add_argument("--nm")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    nm = a.nm or re.sub(r"objdump$", "nm", a.objdump)
    rows = read(a.counts)
    insns = disassembly(a.objdump, a.elf)
    syms = symbols(nm, a.elf)
    starts = [s[0] for s in syms]
    execs = {pc: x for pc, _, _, _, x in rows}
    total = sum(n for _, _, _, n, _ in rows)

    sites, unknown = [], []
    for pc, region, d, n, x in rows:
        if not n or region not in (PERIPHERAL, SYSTEM):
            continue
        i = bisect.bisect_right(starts, pc) - 1
        func = syms[i][1] if i >= 0 else "?"
        rule = CLASSES.get(func, {})
        cls = rule.get(d) or rule.get("any")
        mnem, ops = insns.get(pc, ("?", ""))
        site = {"pc": f"0x{pc:08x}", "function": func, "insn": f"{mnem} {ops}".strip(), "dir": d,
                "region": "peripheral" if region == PERIPHERAL else "system", "accesses": n, "execs": x}
        if not cls:
            unknown.append(site)
            continue
        site["class"], poll, site["note"] = cls
        site["events"] = n
        if poll:
            loop = poll_entries(pc, insns, execs)
            if loop is None:
                sys.exit(f"registers: {site['pc']} in {func} is no loop head")
            site["events"], site["polls"] = loop
        site["scheduler"] = func in SCHEDULER
        sites.append(site)
    if unknown:
        sys.exit("registers: sites no class names:\n" + "\n".join(
            f"  {s['pc']} {s['function']} {s['insn']} {s['dir']} {s['accesses']}" for s in unknown))

    def shares(selected):
        by = collections.defaultdict(lambda: {"sites": 0, "accesses": 0, "events": 0})
        for s in selected:
            c = by[s["class"]]
            c["sites"] += 1
            c["accesses"] += s["accesses"]
            c["events"] += s["events"]
        events = sum(c["events"] for c in by.values())
        accesses = sum(c["accesses"] for c in by.values())
        return {"accesses": accesses, "events": events,
                "classes": {k: dict(by[k], event_share=round(by[k]["events"] / events, 4) if events else 0,
                                    accesses_per_event=round(by[k]["accesses"] / by[k]["events"], 3)
                                    if by[k]["events"] else 0)
                            for k in CLASS_NAMES}}

    polls = [{"pc": s["pc"], "function": s["function"], "entries": s["events"], "polls": s["polls"],
              "polls_per_entry": round(s["polls"] / s["events"], 3) if s["events"] else 0}
             for s in sites if "polls" in s]
    result = {"window_accesses": total, "all": shares(sites),
              "without_scheduler": shares([s for s in sites if not s["scheduler"]]),
              "polls": polls, "sites": sites}
    if a.json:
        print(json.dumps(result, indent=1))
        return
    r = result["all"]
    print(f"window accesses {total}; register accesses {r['accesses']} "
          f"({100 * r['accesses'] / total:.2f} %), events {r['events']}")
    for k, c in r["classes"].items():
        w = result["without_scheduler"]["classes"][k]
        print(f"  {k} {CLASS_NAMES[k]:12} sites {c['sites']:2}  accesses {c['accesses']:7}  events {c['events']:7}  "
              f"{100 * c['event_share']:5.1f} %  per event {c['accesses_per_event']:.2f}  "
              f"(without the scheduler {100 * w['event_share']:5.1f} %)")
    for p in polls:
        print(f"  poll {p['pc']} {p['function']}: {p['entries']} entries, {p['polls']} polls, "
              f"{p['polls_per_entry']} per entry")
    for s in sites:
        print(f"  {s['pc']} {s['class']} {s['function']:30} {s['dir']:5} {s['accesses']:6} events {s['events']:6}  "
              f"{s['insn']}  ({s['note']})")


main()
