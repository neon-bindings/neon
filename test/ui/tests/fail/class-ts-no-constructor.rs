#[derive(Clone)]
struct Example;

#[neon::export(class, ts_no_constructor)]
impl Example {
    fn new() -> Self {
        Example
    }
}

fn main() {}
