# Interceptors: models on the way of a memory access

Status: concept, agreed by the human in the design conversation of 2026-12-30 as far as [Decisions](#decisions) says,
the milestone read's findings decided; [Open questions](#open-questions) are the human's, in feature 9's note. Not designed in detail, not built; the general path's cost measured ([the spike](spikes/interceptors/general-path.md)). Milestone:
[dma](README.md), in place of its features 6a, 6b, and 7.

Every memory access has a master, a target, and any number of interceptors between them. An interceptor is a model
that stands in the way of an access: it lets the access pass, delays it, changes it, refuses it, or runs something
first. An MPU, a cache, a flash's wait states, a security filter, and a DMA with a lazy transfer are interceptors. An
interceptor has the form a target has: a window fixed at compile time, a default result that the framework knows
without a call, and ranges with a callback or another result. A target's ranges are constants, as today; an
interceptor configures its ranges at run time. The generated code serves by itself every access on which nobody has
work.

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
        │
        ▼
 after a write: did it change translated code?
```

## Concepts
- **Master:** who makes an access: a core, a DMA, or host code, which stands for a debugger's access port. The
  access carries it. It's [the concept's master](concept.md#concepts).
- **Kind:** fetch, read, or write.
- **Target:** the model whose window holds the address and that owns the window's bytes; it answers last. Targets'
  windows lie apart, as today ([memory](../../architecture/memory.md)).
- **Interceptor:** a model of the chip's list of interceptors. Its window may overlap the targets' windows and other
  interceptors' windows.
- **Window:** the addresses a target owns or an interceptor may ever act on, a constant of the chip's description. An
  MPU's and a DMA's is the whole address space, an instruction cache's the code region.
- **Order:** the interceptors' positions in the chip's list, which follow the hardware, for example MPU, cache,
  security filter. Where two interceptors act on one access, the earlier goes first.
- **Default result:** what a target or an interceptor answers in its window where it configured nothing: a target's is
  its bytes, an interceptor's is to pass with no stall.
- **Fixed result:** a result set for a range in advance, which the framework gives with no call: pass with a number of
  stall cycles, or refuse.
- **Callback:** a range whose accesses call the model. A target's register callback is one; so are a cache's lookup and
  a lazy DMA's catch-up.
- **Free:** an access for which every interceptor passes with no stall and no call, and whose target's bytes are plain.
  The generated code serves it inline.

## How it works
### What is static and what is data
The windows, the list of interceptors, and their order are constants of the chip's type. So the compiler knows which
models can act on each page, a call into a model stays a direct call, and the checks of the windows stay at compile
time ([route](../../architecture/route.md)). A page in no interceptor's window
keeps the code it has today.

A target's ranges stay constants of its code (`MemoryView::RANGES`). What each interceptor configured inside its
window is data of the bus: per range, kind, and master, a fixed result or a callback, nothing at a chip's start. A
mark in the route's entry of a page, in its spare bits, says that an interceptor configured something on it; an access
on the general path tests it, three host instructions with the compare of its own table's length, and where it's clear
goes on as today
([the spike](spikes/interceptors/general-path.md), form `field`). The marks are a bus's, so a bus has the chip type's
table until its first change and then one of its own, 8 MB of address space, built from what its interceptors
configured; a clone builds its own. A master's wake-up reads the bus's table at each transfer. A chip with an MPU and a cache costs that test until firmware
enables them, and a chip that lists no interceptor nothing.

### An access on the general path
The helper of the core, a master's step, and host code's access take one walk. It finds the interceptors of the
address's page, a constant, and tests for each whether it configured anything there, data. An interceptor at its
default costs that test. A fixed result is applied with no call: a stall adds to the access's time, a refusal ends the
walk. A callback gets the access and answers. Then the target answers as today.

### The fast path
The generated code serves an access inline while it's free. On a chip that lists an interceptor, each inline access
compares with a limit that it reads from the context, where a chip that lists none keeps its immediates
([access site](../../architecture/access-site.md)). A change of what an interceptor configured writes the limits of
the memories it touches: an access above a limit takes the site's cold path and the helper, and so the walk. No code
is discarded and none is translated again, for a rare change and a frequent one alike.

Measured for feature 6b on a lazy DMA ([the three forms](spikes/watches/forms.md), form 1, and
[the engine's note](watches-engine.md#goal)): with nothing configured CoreMark takes 3.9 % more host cycles and
Embench 3.4 % in the median, single programs up to 10 %, at under 1 % more host instructions; while transfers stand,
`copy` takes 8.6 % more and `2d-irq` 35.6 %, on an older prototype.

### A result that depends on history
A cache's hit or miss of one line can't be set in advance. Its callback's answer says whether later accesses get the
same answer, while a word of the interceptor keeps a value; the generated code then tests the word at the block's
entry and makes no call. A fetch has a constant address, so this serves an instruction cache. This is the caches
workspace's draft, `specs/planned/memory-access-stages.md`, not committed, whose "stage" is an interceptor.

### A model with lazy state
A lazy DMA moves no byte until something could notice. Its interceptor has a catch-up, one function that brings its
transfers up to an instant. The model never calls it; the framework does, and says how far: whether the unit due at
exactly this instant counts, by whose turn it is at the instant ([the turn](watches.md#who-acts-and-how-far-a-catch-up-goes)).

| The framework calls the catch-up | Covers |
|---|---|
| before any function of the model itself | an access to its registers, its wake-up, its reaction to a line |
| before an access to a range the model configured | the buffers; every write into a flash that a transfer reads |
| when control returns to host code | a test or a debugger that reads bytes, which is no access |

The test before a model's function, whether it has lazy state standing, is compiled only for a model whose interceptor
has a catch-up. The framework's own lazy transfers are written against this interface.

### The users
| Model | Window | Its ranges |
|---|---|---|
| a peripheral, a RAM, a flash (targets) | its own, apart from the others | constants: callbacks on registers, the rest its bytes |
| MPU | everything, its core's accesses only | fixed results: a refusal outside the allowed regions |
| security filter | the memories and peripherals it guards | fixed results |
| flash wait states | the flash | a fixed stall, or a callback while the flash is busy |
| instruction cache | the code region, its core's fetches | callbacks on cacheable ranges while enabled |
| lazy DMA | everything, every master | callbacks on a transfer's ranges and on its own registers, for the transfer's time |
| code tracking (the engine) | everything, writes | the write limits, as today |

## What this milestone builds
Only what a DMA needs (the human, 2026-12-30); its users are the framework's lazy transfers on `BenchDma` and on the
test DMA.
- **Built:** an interceptor with its place in the order; ranges configured at run time, for reads, writes, or both;
  a lazy model's catch-up with its three triggers, which is what an access to a range calls before it passes; the
  page's mark; the limit read from the context ([feature 9's public API](interceptors-bus.md#the-public-api)).
- **On paper, each with the work that needs it:** a window narrower than the address space and a callback beside the
  catch-up (a cache); the access's master, a fixed result, a refusal, and a range for some masters only (an
  MPU, a security filter); a stall (a cache, a flash's wait states), which no part of the code has a way for: a
  block's cycles are constants, and a master's transfer has one instant; a fetch as a kind (an instruction cache),
  since the translator reads code ahead, once, with no instant; a changed access (remapping, security attributes); an
  interceptor that completes an access (a cache that holds data); the reusable answer
  ([A result that depends on history](#a-result-that-depends-on-history)).
- **A fetch** stays as it is, with the lazy transfer's rule of [the concept](concept.md#translated-code): the code
  translated from a transfer's output is discarded, and a fetch from an output makes the transfer eager.

## Limits
- **Data accesses behind a data cache** have no fast path: a callback per access, or a test at each site. A flag tested
  at each site costs CoreMark 9.6 % of its host instructions, a range test 18.9 %, a limit read from the context 3.9 %
  of its host cycles ([the three forms](spikes/watches/forms.md)). The STM32U585 has no data cache before its internal
  memories.
- **A limit is an upper bound** of a memory's free bytes: what an interceptor configures in the middle of a memory
  sends every access above it to the helper.
- **An MPU that an RTOS rewrites at each task switch** writes the limits at each switch; whether one limit per memory
  serves its regions, the MPU's work measures.
- **Free ranges in pieces:** the site tests one interval per memory inline and up to seven more in its cold path. An
  MPU region that cuts a RAM leaves one piece inline.
- **A target can't change its ranges at run time.** The mark of a page could say it too, at no cost until a model
  does; no model needs it.
- **Not measured:** the walk on a marked page, and a change's own cost; an MPU's enable writes about 3 000 entries on
  the bench machine, an estimate.

## The spike before the design
Feature 8 measured what the concept costs where it changes the general path
([its report](spikes/interceptors/general-path.md)).
- **The test of what an interceptor of the whole address space configured,** as a mark in the route's entry: one host
  instruction an access, at most 1.5 % of a benchmark's host instructions, no host cycles that a measurement shows,
  the same for one interceptor and for two. A chip that lists none keeps its counts.
- **A target's ranges as data of the bus,** in the cheapest of seven forms: 2 to 6 % of the register kernels' host
  instructions and 1 to 9 % of their host cycles, 54 % in `config`. So the targets' ranges stay constants.

## Open questions
For the human, in order.
1. **How a catch-up moves bytes.** It changes other targets' bytes in bulk, where a master's wake-up makes one
   transfer at a time; and the rule for the interceptors that the moved units would pass.
2. **After the access:** the code tracking sees a write's result. Whether an interceptor gets the result too.

## Decisions
The human's, 2026-12-30.
- The rest of the milestone is general memory access, not watches for DMA alone. Why: which model acts on which range
  isn't static: a DMA, a cache, and an MPU each break that assumption.
- One kind of interceptor, which acts on ranges. An access carries its master and its kind, and a range names the ones
  it applies to. Why: an MPU, a cache, and a DMA all act on memory ranges; that a core's MPU sees no DMA access is a
  filter.
- A target's ranges stay static, and only interceptors configure ranges at run time; this replaces the decision of
  the same day that targets use the same mechanism. Why: the spike shows that a target's ranges as data cost register
  code up to 9 % of its host cycles, and no model changes its ranges.
- An interceptor has a static window and a default result, and configures ranges at run time: a fixed result or a
  callback. Why: it's the form a target has, a plain value or a callback, and results known in advance serve the fast
  path, which most accesses must take.
- The order of the interceptors is static. Why: it follows the hardware.
- The milestone and the design are this workspace's; the caches workspace waits until this milestone is merged, and
  its draft is input. Why: one design has one owner.
- The framework provides the lazy DMA's interceptor, derived from the transfer description, as an option; the
  interface is public, so a model's author can write one. Why: the catch-up is the same for every DMA, and a model
  that differs isn't shut out.
- The milestone builds only what a DMA needs: a callback that passes, for reads and writes, and the catch-up; this
  replaces the scope of the same day with a test interceptor of a stall and a refusal. The fixed results, the
  stall, the fetch, and the rest stay on paper for the work that needs them. Why: the milestone read found that a
  stall and a fetch have no mechanism in the code, and none of them has a user here.
- A model with lazy state has one catch-up, which the framework calls: before any function of the model itself,
  before an access to a range it configured, and when control returns to host code. It's part of the public
  interface, and the framework's lazy transfers are written against it. Why: a model's author who must remember the
  catch-up at each moment forgets one, and one interface with the framework's own user proves that an author can
  write a lazy model.
- The mark of a page lies in the route's entry, and a bus gets a route table of its own at its first change; this
  reverses the route's decision of one table per chip type for such a bus. Why: one host instruction an access where a
  table of marks costs three, and a clone builds its table from what is configured, with no copy.
- A change reaches the inline access by a limit read from the context, the choice of 2026-12-28 for feature 6b, and
  by no entry check or second version of a block. Why: the simpler design, one way for a rare change and a frequent
  one, and a way left open for an MPU under an RTOS; its cost of 3 to 4 % of compute code's host cycles is accepted.
- No bound of the interceptors' own: the measure is the gate's, each benchmark against `main`, every rise over 2 %
  named at the merge; `membench-registers` within the 7.5 % accepted before, which was set against feature 4b's tree
  (3ed21a613) and not against `main`, as this line said until the design read of feature 11. Against `main` it stands
  at 7.28 % and comes to about 11 % with an interceptor listed and the lazy transfers; the human accepts that for now
  (2026-12-31), and feature 12 profiles for optimizations. Why: every benchmark runs on the
  bench machine, and a second measure against another base says nothing more.
- Who makes an access is its master, the milestone's term, not an actor. Why: one term per concept.
- The milestone's goal, its "done when," and its features 8 to 11 in [its file](README.md).
- The name is interceptor, not watcher and not stage, the word of the backlog's items and of the caches' draft, which
  take the name when they're brought in. Why: it may stop or change an access, not only see it. Target stays, the
  code's word.
