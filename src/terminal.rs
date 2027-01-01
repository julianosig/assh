//! The local side of an attached session: PTY and TTY I/O, the transparent
//! terminal stream and the chrome assh draws around it.
pub mod async_io;
pub mod browse;
pub mod direct;
pub mod footer;
pub mod gate;
pub mod gauges;
pub mod idle;
pub mod parser;
pub mod progress;
pub mod scroll;
pub mod session;
pub mod shortcuts;
pub mod status;
pub mod stream;
