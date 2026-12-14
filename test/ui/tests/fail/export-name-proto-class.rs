#[derive(Clone)]
struct Example;

#[neon::export(class, name = "__proto__")]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
