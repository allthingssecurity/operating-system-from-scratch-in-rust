//! The trace switch: build with `DUNLIN_TRACE=sys` (a list, split by
//! commas) and dunlin prints a `[trace sys] ...` line per system call.
//! The list is read when dunlin is compiled, so an empty switch costs
//! nothing at run time.

/// Is `area` in the DUNLIN_TRACE list this kernel was built with?
pub fn on(area: &str) -> bool {
    match option_env!("DUNLIN_TRACE") {
        Some(list) => list.split(',').any(|a| a == area),
        None => false,
    }
}
