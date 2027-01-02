//! Steps on an install: `steps.rs` runs them and has what comes of each, `cases.rs` has the steps themselves. Failures in
//! the middle of one are in `faults.rs`.

mod cases;
pub mod ends;
mod faults;
mod steps;
