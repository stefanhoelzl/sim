// `x86!` writes the instructions that change the host flags but no Arm flag (`lzcnt`, `div`, `idiv`, `test` and
// `jz` for CBZ, `ror` by `cl`) only into a scope that may change the host flags: the flag-clobbering scope
// (`clobbers_flags`) or a flag setter's. Here the receiver is neither.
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
    x86!(&mut plain; lzcnt eax, ecx);
    x86!(&mut plain; div ecx);
    x86!(&mut plain; idiv ecx);
    x86!(&mut plain; test eax, eax; jz >done; done:);
    x86!(&mut plain; ror eax, cl);
}
