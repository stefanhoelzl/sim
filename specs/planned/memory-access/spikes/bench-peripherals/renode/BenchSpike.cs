// Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never built by ./x: the bench FIFO and
// one bench port of ../model/bench_model.h as a Renode 1.17.0 peripheral, compiled by Renode at run time
// (`include @BenchSpike.cs` in the .resc). One peripheral of 0x2000 bytes: the FIFO block, then the port block. A
// plain IDoubleWordPeripheral with a switch, not the register framework, as the C models of QEMU and Unicorn.
using System;
using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals.Bus;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public class BenchSpike : IDoubleWordPeripheral, IKnownSize
    {
        public BenchSpike(IMachine machine)
        {
        }

        public long Size => 0x2000;

        public void Reset()
        {
            fifoCtrl = fifoPeriod = fifoNext = portOut = 0;
            Array.Clear(portCfg, 0, portCfg.Length);
        }

        public uint ReadDoubleWord(long offset)
        {
            var block = (int)(offset >> 12);
            var word = (int)(offset & 0xFFC);
            count[block, word / 4, 0]++;
            if(block == Fifo)
            {
                switch(word)
                {
                    case 0x00: return fifoCtrl;
                    case 0x04: return fifoPeriod;
                    case 0x08: return (fifoCtrl & Ready) != 0 ? fifoNext++ : 0u;
                    case 0x0C: return (fifoCtrl & Ready) != 0 ? 1u : 0u;
                    default: return 0;
                }
            }
            if(word == 0x00)
            {
                return portOut;
            }
            return word >= 0x08 && word <= 0x1C ? portCfg[(word - 0x08) / 4] : 0u;
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            var block = (int)(offset >> 12);
            var word = (int)(offset & 0xFFC);
            if(block == Fifo && word == Report)
            {
                PrintCounts();
                return;
            }
            count[block, word / 4, 1]++;
            if(block == Fifo)
            {
                if(word == 0x00)
                {
                    fifoCtrl = value & 0x1F;
                }
                else if(word == 0x04)
                {
                    fifoPeriod = value;
                }
                return;
            }
            if(word == 0x00)
            {
                portOut = value & 0xFFFF;
            }
            else if(word == 0x04)
            {
                portOut = (portOut | (value & 0xFFFF)) & ~(value >> 16);
            }
            else if(word >= 0x08 && word <= 0x1C)
            {
                portCfg[(word - 0x08) / 4] = value;
            }
        }

        // "count BLOCK OFFSET r|w N" per count that is not zero, on the standard output, as the C model prints them.
        private void PrintCounts()
        {
            var names = new[] { "fifo", "port" };
            for(var b = 0; b < 2; b++)
            {
                for(var w = 0; w < 0x400; w++)
                {
                    for(var d = 0; d < 2; d++)
                    {
                        if(count[b, w, d] != 0)
                        {
                            Console.WriteLine($"count {names[b]} 0x{w * 4:x2} {(d == 1 ? 'w' : 'r')} {count[b, w, d]}");
                        }
                    }
                }
            }
            Console.Out.Flush();
        }

        private uint fifoCtrl, fifoPeriod, fifoNext, portOut;
        private readonly uint[] portCfg = new uint[6];
        private readonly ulong[,,] count = new ulong[2, 0x400, 2];

        private const int Fifo = 0;
        private const int Report = 0xFFC;
        private const uint Ready = 1u << 4;
    }
}
