//! Slow paths of generated code: host-backed accesses the fast path declined (crossings into a page that
//! needs the slow path or into another region, code pages) and word accesses the register image serves by its
//! kind byte (at a run-time address, or from the interpreter) are done here, everything else goes to the
//! environment's bus, also every access the machine must see by its page's machine bits
//! (machine-description.md "JIT view"). Stores to code pages invalidate the overlapping blocks (jit-memory.md "Code-write detection").
//! Every call lends guest memory to the environment through its [`BusCx`].
#![forbid(unsafe_code)]

use sim_types::{Addr, Size};

use crate::cache::Blocks;
use crate::env::{Access, BusCx, EngineProbe, Env};
use crate::hooks::SlowCall;
use crate::lower::info;
use crate::runtime::{
    Callbacks, GuestMemory, ImageSlot, PAGE_IMAGE, PAGE_MAPPED, Reply, Slow, Status,
};

/// The callbacks of one `enter` call.
pub(crate) struct Handler<'a, E: Env> {
    pub env: &'a mut E,
    pub blocks: &'a mut Blocks,
    /// The dispatch number of the running block (the clock of background compilation, `Engine::run`).
    pub clock: u64,
    /// Budget at the start of the run (for the access time).
    pub initial: i64,
    /// The fault of the last `Fault` status.
    pub fault: &'a mut Option<E::Fault>,
    /// A slow path requested an exit.
    pub exit_requested: bool,
}

const fn bytes(size: Size) -> u32 {
    size.bits() / 8
}

impl<E: Env> Handler<'_, E> {
    /// Access time of a slow path: cycles from the run start to the start of the current instruction.
    fn at(&self, budget: i64, info: u64) -> u64 {
        (self.initial - budget - info::rest(info).cast_signed()).cast_unsigned()
    }

    /// A load `a` the slow path serves itself on a page with load-table entry `e` (an image word or host memory):
    /// from the register image ([`EngineProbe::ImageServed`], no [`EngineProbe::At`]), or from host memory the
    /// machine need not see; `None` sends it to the bus.
    #[expect(
        clippy::inline_always,
        reason = "as `Callbacks::load`, which it is part of"
    )]
    #[inline(always)]
    fn load_itself(
        &mut self,
        mem: &GuestMemory,
        e: usize,
        (a, budget): (Access, i64),
        info: u64,
    ) -> Option<Reply> {
        let addr = a.addr.get();
        let value = if let Some((value, served)) = mem.image_load(e, addr, (info, budget)) {
            self.image_served(served);
            value
        } else {
            let n = bytes(a.size);
            if !local(mem, e, (addr, n), false) {
                return None;
            }
            self.env.probe(EngineProbe::At {
                call: SlowCall::Load,
            });
            self.env.probe(EngineProbe::Served {
                store: false,
                code: false,
            });
            let mut b = [0u8; 4];
            mem.read(addr, &mut b[..n as usize]);
            u32::from_le_bytes(b)
        };
        Some(Reply {
            value: u64::from(value),
            status: Status::Continue,
        })
    }

    /// A store of `value` with `a` the slow path does itself on a page with store-table entry `e` (an image word or
    /// host memory): into the register image, or into host memory the machine need not see, translated code there
    /// invalidated; `None` sends it to the bus.
    #[expect(
        clippy::inline_always,
        reason = "as `Callbacks::store`, which it is part of"
    )]
    #[inline(always)]
    fn store_itself(
        &mut self,
        slow: &mut Slow<'_>,
        e: usize,
        (a, value): (Access, u32),
        info: u64,
    ) -> Option<Status> {
        let addr = a.addr.get();
        let decided = info::image_decided(info);
        if let Some(served) = slow.mem.image_store(e, (addr, a.size), value, decided) {
            self.image_served(served);
            return Some(Status::Continue);
        }
        let n = bytes(a.size);
        if !local(&slow.mem, e, (addr, n), true) {
            return None;
        }
        self.env.probe(EngineProbe::At {
            call: SlowCall::Store,
        });
        self.env.probe(EngineProbe::Served {
            store: true,
            code: slow.mem.has_code(addr, n),
        });
        // A CPU store into translated code: the store completes; if it hit the running block, the block
        // ends after this instruction and the dispatcher continues internally with the new code.
        let bytes = &value.to_le_bytes()[..n as usize];
        let mem = slow.mem.reborrow();
        let (_, modified) = self.blocks.write(mem, addr, bytes, Some(slow.current));
        Some(if modified {
            Status::Stop
        } else {
            Status::Continue
        })
    }

    /// Reports an access the register image served ([`EngineProbe::ImageServed`]).
    fn image_served(&mut self, served: ImageSlot) {
        self.env.probe(EngineProbe::ImageServed {
            mapping: served.mapping,
            slot: served.slot,
            kind: served.kind,
        });
    }

    /// Converts a bus result into a status (recording the fault or exit request).
    fn status<T>(&mut self, r: Result<T, E::Fault>, exit: bool) -> (Option<T>, Status) {
        match r {
            Ok(v) if exit => {
                self.exit_requested = true;
                (Some(v), Status::Stop)
            }
            Ok(v) => (Some(v), Status::Continue),
            Err(f) => {
                *self.fault = Some(f);
                (None, Status::Fault)
            }
        }
    }
}

