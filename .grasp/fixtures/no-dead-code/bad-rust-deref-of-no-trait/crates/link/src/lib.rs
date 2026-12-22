struct Outer(Vec<u8>);

impl Outer {
    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

fn main() {
    let _ = Outer(vec![]);
}
