//! Seal of the public traits.
//!
//! External code can use a sealed trait but cannot implement it, so methods can be added to it
//! without breaking downstream crates.

/// Module that external crates cannot reach, because `traits::sealed` is private.
pub mod private {
    /// Marker trait that seals the public traits.
    ///
    /// Implementations are only provided within this crate.
    pub trait Sealed {}
}
