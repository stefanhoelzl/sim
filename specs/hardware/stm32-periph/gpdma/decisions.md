# GPDMA1 decisions

The reconciler's decisions on later behavior questions about the GPDMA1 spec and its tests.

## Later behavior questions
### The fixture on `Harness` (2026-11-14)
Question: the L3 fixture `tests/gpdma/fixture.rs` moves from `PeripheralHarness` and its `MemBus` to a `Harness`
with test memory. Does the move keep every test's stimulus and expectation?
- Decision: yes, confirmed as written; no test changes.
  - The harness is built at the first access, drive or reading. A hole (`unmap`) is named before the build and is a
    gap between the placed memories, so the GPDMA's access there is a bus error and no memory records it, as the
    refused `MemBus` access was absent from `accesses()`. `unmap` refuses after the build and outside the memory, so
    no test can name a hole the build doesn't make.
  - The preload of `S` and `poke` are writes of the test core (slot 0, `Attrs::PRIVILEGED.master`); the machine gives
    each master of a slot its own id, so `Fx::acc` keeps the GPDMA's accesses by filtering out the test core's, which
    replaces the `skip` count. `cpu_read` is the test core's too, so a test no longer filters it out by hand.
  - `req(n, level)` drives the request of the partner of `Gpdma::req(n)`; `ack(n)` is the history of the acknowledges
    that partner takes, at their instants; `irq(x)` reads `Gpdma::irq(x)`. The `ackdrop` and `droponread` rules
    react to the GPDMA's accesses only, which is what GPDMA-072-request-presence's requester does (external
    interfaces "DMA request acknowledge").
  - `tests/gpdma/DEFERRED.md`'s harness notes describe the same test memory and filter.
- Source: the fixture's rules in [tests.md](tests.md#fixture), GPDMA-072-request-presence, GPDMA-075-ack-pulse,
  GPDMA-095-source-bus-error, GPDMA-096-destination-bus-error. `gpdma_072_sampling` and `gpdma_075_ack` pass unedited.

### A slot made while a request change is noted (2026-11-14)
Question: a change of a request line is noted with its instant and taken by the model at its next entry. A catch-up
can make slots before that entry, while the channel sets the model keeps still hold the offers from before the
change. Which offers does such a slot see?
- Decision: the offers at the slot's own instant, the noted changes included. GPDMA-072-request-presence fixes the
  request a channel sees at slot S as the line's value before S, whether the model has taken the change or not: a
  change at t is seen from `next(t)`, and a change at S or later is not seen at S. GPDMA-064-instant-timing requires a
  run that makes several slots at once to be observably identical to one slot at a time. So a catch-up reads the
  noted changes, undoes each change at or after the slot's instant, and decides the next slot on the offers at that
  slot's instant; GPDMA-080-arbitration-grant and GPDMA-081-high-priority-wins then grant among those offers. A
  request that rose at 3.5 c on a channel with `PRIO` = 11 wins slot 4 from a lower-priority software channel.
- The model's `offering` asks the enabled channels instead of the cached sets while a change is noted. That follows
  the requirements as written; no requirement text changes, and the spec needs no sentence: GPDMA-072 and GPDMA-064
  already decide it, and the cached sets are the model's own.
- Source: GPDMA-072-request-presence [RM0456 r7 §17.4.11 pp.720-721], GPDMA-064-instant-timing (ESC-2),
  GPDMA-080-arbitration-grant and GPDMA-081-high-priority-wins [RM0456 r7 §17.4.11 p.721]. The unit tests of
  `src/gpdma/tests/noted_tests.rs` check it.

