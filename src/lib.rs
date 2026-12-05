//! assh is an SSH workspace: a TUI dashboard, resumable remote terminals,
//! file transfer and supervised tunnels. The same binary is the local client
//! and the per-user remote agent.
//!
//! The library exists so the binary stays a thin entry point and the modules
//! can be exercised by tests; it exposes no stable API.

mod access;
mod agent;
mod backup;
mod cli;
mod config;
mod hints;
mod i18n;
mod metrics;
mod platform;
mod remote;
mod state;
mod terminal;
mod tunnel;
mod ui;
mod vault;

pub use cli::run;

/// Support for this crate's integration tests; not an interface.
#[doc(hidden)]
pub use state::peek_sessions;
