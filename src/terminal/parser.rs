//! The VT100 screen model shared by the client and the remote agent.

/// Scrollback lines kept by every parser.
const SCROLLBACK: usize = 2000;

pub fn new_parser(rows: u16, cols: u16) -> vt100::Parser {
    vt100::Parser::new(
        rows.max(1).try_into().unwrap(),
        cols.max(1).try_into().unwrap(),
        SCROLLBACK,
    )
}
