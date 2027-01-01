# The access site

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`
Read first: [translator](translator.md), [route](route.md)

The access site is the code a block holds for one load or store of guest memory. It serves an access to plain bytes
in generated code, with no call, and calls the engine's helper for every other access, which takes it through the
core's alignment and the bus's route at the exact instant of its instruction. The translator knows no kind of target:
which bytes the code serves is data, the chip's memory map, which the engine reads from the models' declarations at
the translator's creation. The helper stays the oracle: a translator whose map is empty gives the same observations.
An access through the helper that changes translated code patches a jump to its instruction's exit, so a change of
code takes effect at the next instruction with no test after any access.

```text
 load, store ──► memory 0 inline ──hit──► value, or the bytes written
 (address in eax)   │ miss
                    ▼ cold path
                 memories 1 to 7 ──hit──► jmp back
                    │ miss
                    ▼
                 call routine[direction, width] ──CF set──► jmp back
                    │ CF clear
                    ▼
                 call read::<I, C, FORM> or write::<I, C, FORM> (the helper) ──► route ──► target
                    │ changed translated code
                    ▼
                 patch_exit: jmp exit over the instruction's end, CPUID ──► leaves with CodeChanged
```

- The memories are the chip's plain ranges of 64 KiB or more; the site tests the first that the access may take
  inline, at its own code, and the others in its cold path.
- A routine serves the small plain ranges, such as plain peripheral registers: one routine per direction and width,
  shared by every site.
- The helper is the engine's `extern "C"` access of one form, whose route [route.md](route.md#the-helpers) describes.
- `patch_exit` writes the jump into the running block where the helper's access changed translated code.

## Concepts
- **Access site**: the code of one access in a block: its inline test, its cold path, and its call of the helper.
- **Form** (`AccessForm`): an access's width, direction, and alignment (`Align::Any` or `Align::Natural`); a byte has
  one alignment, so there are 10 forms, `AccessForm::ALL`. The engine has a helper per form, whose addresses the
  layout carries as an `AccessTable`.
- **Access word**: the block's max less the block's cycles before the access's instruction, a constant of the site,
  from which the helper computes the access's instant.
- **Plain range**: a range of a view's bytes with no callback of a direction (`Shape::plain`): `MapAccess::Read` where
  only reads are plain, as for a flash whose writes are a callback, `MapAccess::ReadWrite` where both are.
- **Memory**: a merged plain range of 64 KiB or more, one of the first `MEMORIES` (8); the layout lists them as
  `MapRange`s.
- **Small range**: every other merged plain range, which the routines serve.
- **Write limit**: per memory or small range and width, the offset below which the code serves a store: the range's
  bytes below the code translated from its targets. It's an immediate of the code; a block of a chip that lists an
  interceptor reads it from the context ([below](#the-limits-of-a-chip-that-lists-an-interceptor)).
- **Hull**: per target, the hull of every range the translators fetched code from since the bus got its owner
  (`Code::fold`), the source of the write limits.
- **Exit of a change of code**: the exit after an instruction that may change translated code
  (`BlockOut::changed_exit`), which leaves to the next instruction with `ExitReason::CodeChanged`.

## How it works
### The map
At the translator's creation the engine reads every target's `Target::shape` (`map::Map::of`). Each target's plain
ranges, sorted by guest address, merge where they're adjacent and have the same access: the bus lays the targets'
bytes out in guest-address order with no gap ([memory](memory.md)), so ranges adjacent in guest addresses are adjacent
in the region, and the merge is exact. A merged range of 64 KiB or more is a memory; the first 8 of them by the order
the site tests, read-write first, then the larger before the smaller, are the memories, and the rest are small
ranges, sorted by address. The rule reads lengths and accesses, never a kind of target. The map leaves out a range
plain for writes alone.

The layout carries the memories (`Layout::map`), each with the context offset of its host address, and the context
offsets of the six routines (`Layout::routines`), none on a chip without a small range.

### The site
The architecture writes each access (`sim-arch-armv8m`'s `translate/memory.rs`). Before it, the flags and ITSTATE go to
their state words, so a fault leaves the state as before the instruction. The address is in eax, a store's value in edx.

```text
       test eax, width - 1 ; jnz slow           a Natural form of a halfword or a word
       lea ecx, [rax - base]
       cmp ecx, len - bytes ; ja cold            a read: the range's end
       cmp ecx, write_limit ; jae cold           a write: its write limit
       mov rdx, [rsp + D + host]                 the memory's host address (a write: rax)
       mov eax, [rdx + rcx]                      a write: mov [rax + rcx], edx
 back: ...
 cold: the next memories, each as the first, then jmp back
       call [rsp + D + routine] ; jb back        only on a chip with small ranges
 slow: the helper's call ; jmp back