### Port names of the request group (2026-11-14)
Question: the model's request lines and acknowledges are one group `req: Each<Line, Handshake<DmaRequest>>`, its
interrupt lines `irq(Channel)`, and TIM's acknowledge input `upd_dma_ack` is the acknowledge half of its `upd_dma`.
The spec and the test plan name `request[n]`, `ack[n]`, `irq(x: usize)` and `upd_dma_ack`.
- Decision: rename, keep every behavior. No test changes.
- Old text: the ports table rows `request` (`[Input<Level>; 126]`), `ack` (`OutputArray<Strobe, 126>`), `irq`
  (`x: usize`), `clock` (`ClockIn`), `reset` (`Input<Reset>`); GPDMA-011-request-indexing "`request[n]`/`ack[n]` is
  the line of REQSEL = n"; GPDMA-070-request-line-select and GPDMA-072-request-presence "`request[REQSEL]`";
  GPDMA-075-ack-pulse "one `Strobe` on `ack[REQSEL]`"; GPDMA-120-board-mapping "USART1 `rx_dma`/`tx_dma` to
  `request[24]`/`request[25]` (`ack[24]`, `ack[25]` unconnected), TIM2/TIM3/TIM4 `upd_dma` to `request[60/65/71]`
  and `ack[60/65/71]` to their `upd_dma_ack`".
- New text: one row `req` (`Each<Line, Handshake<DmaRequest>>`, the request in, the acknowledges out), `irq`
  (`x: Channel`), `clock` (`Polled<Clock>`), `reset` (`Sampled<Reset>`); GPDMA-011 "the handshake `req[n]`, its
  request and its acknowledges, is the line of REQSEL = n"; GPDMA-070 and GPDMA-072 "the request of
  `req[REQSEL]`"; GPDMA-075 "one acknowledge (`Ack`) on `req[REQSEL]`"; GPDMA-120 "USART1 `rx_dma`/`tx_dma` to
  `req[24]`/`req[25]` (their acknowledges unused ...), and TIM2/TIM3/TIM4 `upd_dma` to `req[60/65/71]`, the request
  to the GPDMA and the acknowledges back to the TIM's `upd_dma` (TIM-061-dma-ack-lower)". The test plan's fixture
  and `gpdma_120_board` follow.
- Source: `crates/sim-periph-stm32/src/gpdma.rs` (the ports), `crates/sim-periph-stm32/src/tim.rs` (`upd_dma:
  Requester<DmaRequest>` and its noted acknowledge), [external interfaces](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)
  (ESC-1).

### TIM's request type (2026-11-15)
Question: TIM2/TIM3/TIM4 `upd_dma` becomes a `Requester<DmaRequest>`, so it meets `req[60/65/71]`
(`Handshake<DmaRequest>`). Does a GPDMA requirement or test change?
- Decision: no; GPDMA-120-board-mapping already names `Handshake<DmaRequest>` lines and the TIM's `upd_dma`. No test
  changes.
