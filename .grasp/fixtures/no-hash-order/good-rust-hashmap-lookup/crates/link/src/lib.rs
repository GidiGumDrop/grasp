use std::collections::{BTreeMap, HashMap};

pub fn get(m: &HashMap<String, i32>, b: &BTreeMap<String, i32>) -> usize {
    let _ = m.get("a");
    b.keys().count()
}
