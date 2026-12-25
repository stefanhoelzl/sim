// The bench peripherals of membench-registers and sigbench's bench blocks on Renode 1.17.0: one peripheral over
// the window of 32 slots of 4 KB that holds no behavior of its own and passes every word access to the C models,
// bench_peripherals.c below SigBase and sig_peripherals.c from it, through P/Invoke into the library libbench_peripherals.so that
// tools/tool/bench_peripherals.py builds (specs/architecture/bench-board.md, "The competitors").
// tools/bench/sims/renode.py includes this file in each run's .resc, which Renode compiles at its start, adds the
// peripheral at the fixed base, and puts the library's directory on the library path.
//
// An access's instant is the CPU's executed instructions since the reset: at Renode's default block size the count at
// the start of the access's translation block, short of the access by the instructions before it in its block
// (specs/architecture/bench-board.md, "The guest's time"). The bench clock of both models advances by the
// constructor's sigCycles per sigInstructions, 1 and 1 by default; a 0 is refused.
//
// An access either model refuses, at an empty slot or at an instant before the previous access's to it, is a bus error:
// an error in the log and a pause of the emulation, so the run never reaches its BKPT #0 and fails. A narrower access never reaches a double-word peripheral; Renode ignores it.
using System;
using System.Runtime.InteropServices;
using Antmicro.Renode.Core;
using Antmicro.Renode.Exceptions;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Peripherals.CPU;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class BenchPeripherals : IDoubleWordPeripheral, IKnownSize
    {
        public BenchPeripherals(IMachine machine, ulong sigCycles = 1, ulong sigInstructions = 1)
        {
            this.machine = machine;
            model = bp_create();
            sigModel = sp_create();
            if(model == IntPtr.Zero || sigModel == IntPtr.Zero)
            {
                throw new ConstructionException("bench-peripherals: no memory for the models");
            }
            if(sp_rate(sigModel, sigCycles, sigInstructions) != 0)
            {
                throw new ConstructionException("bench-peripherals: sigCycles and sigInstructions must not be 0");
            }
        }

        // 32 slots of 4 KB from 0x4040_0000: membench's peripherals in slots 0 to 4, sigbench's in slots 5 to 10
        public long Size => 0x20000;

        // The models back at reset, in place, their time from now, at their rate.
        public void Reset()
        {
            bp_reset(model);
            sp_reset(sigModel);
            origin = cpu?.ExecutedInstructions ?? 0;
        }

        public uint ReadDoubleWord(long offset)
        {
            uint value;
            var refused = offset >= SigBase ? sp_read(sigModel, (uint)(offset - SigBase), Instant(), out value)
                : bp_read(model, (uint)offset, sp_cycle(sigModel, Instant()), out value);
            if(refused != 0)
            {
                BusError(offset);
                return 0;
            }
            return value;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            var refused = offset >= SigBase ? sp_write(sigModel, (uint)(offset - SigBase), Instant(), value)
                : bp_write(model, (uint)offset, sp_cycle(sigModel, Instant()), value);
            if(refused != 0)
            {
                BusError(offset);
            }
        }

        // The executed instructions since the reset: the CPU of the first access, which holds the bus then.
        private ulong Instant()
        {
            if(cpu == null)
            {
                machine.SystemBus.TryGetCurrentCPU(out var current);
                cpu = (TranslationCPU)current;
            }
            return cpu.ExecutedInstructions - origin;
        }

        private void BusError(long offset)
        {
            this.Log(LogLevel.Error, "bench-peripherals: a bus error at offset 0x{0:X}", offset);
            machine.PauseAndRequestEmulationPause();
        }

        [DllImport("bench_peripherals")]
        private static extern IntPtr bp_create();

        [DllImport("bench_peripherals")]
        private static extern void bp_reset(IntPtr bp);

        [DllImport("bench_peripherals")]
        private static extern int bp_read(IntPtr bp, uint offset, ulong cycle, out uint value);

        [DllImport("bench_peripherals")]
        private static extern int bp_write(IntPtr bp, uint offset, ulong cycle, uint value);

        [DllImport("bench_peripherals")]
        private static extern IntPtr sp_create();

        [DllImport("bench_peripherals")]
        private static extern void sp_reset(IntPtr sp);

        [DllImport("bench_peripherals")]
        private static extern int sp_rate(IntPtr sp, ulong cycles, ulong instructions);

        [DllImport("bench_peripherals")]
        private static extern ulong sp_cycle(IntPtr sp, ulong instant);

        [DllImport("bench_peripherals")]
        private static extern int sp_read(IntPtr sp, uint offset, ulong instant, out uint value);

        [DllImport("bench_peripherals")]
        private static extern int sp_write(IntPtr sp, uint offset, ulong instant, uint value);

        private const long SigBase = 0x5000;

        private readonly IMachine machine;
        private readonly IntPtr model;
        private readonly IntPtr sigModel;
        private TranslationCPU cpu;
        private ulong origin;
    }
}
