//! Integration tests, compiled as a single binary: one module per area.
//!
//! Every test drives the real `assh` executable. None of them opens a network
//! connection; `lifecycle` substitutes a fake `ssh` on `PATH`.
#![cfg(unix)]

mod access;
mod agent;
mod cli;
mod lifecycle;
