//! One of each kind of export, so each macro's TypeScript metadata is checked
//! against a `neon` built without the `typescript` feature.

#[neon::export]
fn echo(value: f64) -> f64 {
    value
}

#[neon::export]
const ANSWER: u32 = 42;

#[derive(Clone)]
pub struct Point;

#[neon::export(class)]
impl Point {
    pub fn new() -> Self {
        Point
    }

    pub fn x(&self) -> f64 {
        1.0
    }
}
