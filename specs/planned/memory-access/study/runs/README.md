# The study's measured runs

Runs 2 and 3 of [the report's weights that need runs](../report.md#weights-that-need-runs): programs of the study,
each built on the bench's `qemu-an505` platform layer and counted on QEMU's `mps2-an505` with the spike's plugin
([qemu-access-counts.md](../../spikes/qemu-access-counts.md)). Run 2 measures the share of call frames and context
saves in system code; run 3 measures Mbed TLS's handshake against its bulk data. The programs are study code: they
copy nothing from the projects, and they build the projects' pinned sources unmodified.

## Files
| Path | Holds |
|---|---|
| `runs.py` | builds the plugins and each program, runs each window twice and the whole run with `libmem.so`, writes the summaries |
| `count.py` | the counts of one window: all, SP-relative, context-switch code, exception entries, per group of source files |
| `table.py` | the table of every summary |
| `common/` | the start-up with the RTOS vectors and a trigger entry for either stack, and the triggers as functions |
| `freertos/` | run 2: three tasks passing messages through two queues |
| `lwip/` | run 2: a TCP client and an echo server over the loopback interface |
| `nanopb/` | run 2: a telemetry message encoded and decoded |
| `mbedtls/` | run 3: a TLS client and server over a memory transport |

## Commands
From the repository root. Everything runs natively, with the QEMU and the Arm GNU toolchain that `./x tools`
installs and the host's `gcc` and glib for the plugins; the outputs go to `target/memory-access-runs/`.

```sh
mkdir -p target/memory-access-runs
# QEMU's libmem plugin, for the check of the totals: one file of the pinned QEMU archive
tar -xJf ~/.cache/sim-dev/dl/qemu-src-11.1.2/qemu-11.1.2.tar.xz -C target/memory-access-runs \
    qemu-11.1.2/tests/tcg/plugins/mem.c
uv run --no-project python -I specs/planned/memory-access/study/runs/runs.py plugins
uv run --no-project --with jinja2==3.1.6 python -I specs/planned/memory-access/study/runs/runs.py all            # -Os, newlib-nano
uv run --no-project --with jinja2==3.1.6 python -I specs/planned/memory-access/study/runs/runs.py all --opt O2
uv run --no-project --with jinja2==3.1.6 python -I specs/planned/memory-access/study/runs/runs.py all --opt Os-newlib
uv run --no-project python -I specs/planned/memory-access/study/runs/table.py --groups
```

`all` takes program names (`freertos`, `lwip`, `nanopb`, `mbedtls`) to run some. The sources are the corpus's
pinned trees in `~/.cache/sim-dev/cache/src-aside/` (`./x corpus SUITE` fetches one). Per program and option,
`target/memory-access-runs/<opt>/<program>/` holds the ELF, the build log, each window's two outputs, QEMU's logs,
the spike's site check (`analyze-<window>.log`), and `summary.json`.

## How a program is built and counted
- **Build.** The pinned `arm-none-eabi-gcc` of `./x tools`, with the bench's flags (`tools/bench/build.py`):
  `-mcpu=cortex-m33 -mthumb -mfloat-abi=soft`, newlib-nano, linked by the bench's `qemu-an505` linker script. The
  optimization is `-Os` (firmware's usual build), `-O2` (the bench's), or `-Os` with the full newlib (`Os-newlib`).
  Upstream sources compile unmodified, with warnings off (`-w`); ours with `-Wall -Wextra -Werror`. Unlike the bench, no
  `-ffreestanding`: it turns off the builtin `memcpy` and `memset`, and every fixed-size copy and every unaligned
  word read through `memcpy` becomes a call into the C library, which a firmware build inlines.
- **The window.** `study_start()` and `study_stop()` (`common/study.h`) execute `BKPT #1` and `BKPT #2` around the
  steady state, after a warm-up. They are functions of their own: the plugin opens the window only where QEMU
  translates the instruction after `BKPT #1` after the BKPT itself, which inline triggers in a loop break. The
  fault entry (`common/startup.c`) takes the frame from the stack the trigger ran on, so a task on the process stack
  can trigger; bench's `trigger()` does the rest.
- **Determinism.** QEMU runs with `-icount shift=6,sleep=off`: SysTick then fires at the same instruction in every
  run.
- **SP-relative sites.** From the disassembly: `push`, `pop`, `vpush`, `vpop`, a `ldm` or `stm` on `sp`, and a load
  or store whose address is `[sp, ...]`. That is the report's `call-frames` pattern: registers saved and restored,
  locals and spills.
- **Context-switch code.** The accesses of the port's `PendSV_Handler`, `SVC_Handler`, `vPortSVCHandler_C`,
  `vRestoreContextOfFirstTask`, and `vStartFirstTask`: the save of r4 to r11, the stack limit, and `EXC_RETURN`
  through the process stack's pointer in `r0`, not `sp`. The report's `context-save` pattern.
- **Frames and saves** are the SP-relative accesses plus the context-switch code's other accesses.
- **Exception stacking** isn't an access the plugin sees (the spike's
  [window](../../spikes/qemu-access-counts.md#2-the-window)). `count.py` counts the entries of `PendSV_Handler`,
  `SysTick_Handler`, and `SVC_Handler` (the executions of their first instruction) and adds 8 words stored and 8
  loaded per entry **[S]**, for the share "with stacking". That is an upper bound: a tail-chained entry stacks
  nothing, so the share with stacking is at most the figure.
- **Checks**, per program and option: the window's two runs give byte-identical outputs; every site's bytes equal its
  executions times the bytes its instruction moves (the spike's `analyze.py --elf`), apart from conditional
  instructions in IT blocks; the whole run's total of `access-counts.so` equals `libmem.so,inline=on`'s.

## Run 2: call frames and context saves
The programs:
- **FreeRTOS** V11.3.3, the `ARM_CM33_NTZ` port in the Secure state, without the MPU, the FPU, or TrustZone, `heap_4`,
  preemption, SysTick at 1 kHz, the stack check with 4 guard words, no `configASSERT`. A producer (priority 1) sends
  a 16-byte message to a queue; a worker (2) checks it and sends a 16-byte result to a second queue; a consumer (3)
  folds it into a checksum. Each message takes four switches. Window: 2 000 messages after 100.
- **lwIP** 2.2.1, `NO_SYS`, the raw API, IPv4 and TCP, the loopback interface, checksums in software, MSS 1 460. A
  client writes 1 KB; an echo server in the same instance writes it back; the client checks it and sends the next.
  The main loop polls the loopback, runs the timeouts, and advances the time by 1 ms. Window: 400 rounds after 20.
- **nanopb** 0.4.9.3: a telemetry message ([telemetry.proto](nanopb/telemetry.proto): 8 readings, 16 packed
  samples, a name, 32 bytes, about 260 bytes encoded) filled, encoded into a buffer, decoded, and checked. Its
  descriptors are written by hand in the generator's form, since neither the host nor the dev container has
  `protoc`. Window: 500 messages after 10.

| Program, option | Accesses | SP-relative | Switch code, other | Frames and saves | With stacking, at most |
|---|---:|---:|---:|---:|---:|
| FreeRTOS `-Os` | 2 119 462 | 683 376 | 208 000 | 891 376 = 42.1 % | 45.5 % |
| FreeRTOS `-O2` | 2 003 960 | 576 122 | 208 000 | 784 122 = 39.1 % | 42.9 % |
| FreeRTOS `Os-newlib` | 1 893 766 | 650 168 | 208 000 | 858 168 = 45.3 % | 48.9 % |
| lwIP `-Os` | 5 312 905 | 481 310 | - | 481 310 = 9.1 % | - |
| lwIP `-O2` | 5 245 297 | 423 708 | - | 423 708 = 8.1 % | - |
| lwIP `Os-newlib` | 2 788 105 | 474 110 | - | 474 110 = 17.0 % | - |
| nanopb `-Os` | 13 498 156 | 7 633 881 | - | 7 633 881 = 56.6 % | - |
| nanopb `-O2` | 11 338 313 | 5 912 357 | - | 5 912 357 = 52.1 % | - |
| nanopb `Os-newlib` | 12 307 454 | 7 265 349 | - | 7 265 349 = 59.0 % | - |

**[M]** `uv run --no-project python -I specs/planned/memory-access/study/runs/runs.py all freertos lwip nanopb`,
and with `--opt O2` or `--opt Os-newlib`. Every check held: identical outputs, no site that differs, and the whole
runs' totals equal `libmem.so`'s (`-Os`: 2 237 294, 5 595 033, and 13 771 136).

What the counts show:
- **FreeRTOS:** 1 060 accesses per message, 446 of them frames and saves. The switch code moves 26 words per switch
  (8 000 `PendSV` entries, 208 000 accesses); the stacking adds at most 16 more. The kernel's functions take 56 %,
  the port's critical sections and switch 29 %, `memcpy` of the queue items 14 %, the tasks' own code 2 %.
- **lwIP:** 13 282 accesses per 1 KB round trip. newlib-nano's `memcpy` copies byte by byte and takes 63 % (four
  copies of each kilobyte: the client's and the server's write, and the loopback's of each direction); the
  checksum 17 %; TCP 9 %. With the full newlib's word copies, `memcpy` falls to 30 % and the frames rise to 17 %.
- **nanopb:** 27 000 accesses per message, 57 % SP-relative: the encoder and decoder keep the field iterator, the
  stream, and the varint's bytes in locals, and call per field and per byte (`pb_write`, `pb_readbyte`,
  `buf_read` through the stream's function pointer).
- **The C library and the optimization** move each share: newlib-nano's byte copies halve lwIP's frames, and
  `-O2` inlines more and lowers each share by 1 to 4.5 points.

## Run 3: Mbed TLS's handshake against its bulk data
The program ([mbedtls/main.c](mbedtls/main.c)): Mbed TLS 4.3.0 with TF-PSA-Crypto's built-in drivers, a TLS 1.3 client
and server in one image over two 16 KB byte rings. One handshake: `TLS_AES_128_GCM_SHA256`, ECDHE on secp256r1, the
server's self-signed ECDSA P-256 certificate verified by the client, no session tickets, no time. Then the client
writes 4 KB of application data, and the server reads and checks it. CTR_DRBG draws from a fixed generator, so every
run makes the same keys; the heap is Mbed TLS's buffer allocator on 96 KB. The heap, PSA Crypto, the key and
certificate, and both contexts are set up before the window.

The build:
- **Driver wrappers.** The pin has no `framework` submodule, so `program.py` renders TF-PSA-Crypto's two
  driver-wrapper templates with jinja2, into `target/memory-access-runs/mbedtls-generated/`. The host's Python has
  no jinja2, so run 3's commands add it at the dev image's pin (`--with jinja2==3.1.6`).
- **Configuration.** [study_crypto_config.h](mbedtls/study_crypto_config.h) and
  [study_tls_config.h](mbedtls/study_tls_config.h). `tf_psa_crypto_config.c` and `mbedtls_config.c` only check a
  configuration against generated lists and aren't compiled.
- **The key and certificate** ([mbedtls/credentials.c](mbedtls/credentials.c)), made once in the container and
  turned into C arrays:

  ```sh
  openssl ecparam -name prime256v1 -genkey -noout -outform DER -out key.der
  openssl req -new -x509 -key key.der -keyform DER -subj /CN=study-server -days 36500 -sha256 -outform DER \
      -out cert.der
  ```

The windows: `total` from `BKPT #1` to `BKPT #2` around both phases; `handshake` and `bulk` with the plugin's
`window=pc` between the marker functions `handshake_begin` and `handshake_end`, and `bulk_begin` and `bulk_end`. The
groups are by the file that defines each function: A4 `cipher` is `aes.c`, `gcm.c`, the cipher layers, and
`ctr_drbg.c`; A5 `hash` is `sha256.c`, `sha512.c`, `md.c`, and the PSA hash and MAC layers; A6 `bignum` is
`bignum*.c`, `ecp*.c`, `ecdsa.c`, and the PSA ECC layer; `libc` is newlib-nano's `memcpy` and `memset`.

| Window, option | Accesses | A4 `cipher` | A5 `hash` | A6 `bignum` | `libc` | allocator | SP-relative |
|---|---:|---:|---:|---:|---:|---:|---:|
| total `-Os` | 26 366 903 | 589 359 | 141 442 | 16 463 780 | 8 672 884 | 422 290 | 27.2 % |
| handshake `-Os` | 25 733 744 | 113 847 | 141 442 | 16 463 780 | 8 542 086 | 417 786 | 27.4 % |
| bulk `-Os` | 633 159 | 475 512 | 0 | 0 | 130 798 | 4 504 | 20.8 % |
| total `-O2` | 23 685 943 | 391 380 | 185 030 | 13 977 792 | 8 670 226 | 401 831 | 22.0 % |
| handshake `-O2` | 23 219 761 | 82 094 | 185 030 | 13 977 792 | 8 539 684 | 397 387 | 22.0 % |
| bulk `-O2` | 466 182 | 309 286 | 0 | 0 | 130 542 | 4 444 | 19.3 % |

**[M]** `uv run --no-project --with jinja2==3.1.6 python -I specs/planned/memory-access/study/runs/runs.py all
mbedtls`, and with `--opt O2`. Every check held: identical outputs, no site that differs, the whole runs' totals equal
`libmem.so`'s (26 592 147 and 24 027 791), and the handshake and bulk windows add up to the total. The other groups (TLS, X.509,
PSA's core, the program) take 0.1 % or less of the total each.

What the counts show:
- **The handshake is 97.6 % of the accesses** (98.0 % at `-O2`); 4 KB of AES-GCM records are 2.4 %, 154.6 accesses
  per byte at `-Os` (633 159 / 4 096), of which the cipher group's are 116 (475 512 / 4 096).
- **The C library's third is bignum's.** newlib-nano's `memcpy` and `memset` copy and clear byte by byte. Of their
  calls in the handshake, about 93 % come from `bignum.c`, `bignum_core.c`, and `ecp_curves.c` and 5 % from the
  allocator's `calloc` (a count of calls by caller, not of bytes). The handshake is then about 95 % bignum (with
  93 % of the library's accesses, (16 463 780 + .93 x 8 542 086) / 25 733 744 = 94.8 %; with all of them 97.2 %),
  0.4 % cipher, and 0.5 % hash. The report gives all of the library's accesses to A6.
