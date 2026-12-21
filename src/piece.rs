use crate::execution_context::ExecutionContext;
use color_eyre::Result;
use enum_dispatch::enum_dispatch;
use std::fmt::Display;

pub enum Autodetect<T> {
    /// The command was recognized as this piece.
    Detected(T),
    /// The command looks related to this piece (carrying the matched command prefix, e.g. `"apt"`),
    /// so warn and fall back to `command` if no other piece matches.
    Unknown(&'static str),
    /// This piece does not apply to the command.
    NotMatched,
}

impl<T> Autodetect<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Autodetect<U> {
        match self {
            Self::Detected(piece) => Autodetect::Detected(f(piece)),
            Self::Unknown(cmd) => Autodetect::Unknown(cmd),
            Self::NotMatched => Autodetect::NotMatched,
        }
    }
}

#[enum_dispatch]
pub trait Piece: Display {
    /// Returns: (command, done, post_init_command)
    fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)>;
}

pub trait Autodetectable: Sized {
    /// Try to autodetect this piece from a shell-split CLI command.
    fn autodetect(_command: &[&str]) -> Result<Autodetect<Self>> {
        Ok(Autodetect::NotMatched)
    }
}

/// A single piece of configuration (non-bulk)
#[enum_dispatch]
pub trait NonBulkPiece: Piece {
    /// Execute a single piece.
    fn execute(&mut self, ctx: &ExecutionContext) -> Result<()>;

    /// Undo a single piece.
    fn undo(&mut self, ctx: &ExecutionContext) -> Result<()>;
}

/// A single piece of configuration (bulk)
pub trait BulkPiece: Piece {
    /// Execute multiple of these pieces in bulk.
    fn execute_bulk(pieces: Vec<&mut Self>, ctx: &ExecutionContext) -> Result<()>;

    /// Undo multiple of these pieces in bulk.
    fn undo_bulk(pieces: Vec<&mut Self>, ctx: &ExecutionContext) -> Result<()>;
}
