use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::logging::CommandExt as _;
use crate::piece::{Autodetect, Autodetectable, BulkPiece, Piece};
use color_eyre::Result;
use color_eyre::eyre::eyre;
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};
use std::process;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct DebGet {
    /// The package to install
    package: String,
}

impl Piece for DebGet {
    fn seed(&self, _ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        Ok((self.to_string(), true, None))
    }
}

impl Autodetectable for DebGet {
    fn autodetect(command: &[&str]) -> Result<Autodetect<Self>> {
        match command {
            &["deb-get", "install", package] => Ok(Autodetect::Detected(Self {
                package: package.to_string(),
            })),
            ["deb-get", ..] => Ok(Autodetect::Unknown("deb-get")),
            _ => Ok(Autodetect::NotMatched),
        }
    }
}

impl BulkPiece for DebGet {
    fn execute_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        Self::deb_get_command(&["install"], pieces)
    }

    fn undo_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        Self::deb_get_command(&["remove", "--remove-repo"], pieces)
    }
}

impl DebGet {
    fn deb_get_command(command: &[&str], pieces: Vec<&mut Self>) -> Result<()> {
        process::Command::new("deb-get")
            .args(command)
            .args(pieces.iter().map(|p| &p.package))
            .status_checked()?;
        Ok(())
    }

    pub fn from_cli(args: &add::Args) -> Result<Self> {
        if args.value.len() != 1 {
            return Err(eyre!(
                "Expected a singular value (package name) for 'deb-get' piece, got '{:?}'.",
                args.value
            ));
        }
        let package = args.value[0].clone();
        Ok(Self { package })
    }
}

impl Display for DebGet {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            shell_words::join(["deb-get", "install", &self.package])
        )
    }
}
