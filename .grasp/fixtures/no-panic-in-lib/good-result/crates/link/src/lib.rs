pub fn f(ok: bool) -> Result<i32, &'static str> { if ok { Ok(1) } else { Err("no") } }
