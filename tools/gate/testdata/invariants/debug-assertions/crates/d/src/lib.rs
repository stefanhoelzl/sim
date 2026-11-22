#[cfg(debug_assertions)]
fn checked() {}

pub fn run() {
    if cfg!(debug_assertions) {
        checked();
    }
}

#[cfg_attr(debug_assertions, derive(Debug))]
pub struct S;

#[cfg(any(test, debug_assertions))]
fn either() {}

#[cfg(test)]
mod tests {
    #[cfg(debug_assertions)]
    fn in_test() {}

    #[test]
    fn t() {
        assert!(cfg!(debug_assertions) || true);
    }
}
