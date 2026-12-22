pub fn f(r: Result<i32, &str>) {
    match r {
        Ok(_) => {}
        Err(_) => {
            // Nobody hears about it: a comment is not handling.
        }
    }
}
