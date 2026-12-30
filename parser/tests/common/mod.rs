//! Code shared by the parser test suites (`corpus` and `fixtures`).
//!
//! Each test binary includes this module with `#[path]`, and doesn't necessarily use all of it.
#![allow(dead_code)]

pub mod inline;
pub mod parsers;