- Old text: the source line of [Port names of the request group](#port-names-of-the-request-group-2026-11-14)
  named "`upd_dma: Requester<Level>`".
- New text: "`upd_dma: Requester<DmaRequest>`".
- Source: [RM0456 r7 §17.3.3 Table 137 p.689] (`tim2_upd_dma`..`tim4_upd_dma` are GPDMA1 requests);
  [TIM decisions](../tim/decisions.md#the-request-type-of-upd_dma).

### The irq and warning rows (2026-11-16)
Question (RB-SPECTXT): the ports table names `irq` as `#[output] fn irq`, an attribute the model no longer has, and
keeps a row `warnings` (`Output<Warning>`), a port the model no longer has.
- Decision: rename, keep every behavior. No test changes: the fixture reads `irq(x)` and `Harness::warnings`.
- Old text: the rows "`irq` | `#[output] fn irq(&self, x: Channel) -> Level` (16, `Channel` 0..15)" and "`warnings` |
  `Output<Warning>` | in | P1, P8, GPDMA-117-stub-feature-use."
- New text: "`irq` | `pub fn irq(&self, x: Channel) -> Level` (an output; 16, `Channel` 0..15)"; the `warnings` row
  replaced by the note after the table, in USART's form: "Model warnings (policy warnings P1 and P8,
  GPDMA-117-stub-feature-use) are not a port: the model reports them through its effects (`fx.warn`), and the L3
  harness reads them with `Harness::warnings`."
- Source: `crates/sim-periph-stm32/src/gpdma.rs` (`pub fn irq(&self, x: Channel) -> Level`; warnings through
  `fx.warn`, also `src/gpdma/control.rs`); [USART ports](../usart/spec.md#ports).

### A sub-word access without a warning (2026-11-16)
Question (FX2-ATTR): the `#[model]` key `size` and its policy `Lanes` (act on the byte lanes and warn) are gone; no
model warns on a sub-word access. What does a GPDMA register do on a byte or half-word access: a bus error, an action
on the addressed lanes, or does the RM leave it open?
- Decision: the RM leaves it open, so the access acts on its byte lanes, without a bus error and without a warning.
  The ID and its slug stay: the byte-lane behavior is unchanged, only the warning goes.
  - RM0456 r7 §17.8 p.734 says only "The GPDMA registers must be accessed with an aligned 32-bit word data access";
    it states no consequence of another width. The rest of chapter 17 names AHB errors only for the GPDMA's own
    master accesses (§17.4.16, DTEF and ULEF), never for its AHB slave port.
  - RM0456 r7 §2.1.12 p.133 turns an 8- or 16-bit access into a 32-bit one only on an APB register; GPDMA1 is on
    AHB1 (Table 6 p.147), so that rule does not apply. ES0499 r12 lists no GPDMA register-access erratum (its
    GPDMA notes concern the GPDMA's master accesses to PSRAM and flash).
  - The answer of the silicon is a hardware check: hardware-capture queue entry 35.
- Old text: "A half-word or byte access shall act only on the addressed byte lanes (a read returns those lanes, the
  register's side effects as for a word access) and shall emit a trace warning."
- New text: "A half-word or byte access shall act only on the addressed byte lanes (a read returns those lanes, the
  register's side effects as for a word access), without a bus error and without a trace warning."
- Test: `gpdma_006_subword` keeps its stimulus and values; it expects 0 new warnings instead of 4. Its accessors fail
  on a bus error, so the test also pins that none occurs.
- Also changed, as consequences: the P8 line under the conventions and the model-warnings note after the ports table
  no longer name a P8 warning; tests.md's row for `gpdma_006_subword`.

### A board test of GPDMA-064 (2026-11-16)
Question (checkpoint review): the L0 equivalence tests of the model compare the per-beat and the batched deferrals
with each other; where is the comparison with instant-exact transfers?
- Decision: a test cross-reference only, with no behavior change and no change of a requirement or a test. The
  comparison with instant-exact transfers is the board test `crates/sim-board-stm32u585/tests/deferred_writers.rs`:
  the core reads destinations mid-transfer and sees the values that instant-exact transfers give.
- Changed: tests.md's row for `gpdma_064_equivalence` names that board test.

### Master ports and privilege built (2026-11-19)
Question (part 4.14b, "No new debt" exit 2): the model makes each source read on the port `SAP` names and each
destination write on the one `DAP` names, each access privileged with `PRIVx` = 1 and nonsecure (TZEN = 0); a bulk
copy only when both sides are one port. GPDMA-018 and GPDMA-084 are `stub`, and GPDMA-117 still warns on
`SAP`/`DAP`/`LAP` = 1 and `PRIVx` = 1. Does the built behavior meet GPDMA-018 and GPDMA-084 as written, what should
GPDMA-117 say, and does the spec lack a requirement on the port, privilege or security of an access?
- Decision: neither requirement is met as written, because each holds more than one behavior. Both are split by
  behavior: the built part stays under the old ID and becomes `in`, and the rest gets new `stub` IDs. GPDMA-117 keeps
  its ID and slug and loses the conditions that now act. Two requirements are added: one for what is built and one
  for a warning at the access where v1 differs.
  - GPDMA-084 as written also requires LAP routing (linked-list loads, stubbed with GPDMA-110) and arbitration per
    master port (RM0456 r7 §17.4.11 p.721). GPDMA-050-bus-slots, which is `in`, keeps one access per slot over both
    ports. The model routes `SAP` and `DAP` only: `src/gpdma/transfer.rs` `read`/`write`, `src/gpdma/batch.rs`
    `items` (a bulk copy only on one port, `source == destination`).
  - GPDMA-018 as written also requires that the registers of a privileged channel be privileged-only (RM0456 r7
    §17.4.15 p.728, §17.8.4 p.736), which the model does not check, and the TZEN = 1 security behavior, which is
    outside v1 ([tzen0.md](../../cortex-m33/ref/tzen0.md)). The transfer privilege is built:
    `src/gpdma.rs` `attrs`.
  - The security of the transfers had no requirement. RM0456 r7 §3.5.5 p.163 says "DMA secure channels are not
    available when TrustZone is deactivated" (Note), and Table 11 allows a nonsecure channel only nonsecure transfers.
    The built `attrs` makes every access nonsecure.
  - The warning conditions of GPDMA-117: `SAP`, `DAP` and `PRIVx` act, so a warning at the enable would report a
    feature that runs as the RM says. `LAP` acts only on a linked-list load (§17.8.9 LAP p.741), and the enable
    already reports one by LLR ≠ 0. What still differs is an unprivileged access to a field of a privileged
    channel, so the warning moves to that access (GPDMA-116). Firmware that runs privileged, the HAL's
    `HAL_DMA_ConfigChannelAttributes` included, no longer gets a warning for a channel it marks privileged.
- Old text:
  - GPDMA-018-privileged-channels (stub): "PRIVx = 1 shall make channel x's registers privileged-only and its bus
    accesses privileged; with TZEN = 1 the SECCFGR/RCFGLOCKR/SSEC/DSEC/SMISR security behavior applies."
  - GPDMA-084-master-ports (stub): "SAP, DAP and LAP shall route accesses to master port 0 or 1, each port
    arbitrated separately."
  - GPDMA-117-stub-feature-use (in): the conditions included "SAP/DAP/LAP = 1, PRIVx = 1", and the plain transfer
    "LLR, offsets, triggers and ports ignored".
- New text:
  - GPDMA-018-privileged-channels (in): "The GPDMA shall make each source read and each destination write of
    channel x a privileged access while PRIVx = 1 and an unprivileged access while PRIVx = 0." [RM0456 r7 §17.4.15
    p.728; §17.8.2 p.735]
  - GPDMA-019-nonsecure-transfers (in, new): "While TZEN = 0, the GPDMA shall make each source read and each
    destination write of every channel a nonsecure access." [RM0456 r7 §3.5.5 p.163; §17.4.14 p.727; §17.8.10
    pp.743-744]
  - GPDMA-084-master-ports (in): "The GPDMA shall make each source read of channel x on the master port that
    CxTR1.SAP names and each destination write on the master port that CxTR1.DAP names (0: port 0, 1: port 1)."
    [RM0456 r7 §17.4.10 p.716; §17.8.10 SAP p.744, DAP p.743]
  - GPDMA-085-port-arbitration (stub, new): arbitration of each master port's transfers separately. [RM0456 r7
    §17.4.11 p.721] No warning: only the instants differ, and they are a gap (GPDMA-050) on either port.
  - GPDMA-086-link-transfer-port (stub, new): each 32-bit read of a linked-list load on the port `LAP` names, with
    the channel's privilege, nonsecure while TZEN = 0. [RM0456 r7 §17.4.11 p.721; §17.8.9 p.741; §17.4.15 p.728;
    §3.5.5 p.163]
  - GPDMA-116-unprivileged-access-warning (in, new): an unprivileged access to a field that GPDMA-118 or GPDMA-119
    protects raises one unimplemented-feature warning and acts as a privileged one.
  - GPDMA-117-stub-feature-use (in): the conditions without "SAP/DAP/LAP = 1, PRIVx = 1", and the plain transfer
    "LLR, offsets and triggers ignored".
  - GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes (stub, new): an unprivileged read of a field
    of a privileged channel returns 0, and an unprivileged write of one has no effect. [RM0456 r7 §17.4.15 p.728;
    §17.8.2 p.735; §17.8.4 p.736]
