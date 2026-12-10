// Spike study code (specs/planned/connections/spikes/renode-instant.md), never built by ./x: a Renode 1.17.0
// peripheral at 0x4041_0000 that records, per bus access of instant.S, the candidate instants of the access and
// checks each candidate's step against the instruction distance the firmware encodes (a write's value, a read's
// offset 0x100 + 4 * distance). A write to offset 8 ends the access segment, one to offset 4 the run: the peripheral
// writes its report to $RI_OUT and pauses the emulation, and the driver kills Renode; a write to offset 0xC is the
// firmware's fault handler.
//
// $RI_MODE, what is read per access:
//   none      nothing (the cost baseline: the peripheral's own bookkeeping only)
//   instr     cpu.ExecutedInstructions
//   hook      a block-begin hook keeps the block's start and its ExecutedInstructions; an access adds the
//             instructions from the block's start to its PC
//   sync      cpu.SyncTime(), then machine.ElapsedVirtualTime
//   nosync    every candidate, without SyncTime
//   syncall   cpu.SyncTime(), then every candidate
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Peripherals.CPU;
using Antmicro.Renode.Time;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class InstantProbe : IDoubleWordPeripheral, IKnownSize
    {
        public InstantProbe(IMachine machine)
        {
            this.machine = machine;
            mode = Environment.GetEnvironmentVariable("RI_MODE") ?? "nosync";
            outPath = Environment.GetEnvironmentVariable("RI_OUT") ?? "instant-probe.txt";
            if(mode == "hook")
            {
                var hooked = (TranslationCPU)machine.SystemBus.GetCPUs().First();
                hooked.SetHookAtBlockBegin((pc, size) =>
                {
                    blockStart = pc;
                    blockCount = hooked.ExecutedInstructions;
                });
            }
        }

        public long Size => 0x10000;

        public void Reset()
        {
        }

        public uint ReadDoubleWord(long offset)
        {
            Access(offset, offset >= 0x100 ? (ulong)(offset - 0x100) / 4 : 0);
            return 0;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            if(offset == 4)
            {
                Access(offset, 0);
                Finish("end");
                return;
            }
            if(offset == 8)
            {
                lap = watch.Elapsed;
                return;
            }
            if(offset == 0xC)
            {
                Finish("fault");
                return;
            }
            Access(offset, value);
        }

        private void Access(long offset, ulong expected)
        {
            if(count == 0)
            {
                watch.Start();
                machine.SystemBus.TryGetCurrentCPU(out var c);
                cpu = (TranslationCPU)c;
                mips = cpu.PerformanceInMips;
            }
            var r = new ulong[Fields];
            r[0] = (ulong)offset;
            r[1] = expected;
            switch(mode)
            {
                case "none":
                    break;
                case "instr":
                    r[2] = cpu.ExecutedInstructions;
                    break;
                case "hook":
                    // the block's count at its start, plus the instructions from its start to this one: a block is
                    // straight-line code, a Thumb instruction 32-bit when its first halfword starts 0b11101, 0b11110,
                    // or 0b11111
                    var n = 0UL;
                    for(var pc = blockStart; pc < cpu.PC.RawValue; n++)
                    {
                        pc += (ulong)(machine.SystemBus.ReadWord(pc) >> 11 >= 0x1D ? 4 : 2);
                    }
                    r[2] = blockCount + n;
                    break;
                case "sync":
                    cpu.SyncTime();
                    r[5] = machine.ElapsedVirtualTime.TimeElapsed.Ticks;
                    break;
                case "nosync":
                case "syncall":
                    if(mode == "syncall")
                    {
                        cpu.SyncTime();
                    }
                    r[2] = cpu.ExecutedInstructions;
                    r[3] = cpu.GetCurrentInstructionsCount();
                    r[4] = cpu.ElapsedCycles;
                    r[5] = machine.ElapsedVirtualTime.TimeElapsed.Ticks;
                    r[6] = machine.LocalTimeSource.ElapsedVirtualTime.Ticks;
                    r[7] = machine.ClockSource.CurrentValue.Ticks;
                    r[8] = cpu.PC.RawValue;
                    break;
            }
            for(var f = 0; f < Fields; f++)
            {
                hash = (hash ^ r[f]) * 0x100000001B3UL;
            }
            if(count > 0 && expected > 0)
            {
                for(var f = 2; f < Checked; f++)
                {
                    var step = r[f] - prev[f];
                    // instructions and cycles step by the distance; virtual time by distance / MIPS microseconds
                    var ok = f <= 4 ? step == expected
                        : step * mips * 1000000UL == expected * TimeInterval.TicksPerSecond;
                    if(ok)
                    {
                        match[f]++;
                    }
                    else
                    {
                        if(miss[f] < 5)
                        {
                            firstMisses[f].AppendFormat(" #{0}:+{1}/exp{2}", count, step, expected);
                        }
                        miss[f]++;
                    }
                }
            }
            if(count < Kept)
            {
                kept.Append(count);
                foreach(var v in r)
                {
                    kept.Append(' ').Append(v);
                }
                kept.Append('\n');
            }
            prev = r;
            count++;
        }

        private void Finish(string how)
        {
            watch.Stop();
            var o = new StringBuilder();
            o.AppendFormat("how {0}\nmode {1}\naccesses {2}\nwindow_ns {3}\nhash {4:x16}\n", how, mode, count,
                (long)(lap.TotalMilliseconds * 1e6), hash);
            o.AppendFormat("max_block {0}\n", cpu.MaximumBlockSize);
            o.AppendFormat("compute_ns {0}\n",(long)((watch.Elapsed - lap).TotalMilliseconds * 1e6));
            o.AppendFormat("mips {0}\nticks_per_second {1}\nquantum_ticks {2}\n", mips, TimeInterval.TicksPerSecond,
                machine.LocalTimeSource.Quantum.Ticks);
            o.AppendFormat("final_instructions {0}\nfinal_virtual_ticks {1}\n", cpu?.ExecutedInstructions,
                machine.ElapsedVirtualTime.TimeElapsed.Ticks);
            for(var f = 2; f < Checked; f++)
            {
                o.AppendFormat("field {0} {1} match {2} miss {3}{4}\n", f, Names[f], match[f], miss[f], firstMisses[f]);
            }
            o.Append("records\n").Append(kept);
            // written aside and renamed, so the report the driver sees is whole; the driver then kills Renode, whose
            // own exit (Emulator.Exit, from the CPU thread) never returned in this spike
            File.WriteAllText(outPath + ".part", o.ToString());
            File.Move(outPath + ".part", outPath);
            machine.PauseAndRequestEmulationPause();
        }

        // a record: offset, expected distance, then the candidates (Checked of them end before the PC)
        private const int Fields = 9;
        private const int Checked = 8;
        private const int Kept = 40000;
        private static readonly string[] Names =
            { "offset", "expected", "ExecutedInstructions", "GetCurrentInstructionsCount", "ElapsedCycles",
              "machine.ElapsedVirtualTime", "LocalTimeSource.ElapsedVirtualTime", "ClockSource.CurrentValue", "PC" };

        private readonly IMachine machine;
        private readonly string mode;
        private readonly string outPath;
        private readonly Stopwatch watch = new Stopwatch();
        private TimeSpan lap;
        private readonly StringBuilder kept = new StringBuilder();
        private readonly ulong[] match = new ulong[Fields];
        private readonly ulong[] miss = new ulong[Fields];
        private readonly StringBuilder[] firstMisses =
            { new StringBuilder(), new StringBuilder(), new StringBuilder(), new StringBuilder(), new StringBuilder(),
              new StringBuilder(), new StringBuilder(), new StringBuilder(), new StringBuilder() };
        private TranslationCPU cpu;
        private ulong blockStart;
        private ulong blockCount;
        private uint mips;
        private ulong[] prev = new ulong[Fields];
        private ulong count;
        private ulong hash = 0xCBF29CE484222325UL;
    }
}
