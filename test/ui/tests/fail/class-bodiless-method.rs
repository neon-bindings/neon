#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(private)]
    fn new();

    fn later(&self);
}

fn main() {}
