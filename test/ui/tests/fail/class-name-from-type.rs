#[allow(non_camel_case_types)]
#[derive(Clone)]
struct arguments;

#[neon::class]
impl arguments {
    fn new() -> Self {
        arguments
    }
}

fn main() {}
