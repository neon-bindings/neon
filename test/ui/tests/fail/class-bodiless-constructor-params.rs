#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(private)]
    fn new(seed: u32);
}

fn main() {}
