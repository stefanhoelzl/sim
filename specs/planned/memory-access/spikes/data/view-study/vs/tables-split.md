| variant | helper, address | align | entry/return | route | window | range | callback | data | code | other | sum |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
**RAM word read, CPU-only (CoreMark)**
| base | base-coremark-read.txt 0x20000100 | 0 | 2 | 2 | 3 | 0 | 0 | 4 | 0 | 5 | **16** |
| b | b-coremark-read.txt 0x20000100 | 1 | 2 | 2 | 2 | 0 | 0 | 4 | 0 | 4 | **15** |
| a | a-coremark-read.txt 0x20000100 | 1 | 2 | 2 | 2 | 0 | 0 | 4 | 0 | 4 | **15** |
**RAM word write, CPU-only (CoreMark)**
| base | base-coremark-write.txt 0x20000100 | 0 | 3 | 2 | 3 | 0 | 0 | 4 | 2 | 5 | **19** |
| b | b-coremark-write.txt 0x20000100 | 1 | 4 | 2 | 2 | 0 | 0 | 5 | 2 | 5 | **21** |
| a | a-coremark-write.txt 0x20000100 | 1 | 4 | 2 | 2 | 0 | 0 | 5 | 2 | 5 | **21** |
**RAM word read, bench machine (membench-registers)**
| base | base-membench-registers-read.txt 0x20000100 | 0 | 5 | 13 | 3 | 0 | 0 | 3 | 0 | 7 | **31** |
| b | b-membench-registers-read.txt 0x20000100 | 2 | 5 | 13 | 2 | 0 | 0 | 3 | 0 | 6 | **31** |
| a | a-membench-registers-read.txt 0x20000100 | 2 | 6 | 13 | 2 | 0 | 0 | 4 | 0 | 7 | **34** |
**RAM word write, bench machine (membench-registers)**
| base | base-membench-registers-write.txt 0x20000100 | 0 | 3 | 10 | 3 | 0 | 0 | 4 | 2 | 5 | **27** |
| b | b-membench-registers-write.txt 0x20000100 | 2 | 4 | 10 | 2 | 0 | 0 | 5 | 2 | 4 | **29** |
| a | a-membench-registers-write.txt 0x20000100 | 2 | 4 | 10 | 2 | 0 | 0 | 5 | 2 | 4 | **29** |
**Flash word read, bench machine (config)**
| base | base-membench-registers-config-read.txt 0x8000100 | 0 | 5 | 11 | 3 | 0 | 0 | 3 | 0 | 8 | **30** |
| b | b-membench-registers-config-read.txt 0x8000100 | 2 | 5 | 11 | 2 | 0 | 0 | 3 | 0 | 7 | **30** |
| a | a-membench-registers-config-read.txt 0x8000100 | 2 | 6 | 11 | 2 | 0 | 0 | 3 | 0 | 8 | **32** |
**Peripheral read with a callback: BenchFlag STATUS, pending (poll-short)**
| base | base-membench-registers-poll-short-read.txt 0x4040100c | 0 | 5 | 6 | 3 | 0 | 19 | 0 | 0 | 7 | **40** |
| b | b-membench-registers-poll-short-read.txt 0x4040100c | 2 | 5 | 8 | 2 | 0 | 19 | 0 | 0 | 4 | **40** |
| a | a-membench-registers-poll-short-read.txt 0x4040100c | 2 | 6 | 8 | 2 | 14 | 17 | 5 | 0 | 8 | **62** |
**Plain register read: BenchPort2 CFG (config)**
| base | base-membench-registers-config-read.txt 0x4040d008 | 0 | 5 | 9 | 4 | 0 | 9 | 0 | 0 | 6 | **33** |
| b | b-membench-registers-config-read.txt 0x4040d008 | 2 | 5 | 11 | 3 | 0 | 9 | 0 | 0 | 3 | **33** |
| a | a-membench-registers-config-read.txt 0x4040d008 | 2 | 6 | 11 | 2 | 11 | 1 | 5 | 0 | 7 | **45** |
**Plain register write: BenchPort CFG (config)**
| base | base-membench-registers-config-write.txt 0x40404008 | 0 | 2 | 9 | 3 | 0 | 11 | 0 | 0 | 4 | **29** |
| b | b-membench-registers-config-write.txt 0x40404008 | 2 | 2 | 10 | 2 | 0 | 11 | 0 | 0 | 2 | **29** |
| a | a-membench-registers-config-write.txt 0x40404008 | 2 | 2 | 10 | 2 | 12 | 6 | 4 | 0 | 5 | **43** |
