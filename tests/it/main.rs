//! Integration tests, compiled as a single binary: one module per area.
//!
//! Every test drives the real `assh` executable. None of them reaches another
//! machine: `lifecycle` substitutes a fake `ssh` on `PATH`, and `backup` talks
//! to a listener on the loopback interface inside the test process.
#![cfg(unix)]

mod access;
mod agent;
mod backup;
mod cli;
mod lifecycle;
