// The bench peripherals of membench-registers on Renode 1.17.0: one peripheral over their whole window that holds no
// behavior of its own and passes every word access to the C model, bench_peripherals.c, through P/Invoke into the
// library libbench_peripherals.so that tools/tool/bench_peripherals.py builds
// (specs/planned/memory-access/bench-peripherals-competitors.md).
// tools/bench/sims/renode.py includes this file in each run's .resc, which Renode compiles at its start, adds the
// peripheral at the fixed base, and puts the library's directory on the library path.
//
// An offset the model refuses, outside the five blocks, is a bus error: an error in the log and a pause of the
// emulation, so the run never reaches its BKPT #0 and fails. A narrower access never reaches a double-word
// peripheral; Renode ignores it.
using System;
using System.Runtime.InteropServices;
using Antmicro.Renode.Core;
using Antmicro.Renode.Exceptions;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class BenchPeripherals : IDoubleWordPeripheral, IKnownSize
    {
        public BenchPeripherals(IMachine machine)
        {
            this.machine = machine;
            model = bp_create();
            if(model == IntPtr.Zero)
            {
                throw new ConstructionException("bench-peripherals: no memory for the model");
            }
        }

        public long Size => 0xE000;

        // The model back at reset, in place.
        public void Reset()
        {
            bp_reset(model);
        }

        public uint ReadDoubleWord(long offset)
        {
            if(bp_read(model, (uint)offset, out var value) != 0)
            {
                BusError(offset);
                return 0;
            }
            return value;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            if(bp_write(model, (uint)offset, value) != 0)
            {
                BusError(offset);
            }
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
        private static extern int bp_read(IntPtr bp, uint offset, out uint value);

        [DllImport("bench_peripherals")]
        private static extern int bp_write(IntPtr bp, uint offset, uint value);

        private readonly IMachine machine;
        private readonly IntPtr model;
    }
}
