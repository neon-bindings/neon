#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(ts_skip)]
    fn new() -> Self {
        Example
    }
}

fn main() {}
