// Spike study code (specs/planned/dma/spikes/renode-interrupts.md), never built by ./x: a Renode 1.17.0 peripheral
// at 0x4041_0000 that raises an interrupt at a set instant of virtual time and records where irq.S takes it. At END
// or FAULT it writes its report to $RM_OUT and pauses the emulation; the driver kills Renode.
//
// $RM_SCHED, how an event is scheduled:
//   action    machine.ScheduleAction, which itself syncs the CPU's time and asks the CPU to return
//   timer     a one-shot LimitTimer of 1 GHz, its limit the delay in ns, after cpu.SyncTime()
//   nosync    the same without cpu.SyncTime()
//   guard     action, and while the line is set an empty event every GuardInstructions
//   restart   action, then machine.TryRestartTranslationBlockOnCurrentCpu, which ends the block at the access
// Periodic events (the cost firmware) are at absolute instants: each callback schedules the next from its own time.
using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Peripherals.CPU;
using Antmicro.Renode.Peripherals.Timers;
using Antmicro.Renode.Time;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class IrqProbe : IDoubleWordPeripheral, IKnownSize
    {
        public IrqProbe(IMachine machine)
        {
            this.machine = machine;
            sched = Environment.GetEnvironmentVariable("RM_SCHED") ?? "action";
            outPath = Environment.GetEnvironmentVariable("RM_OUT");
            IRQ = new GPIO();
            timer = new LimitTimer(machine.ClockSource, 1000000000, this, "event", uint.MaxValue, Direction.Ascending,
                false, WorkMode.OneShot, true);
            timer.LimitReached += Fire;
        }

        public GPIO IRQ { get; }

        public long Size => 0x10000;

        public void Reset()
        {
        }

        public uint ReadDoubleWord(long offset)
        {
            Cpu().SyncTime();
            var late = (Now() - fireDue) / NsPerInstruction;
            lateSum += late;
            lateMax = Math.Max(lateMax, late);
            return IRQ.IsSet ? 1u : 0u;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            var c = Cpu();
            switch(offset)
            {
                case 0x0C:
                    current = value;
                    break;
                case 0x00:
                    if(sched != "nosync")
                    {
                        c.SyncTime();
                    }
                    armTime = Now();
                    armCount = c.ExecutedInstructions;
                    due = armTime + (ulong)value * NsPerInstruction;
                    if(value == 0)
                    {
                        Fire();
                        if(current >> 30 == 1)
                        {
                            // Renode loses this wake: where the core is a millisecond later
                            machine.ScheduleAction(TimeInterval.FromTicks(1000000), _ =>
                            {
                                laps.AppendFormat("asleep pc 0x{0:x}, instructions since the store {1}\n",
                                    cpu.PC.RawValue, cpu.ExecutedInstructions - armCount);
                                Finish("asleep");
                            });
                        }
                    }
                    else
                    {
                        Schedule((ulong)value * NsPerInstruction);
                    }
                    if(sched == "restart")
                    {
                        machine.TryRestartTranslationBlockOnCurrentCpu();
                    }
                    break;
                case 0x04:
                    c.SyncTime();
                    entryTime = Now();
                    entryCount = c.ExecutedInstructions;
                    entryClock = machine.ClockSource.CurrentValue.Ticks;
                    counter = value;
                    break;
                case 0x24:
                    // the counted instructions and the branches among them; at a multiple of 31 the opcode at the
                    // interrupted PC tells whether the branch (0xE7xx) is still to come
                    var straight = (current >> 20 & 0xF) * 100;
                    ulong executed = counter;
                    if(counter > straight && current >> 30 == 0)
                    {
                        var x = counter - straight;
                        executed += x / 31;
                        if(x % 31 == 0 && machine.SystemBus.ReadWord(value) >> 8 == 0xE7)
                        {
                            executed--;
                        }
                    }
                    Record(current, armTime, armCount, due, fireTime, fireCount, fireClock, entryTime, entryCount,
                        entryClock, counter, executed);
                    break;
                case 0x08:
                    IRQ.Unset();
                    break;
                case 0x1C:
                    c.SyncTime();
                    generation++; // an event scheduled before is void
                    period = (ulong)value * NsPerInstruction;
                    due = Now() + period;
                    if(period != 0)
                    {
                        Schedule(period);
                    }
                    break;
                case 0x18:
                    c.SyncTime();
                    laps.AppendFormat("lap {0} {1} {2} {3} {4}\nlatest {5}\n", (long)(watch.Elapsed.TotalMilliseconds * 1e6),
                        c.ExecutedInstructions, Now(), fired, lateSum, lateMax);
                    lateMax = 0;
                    watch.Start();
                    break;
                case 0x28:
                    laps.AppendFormat("systick {0}\n", value);
                    break;
                case 0x10:
                    Finish("end");
                    break;
                default:
                    Finish("fault");
                    break;
            }
        }

        private void Schedule(ulong ns)
        {
            if(sched != "timer" && sched != "nosync")
            {
                var scheduled = generation;
                machine.ScheduleAction(TimeInterval.FromTicks(ns), _ =>
                {
                    if(scheduled == generation)
                    {
                        Fire();
                    }
                });
                return;
            }
            timer.Limit = ns;
            timer.Value = 0;
            timer.Enabled = true;
        }

        private void Fire()
        {
            fireTime = Now();
            fireCount = cpu.ExecutedInstructions;
            fireClock = machine.ClockSource.CurrentValue.Ticks;
            fireDue = due;
            fired++;
            if(period != 0)
            {
                due += period;
                Schedule(due - fireTime);
            }
            IRQ.Set();
            Guard();
        }

        // Renode's sleeping core skips to the next clock event or the quantum's end without a look at pending interrupts;
        // these events end the skip.
        private void Guard()
        {
            if(sched == "guard" && IRQ.IsSet)
            {
                machine.ScheduleAction(TimeInterval.FromTicks(GuardInstructions * NsPerInstruction), _ => Guard());
            }
        }

        private TranslationCPU Cpu()
        {
            if(cpu == null)
            {
                machine.SystemBus.TryGetCurrentCPU(out var c);
                cpu = (TranslationCPU)c;
            }
            return cpu;
        }

        private ulong Now() => machine.ElapsedVirtualTime.TimeElapsed.Ticks;

        private void Record(params ulong[] values)
        {
            foreach(var v in values)
            {
                hash = (hash ^ v) * 0x100000001B3UL;
                records.Append(v).Append(' ');
            }
            records.Append('\n');
        }

        private void Finish(string how)
        {
            var o = new StringBuilder();
            o.AppendFormat("how {0}\nmips {1}\nmax_block {2}\nquantum {3}\nhash {4:x16}\n", how, cpu.PerformanceInMips,
                cpu.MaximumBlockSize, machine.LocalTimeSource.Quantum.Ticks, hash);
            o.Append(laps).Append("records\n").Append(records);
            // written aside and renamed, so the driver sees a whole report
            File.WriteAllText(outPath + ".part", o.ToString());
            File.Move(outPath + ".part", outPath);
            machine.PauseAndRequestEmulationPause();
        }

        private const ulong NsPerInstruction = 10; // at the L552's default 100 MIPS

        private const ulong GuardInstructions = 10;

        private readonly IMachine machine;
        private readonly string sched;
        private readonly string outPath;
        private readonly LimitTimer timer;
        private readonly Stopwatch watch = new Stopwatch();
        private readonly StringBuilder records = new StringBuilder();
        private readonly StringBuilder laps = new StringBuilder();
        private TranslationCPU cpu;
        private uint current;
        private uint counter;
        private ulong armTime, armCount, due, fireDue, fireTime, fireCount, fireClock, entryTime, entryCount, entryClock;
        private ulong period, generation, fired, lateSum, lateMax;
        private ulong hash = 0xCBF29CE484222325UL;
    }
}