- Tests: `gpdma_014_privcfgr` (protected) changes: the enable with PRIV0 = 1 raises no warning, and the total is 1, not
  2. New: `gpdma_116_unprivileged_warning`, `gpdma_117_built_no_warning`, the `[stub]` plans `gpdma_085`, `gpdma_086`,
  `gpdma_118`, `gpdma_119`. The `[stub]` plans `gpdma_018_privilege` and `gpdma_084_ports` go. The unit tests
  `a_channel_sap_picks_the_port`, `channel_attributes_reach_the_middleware` and
  `gpdma_in_a_harness_issues_on_its_port` cover GPDMA-084, GPDMA-018 and GPDMA-019. `channel_attributes_reach_the_middleware`
  also needs the source side: it checks the destination writes only.
- Also changed, as consequences: the scope paragraph, the master-port row of the ports table, the model-warnings
  note, a `HAL_DMA_ConfigChannelAttributes` row in the HAL flows, the promotion notes, and tests.md's coverage line.

### The read half of GPDMA-116 (2026-11-19)
Question (part 4.14b, "No new debt" exit 2): GPDMA-116-unprivileged-access-warning asks for a warning at every
unprivileged read of a field that GPDMA-118-privileged-field-reads protects. The model can warn only from a read
method. CxSR (its `FIFOL` read method) and MISR (its register read method) have one. CxLBAR, CxCR, CxTR1..CxLLR,
CxTR3 and CxBR2 are plain storage. An access rule sees the attributes only, with no state and no `fx`
(register-dsl.md "Access check"). A warning on those reads therefore needs a read method per field or a framework
change. That work belongs with the open scope question whether GPDMA-118 and GPDMA-119 are modeled now.
- Decision: split GPDMA-116 by the fields it covers. GPDMA-116 stays `in` for the writes (every field that
  GPDMA-119-privileged-field-writes protects) and for the built reads of CxSR and MISR. The reads of the other
  fields become the stub GPDMA-123-unprivileged-read-warning, promoted with GPDMA-118. Its intent stays the same: a
  warning at each access where v1 differs from the RM. The reads it leaves out return the stored field in v1, as
  before, so only the warning moves. A CxFCR read returns 0 both in v1 and under the RM, so no requirement asks for
  a warning there.
