#[cfg(test)]
mod tests {
    #[test]
    fn checks() {
        assert_eq!(1 + 1, 2);
    }

    #[test]
    #[should_panic]
    fn fails() {
        panic!("no");
    }
}