```

- **Which memory takes an access inline**: the first of the map plain for its direction (a store needs
  `MapAccess::ReadWrite`); for a form that allows an unaligned access, one that lies wholly in Normal memory of the
  default memory map (`memory_map::normal`), where one host access gives what the access's transfers give. A form
  that requires alignment tests its alignment first and goes to the helper where it fails.
- **A read compares against its range's end**, `len - bytes`, an immediate: a read never stops below translated
  code, since reading code changes nothing. On a chip that lists an interceptor it compares with a word of the context.
- **A write compares against its write limit**, an immediate of the code, which the engine sets into the `BlockOut`
  before a translation (`BlockOut::set_write_limits`) and the emitter reads (`BlockOut::write_limit`). On a chip that
  lists an interceptor it compares with a word of the context too.
- **The base word**: each memory has one context word, its host address, the region's address plus the memory's
  offset in it; the context holds the site's words, the budget, the memories' host addresses, and the routines'
  addresses, before the indirect table, so that the site reaches them at 8-bit displacements where they fit.
- **A signed load** sign-extends at the inline access; after the routine or the helper, the cold path extends eax.

### The limits of a chip that lists an interceptor
An interceptor sets ranges at run time, and an access to one must first call it ([memory](memory.md#interceptors)). So
on a chip whose `Chip::INTERCEPTORS` isn't empty the site compares with a limit that it reads from the context, by one
instruction in place of one: `cmp ecx, [rsp + D + limit] ; jae cold`, for reads and writes alike.

```text
 a set or a release of a range ──► the bus counts it (Bus::range_changes); a set ends the core's run
        │
        ▼
 Translator::run: another count, or another code key? ──► the free bytes of each memory (Bus::free) ──► the words
        │                                            └──► the bus's page table (Bus::routes) ──► the helpers' pointer
        ▼
 the site: below its word: inline
           at or above it: the cold path ──► the helper ──► a marked page? ──► the walk