- Old text (GPDMA-116): "If an unprivileged access reads a field that GPDMA-118-privileged-field-reads forces to 0 or
  writes a field that GPDMA-119-privileged-field-writes protects, then the GPDMA shall emit one unimplemented-feature
  trace warning for that access and make the access as a privileged access would."
- New text (GPDMA-116): "If an unprivileged access writes a field that GPDMA-119-privileged-field-writes protects, or
  reads channel x's CxSR while PRIVx = 1, or reads MISR while a channel has PRIVx = 1, then the GPDMA shall emit one
  unimplemented-feature trace warning for that access and make the access as a privileged access would."
- New text (GPDMA-123-unprivileged-read-warning, stub): "If an unprivileged access reads a field of channel x's
  CxLBAR, CxCR, CxTR1, CxTR2, CxBR1, CxSAR, CxDAR, CxLLR, CxTR3 or CxBR2 while PRIVx = 1, then the GPDMA shall emit
  one unimplemented-feature trace warning for that access and make the read as a privileged read would."
  [RM0456 r7 §17.4.15 p.728]
- Tests: `gpdma_116_unprivileged_warning` is unchanged. Its reads are of C0SR, C1SR and MISR only, and those stay in
  GPDMA-116. New `[stub]` plan: `gpdma_123_unprivileged_read_warning`. The unit test
  `every_unprivileged_access_to_a_privileged_channel_warns_once` (`src/gpdma/tests.rs`) reads CxSR only, so it fits
  the new text.
