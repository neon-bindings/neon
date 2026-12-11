#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    fn new() -> Self {
        Example
    }

    #[neon(private)]
    fn secret(&self) -> f64 {
        1.0
    }
}

fn main() {}
