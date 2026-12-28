import sys,re
B=sys.argv[1]; F=sys.argv[2]=='f'
p=B+'/crates/sim-model-cortex-m/src/lib.rs'; s=open(p).read()
i=s.index("    pub fn run_until(&mut self, t: Instant) -> Instant {"); j=s.index("    /// Host code's operation on the chip at the core's now",i)
settle="                self.bus.settle(now);\n" if F else ""
new="""    pub fn run_until(&mut self, t: Instant) -> Instant {
        if self.stop.is_some() {
            return t;
        }
        loop {
            let now = self.now();
            let mut end = self.bus.wake(now, t);
            // A constant: no code on a chip without lines.
            let lines = C::LINES.into_iter();
            self.core.hand_over(&mut self.bus, |state, input| {
                lines.for_each(|lines| lines(state).hand_over(input));
            });
            if self.stop.is_some() {
SETTLE                return t;
            }
            if now >= t {
SETTLE                return now;
            }
            let clock = (C::CLOCK)(self.bus.bus().state()).value();
            // #[gamma::skip(cond.always_true, reason = "the switch to the same clock changes nothing")]
            if clock != self.clock {
                self.switch(clock);
            }
            let done = CycleAt::new((self.cycles - self.start).get());
            if end < t {
                end = self.beside(done, (end, t));
            }
            let budget = Budget {
                clock: self.segment,
                first: done,
                cycles: self.segment.clock().first_at_or_after(end) - done,
            };
            let progress = self.translator.run(&mut self.core, &mut self.bus, budget);
            self.cycles = self.cycles + progress.cycles;
            if let CoreState::Stopped { stop: reason, pc } = progress.core {
                let at = self.now();
                self.stop = Some(Stop { reason, pc, at });
            }
        }
    }

    #[inline(never)]
    fn beside(&mut self, done: CycleAt, (end, t): (Instant, Instant)) -> Instant {
        match self.core.asleep() {
            None => end,
            Some(asleep) => self.beside_asleep(asleep, done, t),
        }
    }

    #[inline(never)]
    fn beside_asleep(&mut self, asleep: sim_engine::Asleep, done: CycleAt, t: Instant) -> Instant {
        let own = (asleep.event).and_then(|event| self.segment.clock().edge(done + event));
        self.bus.wake_asleep(own.map_or(t, |own| own.min(t)))
    }

""".replace("SETTLE",settle)
s=s[:i]+new+s[j:]; open(p,'w').write(s)
p=B+'/crates/sim-engine/src/lib.rs'; s=open(p).read()
i=s.index("    /// Wakes the models and the masters of the chip due at or before `through` ([`Bus::wake`])"); k=s.index("/// How a core sleeps",i)
if F:
    i=s.index("    /// Prototype of feature 5d: [`TrackedBus::wake`]")
body="""    /// As 5a2 has it.
    #[inline(never)]
    pub fn wake(&mut self, through: sim::time::Instant, t: sim::time::Instant) -> sim::time::Instant {
WATCHED        self.woken(through, sim::memory::WakeUntil::Due);
MET        let bus = &mut self.tracked.bus;
        let end = bus.head().map_or(t, |head| head.min(t));
        bus.end_run_at(end);
        end
    }

    pub fn wake_asleep(&mut self, through: sim::time::Instant) -> sim::time::Instant {
        let end = self.woken(through, sim::memory::WakeUntil::CoreInput);
        self.tracked.bus.end_run_at(end);
        end
    }

    #[inline]
    fn woken(&mut self, through: sim::time::Instant, until: sim::memory::WakeUntil) -> sim::time::Instant {
        let Tracked { code, bus } = &mut self.tracked;
        let mut touched = false;
        let reached = bus.wake_each(through, until, |stored| touched |= code.stored(&stored));
        if touched {
            code.changed();
        }
        reached
    }
METFN}

"""
if F:
    body=body.replace("WATCHED","        let watched = self.tracked.bus.is_watched();\n").replace("METFN","""
    /// Prototype: after the wake-ups, so that no start is lost: a run that met an output's code turns the transfers eager.
    #[cold]
    #[inline(never)]
    fn met(&mut self, through: sim::time::Instant) {
        let Tracked { code, bus } = &mut self.tracked;
        if core::mem::take(&mut code.met) {
            bus.make_eager(through);
            code.changed();
        }
    }
""").replace("MET","        if watched {\n            self.met(through);\n        }\n")
else: body=body.replace("WATCHED","").replace("METFN","").replace("MET","")
s=s[:i]+body+s[k:]; open(p,'w').write(s)
