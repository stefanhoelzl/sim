# Interceptors: what isn't built

Status: design, not built. The dma milestone built of this design what a DMA needs, a master with lazy state whose
catch-up the bus calls before an access to a range ([interceptors](../architecture/interceptors.md)); this file holds
the rest, each part with the work that needs it. It is the input of the backlog's `A-caches-fetch-timing`,
`A-mpu-enforce`, and `bus-filter-enforcement`. The milestone's own files are at commit `70e57ea9b`
([planned](README.md#files)).

Every memory access has a master, a target, and any number of interceptors between them. An interceptor is a model that
stands in the way of an access: it lets the access pass, delays it, changes it, refuses it, answers it, or runs
something first. An MPU, a cache, a flash's wait states, a security filter, and a DMA with a lazy transfer are
interceptors. The built ones do the last alone.

```text
 master (a core, a DMA, host code) ──► address, kind, width, instant, master
        │
        ▼
 the interceptors whose window holds the address, in the chip's order
        │   each, for this range, kind, and master:
        │   - its default or another fixed result: pass, pass with n stall cycles, refuse; no call
        │   - a callback: pass (stall, a changed access), refuse, or complete
        ▼
 the target of the address: its bytes, or its callback
```

## What is built
- The chip's list of interceptors in the order an access meets them, ranges that an interceptor sets at run time for
  reads, writes, or both, and the catch-up before an access to one ([the
  catch-ups](../architecture/interceptors.md#the-catch-ups)). Every built interceptor is a master's and may act on the
  whole address space.
- The mark in the route's entry of a page that a range touches, and a bus's own table with the marks
  ([route](../architecture/route.md#a-buss-own-table)). One bit serves any number of interceptors, and five bits of an
  entry are spare.
- The limits that the generated code reads from the context, so that an access at or above the lowest range takes the
  helper and the walk ([access site](../architecture/access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)).

## Concepts
- **Kind:** fetch, read, or write. The built ranges know reads and writes.
- **Window:** the addresses an interceptor may ever act on, a constant of the chip's description, which may overlap the
  targets' windows and other interceptors'. An MPU's is the whole address space, an instruction cache's the code region.
- **Default result:** what an interceptor answers in its window where it configured nothing: pass, with no stall.
- **Fixed result:** a result set for a range in advance, which the framework gives with no call: pass with a number of
  stall cycles, or refuse.
- **Callback:** a range whose accesses call the interceptor, which answers.
- **Free:** an access for which every interceptor passes with no stall and no call, and whose target's bytes are plain.
  The generated code serves it inline.

## The parts left
| Part | Who needs it | What it meets in the code |
|---|---|---|
| a window narrower than the address space | a cache, a flash's wait states | a page in no interceptor's window then keeps the code of a chip that lists none |
| a callback beside the catch-up | a cache | the walk calls catch-ups alone, and they answer nothing |
| the access's master, and a range for some masters only | an MPU, which sees its core's accesses alone; a security filter | no access carries its master, and host code and a core share `Bus::read` |
| a fixed result, and a refusal | an MPU, a security filter | a walk can't end an access |
| a stall | a cache, a flash's wait states | a block's cycles are constants, and a master's transfer has one instant |
| a fetch as a kind | an instruction cache, an MPU | the translator reads code ahead of what runs, maybe once, with no instant |
| a changed access | remapping, security attributes | the route is taken before the walk |
| an interceptor that completes an access | a cache that holds data | the access always goes on to its target |
| the reusable answer | an instruction cache | [below](#a-result-that-depends-on-history) |
| an interceptor that is no master's | an MPU, a cache | a view reaches the bus through its slot, and [the turn](../architecture/interceptors.md#the-turn) goes by a master's |

### The users
| Model | Window | Its ranges |
|---|---|---|
| MPU | everything, its core's accesses only | fixed results: a refusal outside the allowed regions |
| security filter | the memories and peripherals it guards | fixed results |
| flash wait states | the flash | a fixed stall, or a callback while the flash is busy |
| instruction cache | the code region, its core's fetches | callbacks on cacheable ranges while enabled |

### An access with every part
The helper of the core, a master's transfer, and host code's access take the one walk. It tests for each interceptor of
the page, a constant, whether it configured anything there, data. An interceptor at its default costs that test. A fixed
result applies with no call: a stall adds to the access's time, a refusal ends the walk. A callback gets the access and
answers. Then the target answers.

The windows, the list, and the order are constants of the chip's type, so the compiler knows which models can act on a
page, a call into one is direct, and the checks of the windows stay at compile time. What an interceptor configured is
data of the bus: per range, kind, and master, a fixed result or a callback, nothing at a chip's start.

### A result that depends on history
Nobody can set a cache's hit or miss of one line in advance. Its callback's answer says whether later accesses get the
same answer while a word of the interceptor keeps a value; the generated code then tests the word at the block's entry
and makes no call. A fetch has a constant address, so this serves an instruction cache.

### Additions to the lazy transfers
- **A lazy model written by hand,** without `Transfers`, has to know whether bytes are plain and whether an access would
  call an interceptor. The framework's own test (`View::plain`) is private; it becomes public with the first such model.
- **A read of a register that needs no bytes.** Before each poll of a lazy master's register the bus moves the units
  due. Where a read asks only for their count, the framework could leave the bytes: `dmabench-2d-poll` took 283 M host
  instructions in place of 506 M on a prototype (`specs/planned/dma/lazy-transfers.md` at `70e57ea9b`, "Questions for the
  human").

## Open questions
- Whether an interceptor gets the result of an access, as the code tracking sees a write's. No built one needs it.
- How the units that a catch-up moves pass the other interceptors. Built: they pass none, and two masters whose ranges
  overlap run eagerly.

## Limits
- **Data accesses behind a data cache** have no fast path: a callback per access, or a test at each site. A flag
  tested at each site costs CoreMark 9.6 % of its host instructions, a range test 18.9 %, a limit read from the
  context 3.9 % of its host cycles (`specs/planned/dma/spikes/watches/forms.md` and, for the limit,
  `specs/planned/dma/watches-engine.md` at `70e57ea9b`). The STM32U585 has no data cache before its internal memories.
- **An MPU that an operating system rewrites at each task switch** writes the limits at each switch; whether one limit
  per memory serves its regions, the MPU's work measures.
- **Free ranges in pieces:** the site tests one interval per memory. An MPU region that cuts a RAM leaves one piece
  inline.
- **An MPU's enable** marks every page of the chip's windows, about 3 000 entries on the bench machine, an estimate.
- **A target can't change its ranges at run time.** The mark of a page could say it too, at no cost until a model does;
  no model needs it.

## Decisions
The human's, 2026-12-30 and 2026-12-31.
- One kind of interceptor, which acts on ranges; an access carries its master and its kind, and a range names the ones
  it applies to. Why: an MPU, a cache, and a DMA all act on memory ranges; that a core's MPU sees no DMA access is a
  filter.
- A static window, a default result, and ranges configured at run time, each a fixed result or a callback. Why: it's the
  form a target has, a plain value or a callback, and results known in advance serve the fast path, which most accesses
  must take.
- The order of the interceptors is static. Why: it follows the hardware.
- A change reaches the inline access by a limit read from the context, with no check at a block's entry and no second
  version of a block. Why: one way for a rare change and a frequent one, and a way left open for an MPU under an
  operating system.
- Each part is built with the work that needs it. Why: a stall and a fetch have no mechanism in the code, and nothing
  built uses one.
- The name is interceptor, not watcher and not stage. Why: it may stop or change an access, not only see it.
