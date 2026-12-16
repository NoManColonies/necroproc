//! The bench target (125): the two output routes measured — CPU per
//! byte and where. The measuring tests are `#[ignore]`d — the battery
//! never pays for them:
//!
//! ```sh
//! just cargo test --release --test bench -- --ignored --nocapture
//! ```
//!
//! The release build is the point (the product's own codegen — a debug
//! build would lie about every crate in the path) and it is slow (fat
//! LTO): the target belongs to no gate.

#[path = "../common/mod.rs"]
mod common;

mod streams;
