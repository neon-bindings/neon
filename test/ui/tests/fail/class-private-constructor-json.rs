#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(private, json)]
    fn new() -> Self {
        Example
    }
}

fn main() {}
