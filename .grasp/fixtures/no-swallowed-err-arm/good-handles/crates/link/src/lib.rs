pub fn f(r: Result<i32, &str>) -> i32 { match r { Ok(v) => v, Err(_) => 0 } }