```

- **The words** (`Layout::limits`): for each memory, for reads and then for writes, one for each width and one for the
  eight words of an exception's frame (`BlockOut::limit_at`, `BlockOut::frame_limit_at`). They lie after the indirect
  table, whose offset is the same on every chip. The 17 words of an
  [FP context](floating-point.md#the-context-across-exceptions), a frame's or the lazy save's, have none of their own:
  the code compares their last word's offset with a word's limit, after a test that it didn't wrap past 0.
- **A limit** leaves the access wholly inside the memory's bytes below the lowest range of its direction, and a write
  below its write limit too. So a range in the middle of a memory leaves what lies below it inline, and sends what lies
  past its start to the helper, which finds by the page's mark whether to walk. A range of writes alone, a DMA's input, leaves the
  reads inline, and a range in one memory leaves the others inline.
- **The routines** keep their immediates. While a range touches a small range, the three context words of its direction
  name one more routine, which serves nothing.
- **When the engine writes them:** where a run starts, if the count of changes or the code key is another than the
  words are of; and at each key check that takes another code key, as after a lowering. The engine flushes, patches,
  and compiles no block for a set or a release.
- **The page table's pointer** (`Context::routes`), by which the helpers read the route
  ([the helpers](route.md#the-helpers)): the engine takes it at the same run's start, since a first range gives the bus a
  table of its own, and anew after each access of a cold path that may change the ranges (`table-is-the-bus-s`,
  [below](#invariants-not-enforced-by-types)).
- **A set ends the core's run** after its instruction ([agenda](agenda.md#the-check-on-the-callback-path)), so the range
  holds from the next instruction on. A release ends nothing: the limits stay low until the next run, which costs time
  and changes no result.

### Code in an output
A catch-up stores with no access that the engine tests, so code translated from a range that a master writes late needs
rules of its own. They hold for every range of an interceptor whose reads call, a DMA's output:
1. **A set of the range discards** the code translated from it: `View::intercept` notes the range, and
   `TrackedBus::wake`, before the next run, tests it against the code as it does a store.
2. **A fetch from such a range** ends the run before any more code runs (`Code::met`): the translator reads ahead with no
   instant, so the bytes may be from before a unit that's due. The next `TrackedBus::wake` first catches the masters up,
   and discards the code where a catch-up stored into it. A fault of the fetch raises nothing (`Engine::unfetched`), since
   it may come of the same old bytes: the next run fetches again, and raises a fault that stands.
3. **While the cache holds such code, a run is one instruction long.** Before each, `TrackedBus::wake` does the same, so
   the translator reads an instruction from the bytes at its instant. This lasts until no range of an interceptor stands
   or a change discards the code; the transfer stays lazy.

`Code` holds which of the three applies, and a chip that lists no interceptor asks at no fetch. The cold copy of an
instruction under way still runs to the instruction's end: its bytes are those of the block's translation, since every
unit due at its instant moved before it.

### The routines
`sim-engine`'s `routine.rs` writes six routines per translator, a load and a store per width, after the stubs and
outside every run; a site calls one through its context word, so block code stays position-independent. Each is a
tree over the windows of the targets that have small ranges and the gaps of 64 KiB or more between them, split by
weight, a window weighing its count of ranges and a gap 16. A gap leaf misses at once. A window leaf of a halfword or
a word tests the alignment once, so an unaligned access to a small range goes to the helper; then a tree over the
target's own ranges, whose leaf compares the offset with the range's limit, an immediate, and reads the range's host
address from a table after the routines, rip-relative. An address in a smaller gap goes on to the window below it and
misses at a limit; an address below a leaf's base wraps past every limit, so no leaf tests a lower bound. A store's
leaves hold the write limits, which the engine patches in place (`routine::Imm`). One more routine, `clc ; ret`, serves
nothing ([the limits](#the-limits-of-a-chip-that-lists-an-interceptor)).

The routine's convention is `routine-carry`: in, the address in eax and a store's value in edx; it clobbers rax, rcx,
rdx, and the host flags; out, CF set where it served the access, a load's value in eax, and, where it didn't, CF clear
with eax and edx as they came. Every jump is to a dynasm label, which the assembler resolves; a jump inside a leaf, or
over a subtree of at most `SHORT_LEAVES` leaves, is short, and a short jump out of its range is the assembler's error
at the translator's creation, never wrong code.

### The refresh
At an entry where the bus or its code key differs from the last, the engine writes the context's memory words from
the region's address (`Map::refresh`), takes the pointer to the bus's page table, and writes the routines' table entries
that changed into the arena (`Map::write_table`). The region doesn't move while a run borrows the bus; another region comes only with another bus
or a fresh key, which the refresh sees.

### The write limits and the lowering
A write limit is a range's bytes below the hull of the first of its parts that holds code (`Map::write_limits`); a
range plain for reads alone has none. The engine keeps the limits its code holds (`Limits`). After a block's fetches,
it folds the bus's translated ranges into the hulls (`Code::fold`). Where a hull grew and a limit falls below the one
held, it lowers it: the bus's code takes a fresh key (`Code::lowered`), whose key check flushes the cache, counted, and
takes the lowered limits and patches the routines' immediates (`Engine::relimit`), and on a chip that lists an
interceptor writes the context's words, each still at or below the ranges; then the engine writes the block
again, whose fetches grow no hull. Every translator of the bus's code flushes at its next key check and takes the
bus's limits there, so the limits are the bus's, never one translator's. A change of code empties the translated ranges
and keeps the hulls, so a lowered limit stays until another bus or a clone. A lowering inside the chain's lookup
leaves the exit without a patch, since the chain compares the flushes around it
([translator](translator.md#exits-and-chaining)).

### The helper's call
A served access needs no call; every other access calls the helper of its form (`BlockOut::call`):

```text
 push the map's caller-saved registers (and a pad to 16 bytes)
 mov esi, eax ; mov edx, word ; lea rdi, [rsp + depth + pushes]
 mov r8, r15 ; mov rax, helper ; call rax
 pop them ; bt rax, 32 ; jc fault
