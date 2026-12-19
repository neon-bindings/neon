#[derive(Clone)]
struct Example;

#[neon::export(class(name = "Foo²"))]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
