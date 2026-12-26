// The bench board on Renode 1.17.0: one peripheral over the bench window that holds no behavior of its own and passes
// every word access to the C model, bench_board.h, through P/Invoke into the library libbench_peripherals.so that
// tools/tool/bench_peripherals.py builds (specs/architecture/bench-competitors.md, "The hosts").
// tools/bench/sims/renode.py includes this file in each run's .resc, which Renode compiles at its start, adds the
// peripheral at the fixed base with its ten lines on the NVIC's 100 to 109, and puts the library's directory on the
// library path.
//
// The board's time is the core's executed instructions and the time it has slept, since the reset, one instruction each
// NsPerInstruction. The machine's virtual time alone gives the sleep: at an access it can lag behind the instructions
// (SleptUntilNow). At an access the count is that at the start of the access's translation block, short of the access
// by the instructions before it in its block (specs/architecture/bench-board.md, "The guest's time"). The bench clock
// advances by the constructor's cycles per instructions, 1 and 1 by default; a 0 is refused.
//
// Between accesses the board acts in an action scheduled at its next instant, at which Renode ends the core's block:
// it moves memory over the system bus and sets its lines. A hook at each WFI and WFE guards the core's sleep
// (FallsAsleep).
//
// An access the board refuses, at an empty slot or at an instant before the previous access's, is a bus error: an error
// in the log and a pause of the emulation, so the run never reaches its BKPT #0 and fails. A narrower access never
// reaches a double-word peripheral; Renode ignores it.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using Antmicro.Renode.Core;
using Antmicro.Renode.Exceptions;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Peripherals.CPU;
using Antmicro.Renode.Time;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class BenchPeripherals : IDoubleWordPeripheral, IKnownSize, INumberedGPIOOutput
    {
        public BenchPeripherals(IMachine machine, ulong cycles = 1, ulong instructions = 1)
        {
            this.machine = machine;
            board = bench_board_create();
            if(board == IntPtr.Zero)
            {
                throw new ConstructionException("bench-peripherals: no memory for the board");
            }
            if(bench_board_rate(board, cycles, instructions) != 0)
            {
                throw new ConstructionException("bench-peripherals: cycles and instructions must not be 0");
            }
            Connections = Enumerable.Range(0, Lines).ToDictionary(n => n, _ => (IGPIO)new GPIO());
            bus = Bus;
            reach = Reach;
            bench_board_connect(board, bus, reach, IntPtr.Zero);
        }

        // BENCH_BOARD_SIZE: 32 slots of 4 KB.
        public long Size => 0x20000;

        // The board's lines.
        public IReadOnlyDictionary<int, IGPIO> Connections { get; }

        // The board back at reset, in place, its time from now, at its rate. A machine's reset also takes the CPU's
        // count of executed instructions back to 0, before or after this one, with no instruction between; the virtual
        // time goes on.
        public void Reset()
        {
            bench_board_reset(board);
            origin = Now;
            slept = 0;
            guarded = false;
            generation++;
            scheduled = ulong.MaxValue;
            Update();
        }

        public uint ReadDoubleWord(long offset)
        {
            uint value;
            if(bench_board_read(board, (uint)offset, InstantOfAccess(), out value) != 0)
            {
                BusError(offset);
                return 0;
            }
            Update();
            return value;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            if(bench_board_write(board, (uint)offset, InstantOfAccess(), value) != 0)
            {
                BusError(offset);
                return;
            }
            Update();
        }

        // The machine's virtual time in ns.
        private ulong Now => machine.ElapsedVirtualTime.TimeElapsed.Ticks;

        // The instructions executed and slept since the reset.
        private ulong InstantOfAccess()
        {
            if(cpu == null)
            {
                Attach();
            }
            return cpu.ExecutedInstructions + slept;
        }

        // The CPU of the first access, which holds the bus then, and the hooks around its sleep: before a WFI and a
        // WFE, and at a wake.
        private void Attach()
        {
            machine.SystemBus.TryGetCurrentCPU(out var current);
            cpu = (TranslationCPU)current;
            cpu.AddPreOpcodeExecutionHook(0xFFFF, 0xBF30, (pc, opcode) => FallsAsleep());
            cpu.AddPreOpcodeExecutionHook(0xFFFF, 0xBF20, (pc, opcode) => FallsAsleep());
            cpu.AddHookAtWfiStateChange(asleep =>
            {
                if(!asleep)
                {
                    SleptUntilNow();
                }
            });
        }

        // The time slept is the most that the virtual time has been ahead of the executed instructions. It is so at a
        // wake, where the CPU has reported all of them. In the middle of a run it can be less: tlib_execute keeps the
        // instructions of its earlier legs to itself until it returns, up to a quantum of them.
        private void SleptUntilNow()
        {
            var time = (Now - origin) / NsPerInstruction;
            var executed = cpu.ExecutedInstructions;
            if(time > executed + slept)
            {
                slept = time - executed;
            }
        }

        // Renode's core skips from a WFI or a WFE to the next event of the clock or the quantum's end, up to 10 000
        // instructions, without a look at the interrupts, and looks at them only then. So one event right after the
        // instruction ends that first skip. The core's progress up to and with the instruction is reported in one
        // step, in which a first action finds the time that the core has reached, and the second one lies an
        // instruction later.
        private void FallsAsleep()
        {
            if(guarded)
            {
                return;
            }
            guarded = true;
            machine.ScheduleAction(OneInstruction, _ =>
            {
                guarded = false;
                var ahead = machine.ElapsedVirtualTime.TimeElapsed - machine.ClockSource.CurrentValue;
                machine.ScheduleAction(ahead + OneInstruction, unused => SleptUntilNow());
            });
        }

        // The board's lines and its next instant to the machine, after an access or an action.
        private void Update()
        {
            var now = bench_board_lines(board);
            var changed = now ^ lines;
            lines = now;
            for(var n = 0; changed != 0; n++, changed >>= 1)
            {
                if((changed & 1) != 0)
                {
                    Connections[n].Set((now >> n & 1) != 0);
                }
            }
            Schedule(bench_board_next(board));
        }

        // An action at the instant NEXT. An action can't be taken back, so the earliest one stays: where NEXT is later,
        // that one finds no line and schedules anew. The generation marks an action that an earlier one or a reset made
        // void.
        private void Schedule(ulong next)
        {
            if(next >= scheduled || next > MaximumInstant)
            {
                return;
            }
            scheduled = next;
            cpu?.SyncTime(); // ScheduleAction counts from the time reported by then
            var mine = ++generation;
            machine.ScheduleAction(TimeInterval.FromTicks(origin + next * NsPerInstruction - Now), _ =>
            {
                if(mine != generation)
                {
                    return;
                }
                scheduled = ulong.MaxValue;
                bench_board_advance(board, (Now - origin) / NsPerInstruction);
                Update(); // also where an access has brought the board past this instant already
            });
        }

        // The board's bus beside the window: SIZE bytes, 1, 2, or 4, at an address that Reach has found registered.
        private int Bus(IntPtr host, uint address, IntPtr data, uint size, int write)
        {
            if(Reach(host, address, size, write) != size)
            {
                return 1;
            }
            var bytes = new byte[size];
            if(write != 0)
            {
                Marshal.Copy(data, bytes, 0, bytes.Length);
                machine.SystemBus.WriteBytes(bytes, address);
            }
            else
            {
                machine.SystemBus.ReadBytes(address, bytes.Length, bytes, 0);
                Marshal.Copy(bytes, 0, data, bytes.Length);
            }
            return 0;
        }

        // The bytes from ADDRESS on, up to SIZE, that registered peripherals and memories hold.
        private uint Reach(IntPtr host, uint address, uint size, int write)
        {
            ulong at = address, end = at + size;
            while(at < end)
            {
                var found = machine.SystemBus.WhatIsAt(at);
                if(found == null)
                {
                    break;
                }
                at = found.RegistrationPoint.Range.EndAddress + 1;
            }
            return (uint)(Math.Min(at, end) - address);
        }

        private void BusError(long offset)
        {
            this.Log(LogLevel.Error, "bench-peripherals: a bus error at offset 0x{0:X}", offset);
            machine.PauseAndRequestEmulationPause();
        }

        [DllImport("bench_peripherals")]
        private static extern IntPtr bench_board_create();

        [DllImport("bench_peripherals")]
        private static extern void bench_board_reset(IntPtr board);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_rate(IntPtr board, ulong cycles, ulong instructions);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_read(IntPtr board, uint offset, ulong instant, out uint value);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_write(IntPtr board, uint offset, ulong instant, uint value);

        [DllImport("bench_peripherals")]
        private static extern void bench_board_connect(IntPtr board, BusFunction bus, ReachFunction reach, IntPtr host);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_advance(IntPtr board, ulong instant);

        [DllImport("bench_peripherals")]
        private static extern uint bench_board_lines(IntPtr board);

        [DllImport("bench_peripherals")]
        private static extern ulong bench_board_next(IntPtr board);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int BusFunction(IntPtr host, uint address, IntPtr data, uint size, int write);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate uint ReachFunction(IntPtr host, uint address, uint size, int write);

        private const int Lines = 10;                         // BENCH_BOARD_LINES
        private const ulong NsPerInstruction = 10;            // at the L552's default 100 MIPS
        private const ulong MaximumInstant = 1000000000000000; // 115 days: an action past it never comes

        private static readonly TimeInterval OneInstruction = TimeInterval.FromTicks(NsPerInstruction);

        private readonly IMachine machine;
        private readonly IntPtr board;
        private readonly BusFunction bus;     // the C model holds them, so the peripheral does for its life
        private readonly ReachFunction reach;
        private TranslationCPU cpu;
        private uint lines;                   // the levels set last
        private ulong origin;                 // the virtual time at the reset, in ns
        private ulong slept;                  // the instructions' time that the core has slept
        private ulong scheduled = ulong.MaxValue; // the instant of the action that counts, MaxValue without one
        private ulong generation;             // and its number
        private bool guarded;                 // the first action of a sleep's guard is outstanding
    }
}
