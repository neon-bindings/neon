// Private constructors: one with a body, whose parameters needn't implement
// `TryFromJs`, and a bodiless marker for a class Rust builds another way. With
// `deny(dead_code)`, nothing generated for either may be unused.
#![deny(dead_code)]

struct NotFromJs;

#[derive(Clone)]
struct WithBody;

#[neon::export(class)]
impl WithBody {
    #[neon(private)]
    fn new(_seed: NotFromJs) -> Self {
        WithBody
    }
}

#[derive(Clone)]
struct Marker;

#[neon::export(class)]
impl Marker {
    #[neon(private)]
    fn new();
}

#[neon::export]
fn make_with_body() -> WithBody {
    WithBody::new(NotFromJs)
}

#[neon::export]
fn make_marker() -> Marker {
    Marker
}

fn main() {}
