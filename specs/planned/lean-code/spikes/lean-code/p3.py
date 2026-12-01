import sys
B='ROOT/crates/'
import pathlib
variant=sys.argv[1]
def sub(path, pairs):
    p=pathlib.Path(B+path); s=p.read_text()
    for a,b,n in pairs:
        assert s.count(a)==n,(path,s.count(a),a); s=s.replace(a,b)
    p.write_text(s)
sub('sim-engine/src/lib.rs',[("            *host = region.addr as u64;","            *host = bound::host(region.addr as u64, region.base, region.len);",1)])
p=pathlib.Path(B+'sim-engine/src/lib.rs'); s=p.read_text()
s+='''
#[expect(unsafe_code, clippy::unwrap_used, reason = "throwaway bound")]
mod bound {
    use std::sync::{Mutex, OnceLock};
    static BASE: OnceLock<u64> = OnceLock::new();
    static DONE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    pub(super) fn host(addr: u64, base: u32, len: usize) -> u64 {
        let r = *BASE.get_or_init(|| unsafe {
            libc::mmap(std::ptr::null_mut(), 1 << 32, libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0) as u64
        });
        let mut done = DONE.lock().unwrap();
        if !done.contains(&base) {
            done.push(base);
            unsafe { std::ptr::copy_nonoverlapping(addr as *const u8, (r + u64::from(base)) as *mut u8, len) };
        }
        r
    }
}
'''
p.write_text(s)
f='sim-isa-armv8m/src/translate/memory.rs'
p=pathlib.Path(B+f); s=p.read_text()
# loads: no check, rdx = reservation, address in rax
a='''            self.check(ram, width, cold);
            let host = ram.host as i8;
            asm!(self; mov rdx, QWORD [BYTE r15 + host]);
            self.read_host(width, extend);
'''
assert s.count(a)==1
s=s.replace(a,'''            let host = ram.host as i8;
            asm!(self; mov rdx, QWORD [BYTE r15 + host]);
            match (width, extend) {
                (Width::W8, Extend::Zero) => asm!(self; movzx eax, BYTE [rdx + rax]),
                (Width::W8, Extend::Sign) => asm!(self; movsx eax, BYTE [rdx + rax]),
                (Width::W16, Extend::Zero) => asm!(self; movzx eax, WORD [rdx + rax]),
                (Width::W16, Extend::Sign) => asm!(self; movsx eax, WORD [rdx + rax]),
                (Width::W32, _) => asm!(self; mov eax, DWORD [rdx + rax]),
            }
''')
a='''            self.check(ram, width, cold);
            let host = ram.host as i8;
            asm!(self; mov rax, QWORD [BYTE r15 + host]);
'''
assert s.count(a)==1
s=s.replace(a,'''            let host = ram.host as i8;
            asm!(self; mov rcx, QWORD [BYTE r15 + host]);
''')
if variant=='b':
    s=s.replace('''        self.before_access();
        self.load_value(width, extend, align);
        let data''','''        if align == Align::Natural { self.before_access(); } else { self.observed.memory = true; }
        self.load_value(width, extend, align);
        let data''')
    s=s.replace('''        self.before_access();
        let (a, d) = (addr.0, value.0);''','''        if align == Align::Natural { self.before_access(); } else { self.observed.memory = true; }
        let (a, d) = (addr.0, value.0);''')
p.write_text(s)
