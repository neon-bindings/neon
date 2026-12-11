#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(private)]
    fn new() -> Self {
        Example
    }
}

fn main() {}