/// Whether the slow path does an access of `n` bytes at `addr` (a store if `store`) itself: host memory
/// (writable for a store) on pages the machine does not need to see. `e` is the entry of the first byte's page in
/// the table of the access, so an access to a page without host memory (MMIO) is decided by it alone.
#[inline]
fn local(mem: &GuestMemory, e: usize, (addr, n): (u32, u32), store: bool) -> bool {
    e & PAGE_MAPPED != 0 && mem.is_host_backed(addr, n, store) && !mem.machine_sees(addr, n, store)
}

fn access(addr: u32, info: u64) -> Access {
    Access {
        addr: Addr::new(addr),
        size: info::size(info),
        kind: info::kind(info),
        unprivileged: info::unprivileged(info),
    }
}

impl<E: Env> Callbacks for Handler<'_, E> {
    fn registers(&mut self) -> &mut [u8] {
        bytemuck::bytes_of_mut(self.env.registers())
    }

    #[expect(
        clippy::inline_always,
        reason = "machine S2-const callgrind: with `store` -13 host instructions per MMIO access in the gate \
                  profile, -6 in release (LLVM keeps both out of their trampolines; mmio.md#decisions)"
    )]
    #[inline(always)]
    fn load(&mut self, slow: Slow<'_>, addr: u32, info: u64) -> Reply {
        let a = access(addr, info);
        // A page without an image word and without host memory (MMIO) goes to the bus after this one test.
        let e = slow.mem.entry(addr, false);
        if e & (PAGE_IMAGE | PAGE_MAPPED) != 0
            && let Some(reply) = self.load_itself(&slow.mem, e, (a, slow.budget), info)
        {
            return reply;
        }
        self.env.probe(EngineProbe::At {
            call: SlowCall::Load,
        });
        let at = self.at(slow.budget, info);
        let mut cx = BusCx::new(at, slow.mem, self.blocks, Some(slow.current));
        let r = self.env.read(a, &mut cx);
        let exit = cx.exit_requested();
        let (v, status) = self.status(r, exit);
        Reply {
            value: v.map_or(0, u64::from),
            status,
        }
    }

    #[expect(clippy::inline_always, reason = "as `load`")]
    #[inline(always)]
    fn store(&mut self, mut slow: Slow<'_>, addr: u32, value: u32, info: u64) -> Status {
        let a = access(addr, info);
        let e = slow.mem.entry(addr, true);
        if e & (PAGE_IMAGE | PAGE_MAPPED) != 0
            && let Some(status) = self.store_itself(&mut slow, e, (a, value), info)
        {
            return status;
        }
        self.env.probe(EngineProbe::At {
            call: SlowCall::Store,
        });
        let at = self.at(slow.budget, info);
        let mut cx = BusCx::new(at, slow.mem, self.blocks, Some(slow.current));
        let r = self.env.write(a, value, &mut cx);
        let exit = cx.exit_requested();
        self.status(r, exit).1
    }

    fn helper(&mut self, slow: Slow<'_>, args: &[u64], info: u64) -> Reply {
        self.env.probe(EngineProbe::At {
            call: SlowCall::Helper,
        });
        let at = self.at(slow.budget, info);
        let mut cx = BusCx::new(at, slow.mem, self.blocks, Some(slow.current));
        let r = self.env.helper(info::helper_id(info), args, &mut cx);
        let exit = cx.exit_requested();
        let (v, status) = self.status(r, exit);
        Reply {
            value: v.unwrap_or(0),
            status,
        }
    }
}