```

The arguments are the context's base, the address, the access word, a store's value (ecx, which `BlockOut::access_then`
moves from edx), and the budget. The result holds the value in its low 32 bits, `SLOW_FAULT` in bit 32 with the fault in
the context, and, where an access may end the run (`Layout::ends_runs`), `SLOW_ENDED`, bits 32 and 33, which the fault's
cold path tells apart ([agenda](agenda.md#the-early-end)).

### The instant
At each entry the engine writes the context's `end`, the core's cycle at which the budget is 0, counted from edge 0 of
the core's clock (`CoreClock`): the run's first cycle, the cycles the run spent before the entry, and the budget it
enters with (`Engine::execute`). In the code, the budget is `end` less the
cycle at the block's start, less the block's max, and the access word is the max less the cycles before the
instruction. So `end` less the budget, less the word, is the cycle at which the instruction starts
(`native::cycle`). An access carries that cycle and a reference to the core's clock, an `AccessInstant`
(`native::instant`), and computes no instant: a target that uses it as one computes the clock's edge of the cycle, past
the instants' range `Instant::MAX`, and a count takes the cycle ([signals](signals.md#a-count-at-an-access)). An
access of the core's own registers gets the cycle less the run's first (`native::started`,
[interrupts](interrupts.md#the-cores-own-registers)). The helper takes the budget from r8 and stores nothing; the
context's budget keeps the entry's value until the exit stub stores r15. A load stores the sum of the budget and the
word in the context's `before` for its cold paths ([route](route.md#the-frameless-helper)).

### The patched exit
A served access can't change code: its write limit lies below every byte translated from its targets. Only an access
through the helper can. After an instruction that writes memory, or that accesses it where a load may change code in a
run that goes on after it (`Layout::reads_change`, from `Bus::READS_CHANGE`), the architecture writes the exit of
a change of code: a `jmp` to the instruction's end, which never runs, then the exit, in the block's cold code. Before
its call, each such access writes the exit's address into the context's word (`Layout::changed_exit`), or 0 where no
code follows the instruction, as after a load of the pc.

Where the helper finds that its access changed translated code, the bus's code takes a fresh key and its ranges
empty ([memory](memory.md)), then `patch_exit`:
- with an exit, it reads the instruction's end from the never-run `jmp`'s displacement, writes `jmp exit` over the 5
  bytes there through the arena's write map, and runs `CPUID`, since the engine writes the code at another address
  than it runs at. The instruction completes its other transfers, reaches the jump, and leaves
  with `ExitReason::CodeChanged`; the key check flushes the block;
- with 0, it empties the indirect table instead: the instruction ends in a branch, or is a load that wrote no exit. The
  table, matching the pc alone, could lead a branch into a stale block; the branch misses, returns to the engine, and
  the key check flushes.

Either way the change takes effect at the next instruction, but for the load of [Limits](#limits). Where the access also
ended the run, or faulted, it patches nothing: the instruction leaves by the end or by the fault, and the next key check
flushes. A flush sets the context's word to 0, so the word never names an exit of a block that the arena dropped. The
architecture stores every flag before the exit (`flags-stored-at-a-changed-exit`, [`sim-arch-armv8m`'s block
code](../../crates/sim-arch-armv8m/src/translate/mod.rs)), so the exit's give-back clobbers no guest flag.

## Guarantees
- A served access reads or writes a plain range's bytes, which the bus reads and writes the same way, and can't fault:
  its last byte lies in a plain range of its direction. Every other access is the helper's.
- With the map empty and no routine (`__private::without_fast_path`), every benchmark, the ISA vectors, slicing, and
  the code-in-RAM firmware give the same observations and cycles.
- A store into translated code takes effect at the next instruction, also inside a store of several words, whose
  other words the instruction completes first.
- The map, the limits, and the routines are functions of the chip, the core, its code, and the interceptors' ranges; a
  patch and its `CPUID` are invisible to firmware.
- On a chip that lists an interceptor, an access of the core that meets a range set before its instruction calls the
  interceptor first, but for the [limits](#limits).

## Invariants not enforced by types
- **`access-in-run`** (`sim-engine` native.rs, `cycle`): an access's cycle lies from the run's entry to `end`, so the
  helper's subtractions modulo 2^64 are exact. No type carries it: the budget is a host register of generated code.
  The engine stops a run at the first boundary at or after its deadline, and a side exit that leaves the budget
  negative fails the next block's check, so no access runs there. Exit: a wrong instant, never memory; no run-time
  check, which the coding guidelines rule out for the product's own invariants. Tests: instants.rs's extremes (clocks
  from 1 Hz to 10^12 Hz, starts at 0, 2^63, and the cycle line's end, slices of 1 cycle to the line's end), its run
  split at every cycle and its run entered at a boundary; native.rs's
  `an_access_is_at_the_edge_of_its_cycle_and_past_the_range_at_the_last_instant`.
- **`word-zero-extended`** (`sim` exec/block.rs, `BlockOut::call`): rdx holds the access word as 64 bits. The call
  loads it by a 32-bit `mov`, which clears the upper half (Intel Software Developer's Manual 325462, vol. 1 §3.4.1.1),
  and the word is at most `BlockCycles::MAX`, below 2^23. No type carries it: the call is machine code. Exit: a
  wrong instant. Tests: block.rs's `a_read_and_a_write_pass_their_access_word` and
  `each_form_s_call_site_loads_its_address_and_the_constant`, and the architecture's `assert_access`, which read the
  encoding.
- **`patched-exit`** (`sim-engine` native.rs, `patch_exit`; `enter`; lib.rs, `Engine::flush`; `sim` exec/block.rs,
  `BlockOut::changed_exit`; the architecture's accesses that write the exit): the context's word is 0 or the address of
  an exit of a block that the arena holds, since a flush sets it to 0; only an access that completed and changed code
  patches it. The 5 bytes at the end of the exit's instruction are then free to overwrite, and the 5 bytes before the
  exit are the `jmp` that names that end. A load writes its exit only where `Bus::READS_CHANGE` holds. A load inside
  which a model or a master woke has ended the run, so it patches nothing, though it wrote no exit. One that changes
  code elsewhere, by an output host code left pending, finds 0 or an exit of a block the arena holds, never a dropped
  one. No type carries it: machine code, patched on the running thread between the access's call and its return. No jump
  lands inside the 5 bytes (`no-jump-into-a-patch`, [translator](translator.md#invariants-not-enforced-by-types)),
  and the engine enters no boundary of a stepping version there, since the change's fresh key flushes the version first.
  Exit: a jump into the patched bytes runs torn code. Tests: patched.rs (a store at the code of a memory and of a
  small range, a store-multiple whose first word changes code, a load whose callback changes code, an access as its
  block's last instruction, a store after a flag setter, a load of the pc that changes code), faulted.rs (an access that
  faults, whole and split, on each kind of chip; a load that delivers a pending output; a split store that changes no
  code), the `no_jump_into_a_patch` of each encoding over every changed-exit boundary, the code-in-RAM firmware at every
  slicing, and `./x memcheck`.
- **`write-below-code`** (`sim-engine` lib.rs, `Engine::translate` and `Engine::check`; map.rs, `Map::write_limits`;
  `Engine::rewrite_routines` and `Engine::write_words`; the emitter's `BlockOut::write_limit` and `BlockOut::limit_at`):
  every write limit that a translator's code compares with, an immediate in a block or a routine or a word of the
  context, lies at or below the lowest byte of its range's targets in the hulls of the bus's translated code. No type
  carries it: numbers in machine code and in the context, from `Code`'s hulls. Exit: a store served into translated
  code, stale code running. Tests: lowered.rs (a lowering drops the blocks before it, a second translator's lowering
  reaches the first, a change of code keeps the lowered limit, a store just below and at a lowered limit, a lowering
  inside the chain); patched.rs's stores below and at the code; sim-model-bench's flushes.rs and wipes.rs; the
  code-in-RAM firmware at every slicing; on a chip that lists an interceptor, listed.rs and `sim-model-cortex-m`'s
  `interceptors::code`, a frame over code translated after its block among them.
- **`limits-below-the-ranges`** (`sim-engine` lib.rs, `Engine::follow` and `Engine::write_words`; `sim` memory/view.rs,
  `View::intercept`): a run that starts finds each limit of its context at or below the lowest range of its memory and
  direction, and the routines' words of a direction with a range in a small range the routine that serves nothing. No type
  carries it: words that machine code reads. Exit: an access that misses its catch-up, stale bytes. Tests:
  `sim-model-cortex-m`'s `interceptors` (every act of a core by name, random programs, two interceptors), lazy_master.rs,
  and `sim-engine`'s `words`.
- **`limits-inside-the-memory`** (`sim-engine` map.rs, `words` and `Map::take_free`; native.rs, `Context::limits`): each
  limit of the context leaves its access inside the memory's bytes: at most their number less the access's plus 1, and 0
  before the first run. No type carries it: the words bound a host access of machine code. Exit: a host access outside the
  bus's region. Tests: `sim-engine`'s `words`, and `./x memcheck`.
- **`table-is-the-bus-s`** (`sim-engine` native.rs, `route`, which reads by the pointer; `refresh`, `Engine::follow`
  (lib.rs), and `Context::reroute` in `read_general`, `write_general`, `split_read`, `split_write`, and `undelivered`,
  which take it): the context's `routes` comes from a reference to the page table that the run's bus holds, and nothing
  wrote the table since. The chip type's is never freed or written. A bus's own lives as long as the bus, which the run
  borrows, and a set and a release of a range write its marks; the first range gives the bus this table in place of the
  type's. Inside a run only an access that leaves the quick path changes a range: a callback of a master with an
  interceptor takes the general path while a range stands, and one that sets the first leaves its delivery to
  `undelivered`. What changes one between two runs changes the count that a run's start compares, and another bus, a
  clone, and a bus changed through `TrackedBus::bus_mut` have another code key. No type carries it: the pointer crosses
  generated code, as `space-is-the-bus`'s does, and a reference would borrow the bus for the run. Exit: undefined
  behavior, a read of an unmapped table or through a pointer that a write of the table ended, of which memcheck sees
  the first alone; or an access that misses its catch-up, stale bytes. Tests: `sim-model-cortex-m`'s
  `interceptors::table` (a release in a callback before accesses of the same run, a second range set by the first word
  of an `STM`, a bus dropped before another run on its translator, a clone, buses in turns, two translators on one bus),
  and `./x memcheck`.
- **`routine-carry`** (`sim-engine` routine.rs, the leaves and the gap leaves; the site's `jb`): a routine sets CF
  exactly where it served the access and leaves eax and edx as they came where it didn't. No type carries it:
  generated code. Exit: a missed access taken as served returns garbage, or a served one happens twice. Tests:
  synthetic.rs's chips, each access of interest against a translator with the fast path off; served.rs, every leaf
  kind; sim-model-bench's u585p.rs, against the helper alone.

`space-is-the-bus` ([memory](memory.md)) holds at the refresh and at `patch_exit`; `rare-from-scratch`
([route](route.md#invariants-not-enforced-by-types)) holds with the exit in the context.

## Performance
- `MemoryView`'s `# Speed` section ([view.rs](../../crates/sim/src/memory/view.rs)) states what a memory, a small
  range, and a call of the helper cost in host instructions; the measurements behind it, on the benchmarks and on a
  U585-like map of plain registers, are `specs/planned/memory-access/fast-path.md` at `53b89502d`, "Speed."