- Also changed: GPDMA-118's v1 note, the ID-mapping line, and tests.md's coverage line (91 requirements, 16 stub).
- Source: RM0456 r7 §17.4.15 p.728; §17.8.4 p.736; specs/architecture/register-dsl.md "Access check";
  `crates/sim-periph-stm32/src/gpdma.rs` (`misr`, `fifol`, the write methods).

### Register privilege protection modeled (2026-11-19)
Question: the human decided Q27 (a) on 2026-11-19: GPDMA's register privilege protection is modeled now (part
4.14c). So GPDMA-118, GPDMA-119 and GPDMA-123 are to be promoted, and GPDMA-116's warning may apply only where a
behavior stays unbuilt. GPDMA-119 also left an open point: an unprivileged write of PRIVx of an unprivileged channel.
- Decision on the scope: per Q27 (a), GPDMA-118 and GPDMA-119 become `in`.
- Decision on the open point: an unprivileged write of PRIVCFGR changes no bit, for privileged and unprivileged
  channels alike, and raises no warning. This is the new GPDMA-124-privcfgr-unprivileged-write. The sources decide
  it, so it needs no hardware check:
  - RM0456 r7 §17.8.2 p.735 makes PRIVCFGR's write privileged-only ("A write access to this register must be
    privileged"), while reads may be unprivileged.
  - §17.4.15 p.728 says the channel's privilege is "configured by a privileged agent".
  - §3.6.3 p.172 states the chip-wide rule for such a resource: "Any unprivileged transaction trying to access a
    privileged resource is considered as illegal", with "a silent-fail behavior, returning all zero data for read and
    ignoring any write", "no illegal access event", and no bus error except on an instruction fetch.
  - The same pattern is spelled out bit by bit for the comparable PRIVCFGR-style bits of other blocks: FLASH NSPRIV
    (§7.9.32, "A ... unprivileged write access on NSPRIV bit is ignored") and EXTI (§23.5.2, "An unprivileged write
    access is discarded").
- Decision on GPDMA-116 and GPDMA-123: both are retired, and nothing is left to warn about.
  - Both were v1 stand-ins that marked the accesses where v1 differed from the RM, not RM behavior.
  - With GPDMA-118, GPDMA-119 and GPDMA-124 in, every unprivileged access to a protected field behaves as the RM
    says.
  - §3.6.3 p.172 makes the illegal access silent, so a warning would report correct behavior.
  - The IDs stay in spec.md as `Status: retired` with their successors, so links and old test names resolve.
- Also decided, as consequences in GPDMA-119 and GPDMA-124: an unprivileged write never reaches the field. It
  therefore raises none of the P1 warnings of GPDMA-014-privcfgr-storage, GPDMA-022-cr-locked-fields or
  GPDMA-023-config-locked-while-enabled, even on an enabled channel.
- Old text:
  - GPDMA-116 (in): "If an unprivileged access writes a field that GPDMA-119-privileged-field-writes protects, or reads
    channel x's CxSR while PRIVx = 1, or reads MISR while a channel has PRIVx = 1, then the GPDMA shall emit one
    unimplemented-feature trace warning for that access and make the access as a privileged access would."
  - GPDMA-118 (stub): unchanged text, with a v1 note.
  - GPDMA-119 (stub): "If an unprivileged access writes a field of channel x while PRIVx = 1 (a field of channel x's
    registers CxLBAR..CxLLR, CxTR3 and CxBR2, or PRIVCFGR.PRIVx), then the GPDMA shall leave that field and the
    channel's state unchanged."
  - GPDMA-123 (stub): the warning at an unprivileged read of the configuration fields.
