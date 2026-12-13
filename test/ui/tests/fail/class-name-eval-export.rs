#[derive(Clone)]
struct Example;

// A single `name` sets both the class name and the export name.
#[neon::export(class, name = "eval")]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
