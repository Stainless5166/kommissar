//! The Kommissar engine: a sandboxed worker process, and the protocol that
//! the application and command line use to talk to it.
//!
//! Document content must never appear in error messages, logs or panics.

pub mod client;
pub mod protocol;
pub mod sandbox;
mod scan;
pub mod worker;
