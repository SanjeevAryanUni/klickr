//! Cross-platform core modules for Klickr on Windows (and shared with `KlickrLinux`).
//!
//! All audio mixing, telemetry tracking, velocity classification, virtual-key mapping,
//! Schema v2 pack loading/import, and configuration persistence live in pure Rust so
//! `cargo test` runs on any OS.

pub mod config;
pub mod demo;
pub mod dsp;
pub mod keygroup;
pub mod pack;
pub mod velocity;
