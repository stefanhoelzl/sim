// `#[derive(ModelWarning)]` refuses a struct: a model's warnings are the variants of a fieldless enum.
use sim_regs_macro::ModelWarning;

#[derive(ModelWarning)]
struct UsartWarning {
    text: &'static str,
}

fn main() {}
