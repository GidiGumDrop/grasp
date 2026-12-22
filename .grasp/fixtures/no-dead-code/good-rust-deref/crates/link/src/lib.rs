use std::ops::{Deref, DerefMut};

struct Outer(Vec<u8>);

impl Deref for Outer {
    type Target = Vec<u8>;

    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl DerefMut for Outer {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

fn main() {
    let mut o = Outer(vec![]);
    o.push(1);
}
