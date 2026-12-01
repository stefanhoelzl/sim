//! `forwards <entry>`: reads lackey's `--trace-mem=yes` from stdin and counts the failed store forwardings between
//! the instruction at host address `entry` (hex) and the return from that function.
//!
//! A load fails if the youngest store to any of its bytes doesn't hold all of them. Prints `window <instructions>
//! <loads> <stores> <lines of the whole trace>` and one line per load address, kind, and age:
//! `fail <pc> <kind> <age in stores, bucket> <age in instructions, bucket> <count>`. Kind 0 is a failed forwarding;
//! kind 1 is a load held by one store but smaller and unaligned (Agner Fog 24.17 gives it the same penalty), counted
//! apart. A bucket is the index of the first limit that the age doesn't exceed.
use std::collections::HashMap;
use std::io::Read;

const STORES: [u64; 10] = [2, 4, 8, 16, 32, 48, 64, 128, 256, u64::MAX];
const INSTRS: [u64; 10] = [8, 16, 32, 64, 128, 224, 320, 512, 1024, u64::MAX];

fn bucket(limits: &[u64; 10], age: u64) -> u8 {
    limits.iter().position(|&l| age <= l).unwrap() as u8
}

/// The last store to each byte: (its number, the instruction's number, its size); 0 is none.
#[derive(Clone, Copy, Default, PartialEq)]
struct Last {
    store: u64,
    instr: u64,
    size: u64,
}

#[derive(Default)]
struct Memory {
    pages: HashMap<u64, usize>,
    data: Vec<Box<[Last; 4096]>>,
    cached: Option<(u64, usize)>,
}

impl Memory {
    fn at(&mut self, addr: u64) -> &mut Last {
        let page = addr >> 12;
        let k = match self.cached {
            Some((p, k)) if p == page => k,
            _ => {
                let n = self.data.len();
                let k = *self.pages.entry(page).or_insert(n);
                if k == n {
                    self.data.push(Box::new([Last::default(); 4096]));
                }
                self.cached = Some((page, k));
                k
            }
        };
        &mut self.data[k][(addr & 4095) as usize]
    }
}

struct State {
    entry: u64,
    /// The instruction after the call of the window, while in it.
    back: Option<u64>,
    done: bool,
    previous_end: u64,
    pc: u64,
    instrs: u64,
    loads: u64,
    stores: u64,
    memory: Memory,
    fails: HashMap<(u64, u8, u8, u8), u64>,
}

impl State {
    fn instruction(&mut self, pc: u64, size: u64) {
        if let Some(back) = self.back {
            if pc == back {
                self.back = None;
                self.done = true;
                return;
            }
            self.instrs += 1;
        } else if pc == self.entry {
            assert!(!self.done, "the window ran twice");
            self.back = Some(self.previous_end);
            self.instrs = 1;
        }
        self.pc = pc;
        self.previous_end = pc + size;
    }

    fn load(&mut self, addr: u64, size: u64) {
        if self.back.is_none() {
            return;
        }
        self.loads += 1;
        let first = *self.memory.at(addr);
        let (mut youngest, mut same) = (first, true);
        for a in addr + 1..addr + size {
            let last = *self.memory.at(a);
            same &= last.store == first.store;
            if last.store > youngest.store {
                youngest = last;
            }
        }
        if youngest.store == 0 {
            return;
        }
        let kind = match same {
            false => 0,
            true if size < first.size && addr % size != 0 => 1,
            true => return,
        };
        let s = bucket(&STORES, self.stores + 1 - youngest.store);
        let i = bucket(&INSTRS, self.instrs - youngest.instr);
        *self.fails.entry((self.pc, kind, s, i)).or_default() += 1;
    }

    fn store(&mut self, addr: u64, size: u64) {
        if self.back.is_none() {
            return;
        }
        self.stores += 1;
        let last = Last {
            store: self.stores,
            instr: self.instrs,
            size,
        };
        for a in addr..addr + size {
            *self.memory.at(a) = last;
        }
    }

    /// One line, without its newline.
    fn line(&mut self, l: &[u8]) {
        if l.len() < 5 || l[0] == b'=' || l[2] != b' ' {
            return;
        }
        let (mut addr, mut k) = (0u64, 3);
        while l[k] != b',' {
            addr = addr << 4 | u64::from((l[k] as char).to_digit(16).expect("a hex digit"));
            k += 1;
        }
        let size = l[k + 1..]
            .iter()
            .fold(0, |n, &d| n * 10 + u64::from(d - b'0'));
        match &l[..2] {
            b"I " => self.instruction(addr, size),
            b" L" => self.load(addr, size),
            b" S" => self.store(addr, size),
            b" M" => {
                self.load(addr, size);
                self.store(addr, size);
            }
            _ => {}
        }
    }
}

fn main() {
    let entry = std::env::args().nth(1).expect("usage: forwards <entry>");
    let mut st = State {
        entry: u64::from_str_radix(&entry, 16).expect("entry: hex"),
        back: None,
        done: false,
        previous_end: 0,
        pc: 0,
        instrs: 0,
        loads: 0,
        stores: 0,
        memory: Memory::default(),
        fails: HashMap::new(),
    };
    let mut buf = vec![0u8; 1 << 20];
    let (mut held, mut lines) = (0, 0u64);
    let mut stdin = std::io::stdin().lock();
    loop {
        let n = stdin.read(&mut buf[held..]).expect("read");
        if n == 0 {
            break;
        }
        let end = held + n;
        let mut start = 0;
        while let Some(len) = buf[start..end].iter().position(|&b| b == b'\n') {
            st.line(&buf[start..start + len]);
            lines += 1;
            start += len + 1;
        }
        buf.copy_within(start..end, 0);
        held = end - start;
        if n < 1 << 15 {
            // The writer writes line by line: a pause lets the pipe fill, so that not every line wakes this process.
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert!(st.done, "the window didn't run to its end");
    println!("window {} {} {} {lines}", st.instrs, st.loads, st.stores);
    let mut fails: Vec<_> = st.fails.into_iter().collect();
    fails.sort_unstable();
    for ((pc, kind, s, i), n) in fails {
        println!("fail {pc:x} {kind} {s} {i} {n}");
    }
}
