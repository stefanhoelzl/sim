# Spike: QEMU plugins for per-site access counts

Status: the spike of [feature 1](../firmware-profile.md) ([its "How"](../firmware-profile.md#how)): can a TCG
plugin of QEMU 11.1.2 give per-site memory-access counts on `mps2-an505`? Study code: a plugin of our own and its
analysis script, in [qemu-access-counts/](qemu-access-counts/). Nothing in `env/` or `tools/` changed.

## Short answer
- **No plugin of QEMU 11.1.2 gives the counts.** `libmem.so` is the only one that sees site, address, width, and
  direction together, and only as a trace line per access. None of them cuts a window. The pinned build installs
  none of them anyway.
- **Our plugin is about 200 lines**, [access-counts.c](qemu-access-counts/access-counts.c). It counts per site by
  region, width, and direction, inside the triggers' window or between two PCs. It builds in one `gcc` command
  against the installed `qemu-plugin.h`.
- **CoreMark's window:** 241 626 745 accesses, 185 548 621 loads and 56 078 124 stores, from 284 sites. 97.1 % go to
  the SRAM region (RAM) and 2.9 % to the code region (loads only). No peripheral access.
- **The counts check out three ways:**
  - The whole-run total equals `libmem.so,inline=on`'s count exactly: 241 634 662.
  - Two runs give byte-identical output.
  - Every site's bytes equal its executions times the bytes its instruction moves, read from the disassembly.
    The exceptions are the IT-block instructions whose condition failed.
- **The cost:** about 2 to 2.6 times plain QEMU's wall time, and 3 times with the execution counts of the check.

## 1. QEMU's plugins
| Plugin | What it gives | Site | Width | Direction | Address | Window |
|---|---|---|---|---|---|---|
| `tests/tcg/plugins/mem.c` (`libmem.so`) | `inline=on` or `callback=on`: one total; `print-accesses=on`: one CSV line per access; `region-summary=on`: reads and writes per 16 KiB region; `track=r\|w\|rw`, `haddr=on` (I/O against RAM) | trace only | trace only | yes | yes | no |
| `contrib/plugins/hwprofile.c` | I/O (MMIO) accesses only, per device; `source=on`: per PC, `pattern=on`: per offset; `track=read\|write`, `match=DEV` | I/O only | no | yes | device offset | no |
| `contrib/plugins/hotpages.c` | reads and writes per page; `sortby=reads\|writes\|address`, `io=on`, `pagesize=N` | no | no | yes | page | no |
| `contrib/plugins/execlog.c` | an execution log with each instruction's accesses; `ifilter`/`afilter` select by mnemonic or address | trace only | no | yes | yes | no |
| `contrib/plugins/cache.c` | cache-model misses per instruction | misses only | no | no | no | no |
| `contrib/plugins/stoptrigger.c` | ends the run at an address or instruction count | - | - | - | - | an end only |

- **A full trace instead of counts:** `libmem.so,print-accesses=on` gives every field. Its output for CoreMark
  alone is 241 M lines (about 15 GB), for a sum our plugin keeps in memory.
- **Installed:** no plugin. `x`'s `build_qemu` (`./x tools`) and `env/Containerfile` run `make install`, which
  installs `include/qemu-plugin.h` but no plugin `.so`. The build compiles `contrib/plugins/*.so` and
  `tests/tcg/plugins/*.so` in the build tree (build log lines 904 to 922 and 3489 to 3499). `./x tools` builds in a
  temporary directory that it deletes afterwards.
- **Proposal, not done** (the human decided against it: the plugin stays study code, never built by `./x tools`;
  [feature 1's "How"](../firmware-profile.md#how)): build our plugin in `./x tools` as its own small build next to
  QEMU's. A function after `build_qemu` compiles the plugin source with the `gcc` command below, against
  `{qemu dest}/include`, into `native/qemu-plugins-<hash of the source>/libaccess-counts.so`. The `stamped` check
  works as for the other builds, so a change to the plugin rebuilds only the plugin, in a second, not QEMU.
  `env/Containerfile` gets the same `gcc` line after QEMU's `make install`. The container has gcc and glib already,
  because QEMU builds there. QEMU's own plugins are not needed. To keep `libmem.so` for the cross-check,
  `build_qemu` would copy `build/tests/tcg/plugins/libmem.so` out of the build tree before `scratch` deletes it.

## 2. The window
No QEMU plugin cuts one. `access-counts.so` has three window modes:
- **`window=bkpt` (default).** At translation it finds `BKPT #1` (`0xBE01`) and `BKPT #2` (`0xBE02`) through
  `qemu_plugin_insn_data`. Counting starts at the first execution of the instruction after `BKPT #1`, so the
  trigger handler's accesses stay out. It ends at the first execution of `BKPT #2`. Both are insn-exec callbacks on
  those two instructions only. A memory callback outside the window returns at once.
  - CoreMark: the window opened and closed once, at `0x100004ae` (the `bx lr` after `BKPT #1` in `start_time`)
    and `0x100004b0` (`stop_time`).
  - The detection assumes that the instruction after `BKPT #1` is first translated after `BKPT #1` itself. That
    holds because the BKPT ends its translation block.
- **`window=pc start=A end=B`.** For any firmware: from the first execution of A to the first execution of B after
  it.
- **`window=all`.** The whole run.

A function's address range from the symbol table is applied afterwards: the output is per site, so a script keeps
the sites inside the range. That gives the function's own accesses, not those of its callees.

The API the plugin uses:
- `qemu_plugin_register_vcpu_tb_trans_cb`
- `qemu_plugin_insn_vaddr`, `qemu_plugin_insn_size`, `qemu_plugin_insn_data`
- `qemu_plugin_register_vcpu_mem_cb`, with a per-site record as user data, so there is no lookup per access
- `qemu_plugin_mem_size_shift`, `qemu_plugin_mem_is_store`
- `qemu_plugin_register_vcpu_insn_exec_cb`, for the window and for `execs=on`

The region is the accessed address's 512 MB region of the Armv8-M memory map (`vaddr >> 29`; the M33 has no MMU, so
vaddr is the physical address):

| Region | Range | Use |
|---|---|---|
| code | `0x0` | flash: the image runs from SSRAM1's alias at `0x10000000` |
| SRAM | `0x2` | RAM: `0x38000000` |
| peripheral | `0x4`, `0x5` | peripherals |
| system | `0xE` | PPB: NVIC, SysTick, SCB |

Output: one TSV line per (site, region, width, direction) with the count and, with `execs=on`, the site's
executions in the window.

Limits, from QEMU's source:
- **Width:** `LDRD`/`STRD` is one 8-byte access (`target/arm/tcg/translate.c` `do_ldrd_load`: `MO_64`).
  `LDM`/`STM`/`PUSH`/`POP` are one 4-byte access per register.
- **Accesses the plugin doesn't see:** exception entry's stacking and the vector fetch. They go through
  `address_space_stl_le`/`address_space_ldl` (`target/arm/tcg/m_helper.c` lines 258, 333, 705), not through TCG.
  So an interrupt's eight stacked words count nowhere. The helper accesses through `cpu_stl_mmu` (lines 639 and
  1101: the FNC_RETURN frame and the lazy FP state) were not checked.
- **One vCPU:** the counters take no lock. `mps2-an505` has one CPU.

## 3. CoreMark's counts
`coremark.elf` of the `qemu-an505` benchmarks:

| | Count |
|---|---:|
| accesses in the window | 241 626 745 |
| loads | 185 548 621 |
| stores | 56 078 124 |
| distinct sites | 284 |

| Region | Accesses | Share | By direction and width |
|---|---:|---:|---|
| code | 6 921 000 | 2.9 % | loads: 1 B 2 424 000 (all `tbb`), 2 B 1 752 000, 4 B 2 745 000 |
| SRAM | 234 705 745 | 97.1 % | loads: 1 B 28 365 000, 2 B 52 647 914, 4 B 97 230 707, 8 B 384 000; stores: 1 B 108 000, 2 B 3 367 717, 4 B 52 272 406, 8 B 330 001 |
| peripheral, system | 0 | 0 % | - |

The whole run (`window=all`) has 241 634 662 accesses from 532 sites. Start-up and the trigger handler add 7 917
accesses.

Two Embench kernels, for the check:

| Kernel | Accesses | Sites | Code region | SRAM region |
|---|---:|---:|---:|---:|
| crc32 | 522 444 015 | 12 | 60.0 % (its table) | 40.0 % |
| nbody | 122 694 036 | 87 | 5.7 % | 94.3 % (8 B: 9.56 M loads, 3.55 M stores) |

The checks:
1. **Against an independent total.** CoreMark with `window=all` against `libmem.so,inline=on`: 241 634 662 =
   241 634 662. `libmem` counts with inline adds, not callbacks, built from the same pinned source.
2. **Repeatability.** Two `window=bkpt` runs: `cmp` finds the two outputs identical.
3. **Per site.** With `execs=on`, `analyze.py --elf` compares each site's bytes with its executions times the bytes
   per execution. It reads the instruction from `arm-none-eabi-objdump`: `ldr*`/`str*` by suffix, `ldrd`/`strd` 8,
   `ldm`/`stm`/`push`/`pop` 4 per register, `tbb` 1, `tbh` 2.
   - CoreMark: 282 sites equal. The other 2, `strbne` in IT blocks, have fewer accesses than executions (54 000 of
     72 000): an execution whose condition fails accesses nothing.
   - crc32: 12 of 12 equal.
   - nbody: 85 equal, plus 2 conditional `pophi`/`popne`.
   - No site differs otherwise, and no site accesses memory without being a known load or store.

## 4. Overhead
Wall time of the whole run, `/usr/bin/time`. The machine was loaded (load average 20 on 16 threads), so the times
are rough:

| | coremark | crc32 | nbody |
|---|---:|---:|---:|
| plain QEMU | 1.8 to 2.2 s | 4.1 to 5.1 s | 2.4 to 2.5 s |
| `access-counts.so` | 3.9 to 4.7 s | 10.4 s | 5.1 s |
| with `execs=on` | 5.9 s | 11.9 s | 8.3 s |
| `libmem.so,inline=on` | 1.9 s | | |
| `libmem.so,callback=on` | 4.3 s | | |

The cost is the callback per access, about 2 to 2.6 times plain QEMU. An inline per-site counter would bring it
near `inline=on`'s, but the region and width are known only at run time. A corpus image that runs a few seconds on
QEMU takes 10 to 20 s with the plugin.

## Reproduce
From the repository root, with `S` a scratch directory:
```sh
I=~/.cache/sim-dev/native/qemu-11.1.2/include
P=specs/planned/memory-access/spikes/qemu-access-counts
gcc -O2 -Wall -shared -fPIC -I$I $(pkg-config --cflags glib-2.0) -o $S/libaccess-counts.so $P/access-counts.c \
    $(pkg-config --libs glib-2.0)
D=$(uv run --no-project python -I tools/bench/build.py --bench qemu-an505 | tail -1)
# the trigger handler's semihosting files: "stop" is written, "go" is read once per stop; plain files suffice
mkdir -p $S/run && cd $S/run && printf ggg > go
timeout 600 ~/.cache/sim-dev/bin/qemu-system-arm -M mps2-an505 -nographic -monitor none -serial null \
    -semihosting-config enable=on,target=native -kernel $D/coremark.elf \
    -plugin $S/libaccess-counts.so,execs=on,out=$S/run/counts.tsv
cat stop   # 120
cd - && uv run --no-project python -I $P/analyze.py $S/run/counts.tsv --elf $D/coremark.elf \
    --objdump ~/.cache/sim-dev/native/arm-gnu-toolchain-15.2.rel1/bin/arm-none-eabi-objdump
```
For the independent total: extract `tests/tcg/plugins/mem.c` from `~/.cache/sim-dev/dl/qemu-src-11.1.2/`'s archive,
build it the same way, and run it with `-plugin $S/libmem.so,inline=on -d plugin` next to
`libaccess-counts.so,window=all`.