- The site's words at 8-bit displacements, the reads' limits as immediates, and one base word per memory bring the
  site's wall time to that of a translator with RAM inline, at equal instruction counts
  (`specs/planned/memory-access/site-layout.md` at `53b89502d`, "Speed").
- On a chip that lists an interceptor, an access of the generated code costs the same host instructions, since the compare
  reads memory in place of an immediate, and CoreMark takes 3.8 % more host cycles, the median of Embench 2.6 %
  (`specs/planned/dma/spikes/interceptors/engine-results.txt` at `12631f410`). An access past a range's start, on a page
  with no range, takes the helper: 66 host instructions a load and 69 a store, the loop's share included, against 11
  inline. Writing the words anew after a change costs about 275, with two memories and no small range
  (`specs/planned/dma/spikes/interceptors/engine-author-results.txt` at `265c36b44`).
- A lowering flushes once each time the engine translates code below the lowest translated byte of a writable range,
  outside every benchmark's window.

## Limits
- A callback register in a target that also has plain ranges pays the routine's search before the helper.
- A store at or past the lowest byte of its target's translated code takes the helper: code in RAM below its data
  makes every store past it a call.
- A limit is an upper bound: a range in the middle of a memory sends every access past its start to the helper, such as
  those of a stack that lies past a DMA's buffers.
