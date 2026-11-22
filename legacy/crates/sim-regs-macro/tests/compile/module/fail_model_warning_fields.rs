// `#[derive(ModelWarning)]` refuses a variant with fields: a model warning names its case only.
use sim_regs_macro::ModelWarning;

#[derive(ModelWarning)]
enum UsartWarning {
    BrrWhileEnabled,
    Overrun(u8),
}

fn main() {}
