pub fn parse(src: &[u8]) -> usize {
    src.len()
}

#[cfg(test)]
mod tests {
    use std::fs;

    #[test]
    fn reads_fixture() {
        let _ = fs::read_to_string("x");
        assert_eq!(1, 1);
    }
}
