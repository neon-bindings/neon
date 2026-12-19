#[derive(Clone)]
struct Example;

#[neon::class]
impl Example {
    #[neon(name = "prototype")]
    const VALUE: f64 = 1.0;
}

fn main() {}