- New text:
  - GPDMA-116: retired.
  - GPDMA-118 (in): the same text.
  - GPDMA-119 (in): "If an unprivileged access writes a field of channel x's registers CxLBAR..CxLLR, CxTR3 or CxBR2
    while PRIVx = 1, then the GPDMA shall leave that field and the channel's state unchanged, without the trace
    warnings of GPDMA-022-cr-locked-fields and GPDMA-023-config-locked-while-enabled." [§17.4.15 p.728; §3.6.3 p.172]
  - GPDMA-123: retired.
  - GPDMA-124 (in, new): "If an unprivileged access writes PRIVCFGR, then the GPDMA shall leave every PRIVx unchanged,
    for privileged and unprivileged channels alike, without the trace warning of GPDMA-014-privcfgr-storage."
    [§17.8.2 p.735; §17.4.15 p.728; §3.6.3 p.172]
- Tests:
  - `gpdma_116_unprivileged_warning` (protected) is wrong under the new text and is removed. It expected a warning on
    every step, and the values of a privileged access on C0SR, C0BR1, MISR and PRIVCFGR.
  - New: `gpdma_118_privileged_reads`, `gpdma_119_privileged_writes` and `gpdma_124_privcfgr_unprivileged_write`
    (`tests/gpdma/privilege.rs`).
  - Unit tests the implementer changes: `every_unprivileged_access_to_a_privileged_channel_warns_once`
    (`src/gpdma/tests.rs`) expects warnings and must go or be rewritten.
- Also changed: the scope paragraph (the register privilege protection is `in`), the model-warnings note, GPDMA-117's
  source note, the promotion notes, the ID-mapping line, and tests.md.
- Source: the human's decision Q27 (a) (scope); RM0456 r7 §17.4.15 p.728, §17.8.2 p.735, §17.8.4 p.736, §3.6.3
  p.172.

### The RCC's gate in front of the window (2026-11-20)
Question (part 4.13b2): the `clock` input no longer gates the window (`#[bus_clock(GATE_OFF)]` is gone); the RCC's
gate `rcc.gpdma1_bus()`, memory access middleware in front of the window, answers while `gpdma1_hclk` is off
(RCC-119-gated-access-answer; specs/architecture/memory-access.md). The `clock` input stays: GPDMA-010-clock-off times
the slots on it. What do GPDMA-012, GPDMA-121, and the Ports say now?
- Decision: GPDMA-012 keeps its ID, its behavior and its test (`gpdma_012_bus_clock_off` in
  `crates/sim-board-stm32u585/tests/tim_dma.rs`, unchanged), and names the gate as what answers; GPDMA-010 doesn't
  change (it is about the clock, not the window). Source: RM0456 r7 §11.4.24 p.503; RCC decisions "The gate in place
  of the bus-clock inputs". The gate sits on the interconnect's output to the window, so every master's access passes
  it ("for every bus master" holds).
- Old text of GPDMA-012: "While `gpdma1_hclk` is off (including the two cycles of RCC-051-clock-enable-latency), bus
  reads of the GPDMA window shall return 0 and writes be ignored, without a trace warning, for every bus master."
  New: the same, then "; the RCC's gate in front of the window answers them (RCC-054-board-clock-wiring,
  RCC-119-gated-access-answer)." The cite drops builder-and-ports.md "Access policies per address range" and adds
  RCC-119 and memory-access.md.
- Old text of GPDMA-121: "... or a peripheral window through its range's access policy and bus-clock gating (...)".
  New: "... through its range's access policy and the middleware in front of it, the AHB-to-APB bridge and the RCC's
  gate (...)".
- Old text of GPDMA-120: "The U585 board shall map GPDMA1 inside the AHB1 segment (an AHB range, no element),
  connect ...". New: "The U585 board shall map GPDMA1 on the AHB1 bus (no bridge) behind the RCC's gate
  `rcc.gpdma1_bus()`, connect ..." (segments and their elements are gone from the board, which places GPDMA1 with
  `gated`, `crates/sim-board-stm32u585/src/lib.rs`).
- Also changed: the Ports row of `clock` ("Also the bus clock (`#[bus_clock(GATE_OFF)]`): gating ..." becomes "The
  window's gating is not this input but the RCC's gate `rcc.gpdma1_bus()` in front of the window, which follows the
  same line ...").
