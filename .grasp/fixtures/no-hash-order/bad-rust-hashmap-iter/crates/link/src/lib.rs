use std::collections::HashMap;

pub fn names(m: &HashMap<String, i32>) -> Vec<&String> {
    m.keys().collect()
}
