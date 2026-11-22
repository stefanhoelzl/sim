//! Calls the re-exported alias of crate r by its absolute path.
pub fn absolute() {
    ::r::p!("from q");
}
