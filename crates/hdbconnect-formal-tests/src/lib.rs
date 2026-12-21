//! Differential tests of the `hdbconnect-arrow` kernels against the Lean oracle (#411).
//!
//! The Lean model in `formal/` is the specification-checked mirror of the Rust kernels.
//! This crate drives both with the same edge-biased inputs and requires identical
//! outcomes:
//!
//! - [`wire`] defines the JSON Lines protocol of the oracle executable;
//! - [`rust_side`] evaluates a request with the Rust kernels and builders;
//! - [`oracle`] runs the oracle executable and evaluates a request with it;
//! - [`strategy`] holds the input strategies and their edge sets;
//! - [`upstream_wire_decimal`] ports the driver encoding of a floating `DECIMAL`;
//! - [`upstream_render`] ports the `hdbconnect` text rendering to produce realistic temporal
//!   inputs.
//!
//! The comparison tests are `#[ignore]`d in `tests/oracle_diff.rs` and run through
//! `mise run formal:diff`, which builds the oracle and sets `FORMAL_ORACLE`.

pub mod oracle;
pub mod rust_side;
pub mod strategy;
pub mod upstream_render;
pub mod upstream_wire_decimal;
pub mod wire;
