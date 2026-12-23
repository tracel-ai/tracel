//! Optional adapters built on top of the core experiment primitives.
//!
//! Use `burn` (behind the `burn` feature) to log the metrics of a Burn training, record its
//! checkpoints and stop it when its experiment is cancelled.
//!
//! Use [`tracing`] to route `tracing` events into the current experiment.

#[cfg(feature = "burn")]
pub mod burn;
pub mod tracing;
