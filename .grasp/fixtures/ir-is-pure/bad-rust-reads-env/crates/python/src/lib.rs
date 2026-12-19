pub fn mode() -> String {
    std::env::var("MODE").unwrap()
}
