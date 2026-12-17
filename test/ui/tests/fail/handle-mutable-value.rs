// The scope brand lives on Handle. Mutable access to an unbranded slot would
// let safe code change the local a previously issued handle denotes.
use neon::prelude::*;

fn value_slot<'a, 'cx, V: Value>(handle: &'a mut Handle<'cx, V>) -> &'a mut V {
    &mut **handle
}

fn main() {}
