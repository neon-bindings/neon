#[derive(Clone)]
struct Example;

#[neon::export(class(name = "eval"))]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
