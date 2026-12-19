// A class can be *exported* as `eval`: only its class name is a strict-mode
// binding, and here that's `Example`. (The export name is just a property key.)
#[derive(Clone)]
struct Example;

#[neon::export(class(name = "Example"), name = "eval")]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
