// A class whose `#[neon::class]` block has no `new` can't be constructed from
// JavaScript. Rust's own constructor goes in a separate `impl` block, so it
// isn't exposed, and its arguments needn't implement `TryFromJs`. With
// `deny(dead_code)`, nothing generated may be unused.
#![deny(dead_code)]

struct NotFromJs;

#[derive(Clone)]
struct WithRustConstructor;

impl WithRustConstructor {
    fn new(_seed: NotFromJs) -> Self {
        WithRustConstructor
    }
}

#[neon::export(class)]
impl WithRustConstructor {}

// No constructor function at all: Rust builds it with struct syntax.
#[derive(Clone)]
struct NoConstructor;

#[neon::export(class)]
impl NoConstructor {}

#[neon::export]
fn make_with_rust_constructor() -> WithRustConstructor {
    WithRustConstructor::new(NotFromJs)
}

#[neon::export]
fn make_no_constructor() -> NoConstructor {
    NoConstructor
}

fn main() {}