- While a range touches one small range, every small range of its direction takes the helper.
- An exception's frame that starts a transfer doesn't end its run ([agenda](agenda.md#limits)): the limits of that run are
  from before the range, and so is the code that it translated from it. The words of a floating-point context that an
  entry stores or a return loads are part of the frame. The lazy save isn't a case of it: its slow path ends the run
  right after the save.
- Code that runs in the output of a lazy transfer is slow, an entry of the generated code and a pass over the wake-ups per
  instruction; no firmware of [the study](../planned/dma/dma-report.md) has it.
- The map leaves out a range plain for writes alone; no model has one.
- The tree's weights, 64 KiB and 16, come from measurements on U585-like maps, not on a chip of many targets of
  callbacks beside plain ones.
- The inline shape, the routines, and the patch are x86-64's. `CPUID` traps in a virtual machine
  ([native.rs](../../crates/sim-engine/src/native.rs)).
- A chip with more than 8 memories serves the rest through the routines.
- A load that changes code by an output host code left pending (`Bus::state_mut`), on a chip whose loads write no exit,
  doesn't leave at its instruction's end: the running code may go on unchanged until it returns to the engine, at the
  latest at the run's end.

## Decisions
- Code fetched from a lazy transfer's output runs one instruction at a time while it stands, by the engine alone. Why: exact,
  with nothing for a master's author to write; turning the transfer eager asks a function of every author, who can get it
  wrong.
- The fast path is the chip's memory map, data from the models' shapes. Why: the translator knows no kind of target.
- Plain ranges adjacent in guest addresses with the same access merge, then read-write first, larger first. Why: the
  merge is exact by the region's layout, and the order serves RAM inline, as a translator with RAM inline does.
- The memories at the site, the small ranges through one routine per direction and width, a weighted tree over
  windows with gaps of 64 KiB or more as leaves. Why: no cap on the ranges, one copy of the code, and RAM and flash at
  the site; a routine for every range made flash reads pay the call, and a chain of at most 8 ranges dropped the flash
  on a U585-like map (`specs/planned/memory-access/fast-path.md` at `53b89502d`, "Alternatives rejected").
- Every jump of the routines to a dynasm label, short by `SHORT_LEAVES`. Why: no hand count of bytes; a wrong choice
  fails at the translator's creation.
- Every window leaf tests the alignment of a halfword or a word. Why: one test per window, and an unaligned access to
  a register goes to the helper, which knows its memory type.
- Reads against the range's end and writes against a write limit, both immediates. Why: the limit's load is the
  site's last cost (`specs/planned/memory-access/site-layout.md` at `53b89502d`).
- On a chip that lists an interceptor both are words of the context. Why: a change of a range then writes a few words, with
  no flush, no second version of a block, and no test at a block's entry, one way for a rare change and a frequent one;
  the project accepts its cost, 3 to 4 % of compute code's host cycles.
- A limit for each memory, direction, and width, at the lowest range's start. Why: what lies below a DMA's buffers, the
  reads of its input, and the other memories stay inline, at no cost over one word for all.
- An exception's frame has a limit of its own. Why: its one compare stays one; with the last word's limit compared too, an
  entry and a return cost up to 1.7 % more. An FP context's moves compare the last word's: two tests in place of one,
  only where an FP context moves, and no more words.
- A lowering flushes on a chip that lists an interceptor too, whose blocks hold no write limit. Why: one mechanism on every
  chip, and another translator of the bus learns of a lowering by the key.
- A translation below a limit lowers it with a counted flush, and the hulls keep the lowered limit. Why: a lowering
  happens about once per range, and the limits are the bus's.
- An access through the helper that changes code patches a `jmp` to its exit and serializes, not a test after every
  store. Why: the test after every store kept several benchmarks past 2 % of a translator with RAM inline
  (`specs/planned/memory-access/fast-path.md` at `53b89502d`, "Alternatives rejected").
- The exit's address through the context. Why: the helpers keep five arguments, clippy's limit.
- No exit where no code follows; the indirect table emptied instead. Why: the branch after the access could leave
  through the table, by the pc alone, into a stale block.
- A faulted access patches no exit, and a flush forgets the context's. Why: a fault leaves for the engine, whose key
  check flushes, and a load may have written no exit, whether it faults or completes.
- The fast path off is a translator with an empty map and no routines, through the engine's test seam. Why: the
  helper stays the oracle of every fast path.
- 8 context slots for memories. Why: the chips measured have at most 2 after the merge; more are still served.
- One helper per form. Why: the form lives in the helper, not also in the word: one source per fact.
- The access word is the constant alone, passed as 64 bits, and the cycle comes from the context's `end`. Why: the
  same cycle in fewer host instructions.
- An access carries the core's cycle, not the instant. Why: a count of the core's own clock through the instant cost
  the mix of `membench-registers` 27 % more host instructions.
- No run-time check of an access's cycle. Why: the argument and the instants' tests are the check, and the coding
  guidelines rule out a check of the product's own invariant.
