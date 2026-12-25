//! Cross-platform core modules for Klickr on Windows.
//!
//! All audio mixing, velocity classification, virtual-key mapping, pack loading,
//! and configuration persistence live in pure Rust so `cargo test` runs on any OS.

pub mod config;
pub mod dsp;
pub mod keygroup;
pub mod pack;
pub mod velocity;
