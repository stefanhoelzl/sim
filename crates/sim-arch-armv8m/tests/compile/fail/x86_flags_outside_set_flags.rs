// `x86!` writes an instruction that leaves the host flags alone anywhere it can assemble, but one that may change them
// (`add`, `cmp`, a prefixed `lock xadd`, any mnemonic it doesn't list as flag-keeping) only into the scope of a flag
// setter: here the receiver is no such scope.
use sim::__private::{Assemble, Assembler};
use sim::desc::x86;

struct Plain(Assembler);

impl Assemble for Plain {
    fn assembler(&mut self) -> &mut Assembler {
        &mut self.0
    }
}

fn main() {
    let mut plain = Plain(Assembler::new(0));
    x86!(&mut plain; mov eax, 1; lea ecx, [rax + 1]; cmove eax, ecx; jrcxz >done; done:);
    x86!(&mut plain; add eax, 1);
    x86!(&mut plain; cmp eax, ecx);
    x86!(&mut plain; lock xadd DWORD [rax], ecx);
    x86!(&mut plain; ucomiss xmm0, xmm1);
}
