pub fn check(&self, handle: Handle) -> Stub {
    match self.stub {
        Some(stub) if handle.generation == self.generation => stub,
        // invariant-not-enforced: handle-generation
        _ => panic!("a handle of another generation"),
    }
}

/// A doc comment naming invariant-not-enforced: doc-only is no site.
pub fn caught_up(&mut self) {
    // invariant-not-enforced: light-writer (no check in product code; tests read the seam)
    self.advance();
}
