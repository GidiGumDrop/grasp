pub fn sourced(path: &str) -> Vec<u8> { std::fs::read(path).unwrap_or_default() }
