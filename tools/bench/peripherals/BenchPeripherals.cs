// The bench board on Renode 1.17.0: one peripheral over the bench window that holds no behavior of its own and passes
// every word access to the C model, bench_board.h, through P/Invoke into the library libbench_peripherals.so that
// tools/tool/bench_peripherals.py builds (specs/architecture/bench-board.md, "The hosts").
// tools/bench/sims/renode.py includes this file in each run's .resc, which Renode compiles at its start, adds the
// peripheral at the fixed base, and puts the library's directory on the library path.
//
// An access's instant is the CPU's executed instructions since the reset: at Renode's default block size the count at
// the start of the access's translation block, short of the access by the instructions before it in its block
// (specs/architecture/bench-board.md, "The guest's time"). The bench clock advances by the constructor's cycles per
// instructions, 1 and 1 by default; a 0 is refused.
//
// An access the board refuses, at an empty slot or at an instant before the previous access's, is a bus error: an error
// in the log and a pause of the emulation, so the run never reaches its BKPT #0 and fails. A narrower access never
// reaches a double-word peripheral; Renode ignores it.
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
        }

        // BENCH_BOARD_SIZE: 32 slots of 4 KB.
        public long Size => 0x20000;

        // The board back at reset, in place, its time from now, at its rate.
        public void Reset()
        {
            bench_board_reset(board);
            origin = cpu?.ExecutedInstructions ?? 0;
        }

        public uint ReadDoubleWord(long offset)
        {
            uint value;
            if(bench_board_read(board, (uint)offset, Instant(), out value) != 0)
            {
                BusError(offset);
                return 0;
            }
            return value;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            if(bench_board_write(board, (uint)offset, Instant(), value) != 0)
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
        private static extern IntPtr bench_board_create();

        [DllImport("bench_peripherals")]
        private static extern void bench_board_reset(IntPtr board);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_rate(IntPtr board, ulong cycles, ulong instructions);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_read(IntPtr board, uint offset, ulong instant, out uint value);

        [DllImport("bench_peripherals")]
        private static extern int bench_board_write(IntPtr board, uint offset, ulong instant, uint value);

        private readonly IMachine machine;
        private readonly IntPtr board;
        private TranslationCPU cpu;
        private ulong origin;
    }
}
