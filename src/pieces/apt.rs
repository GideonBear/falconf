use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::logging::CommandExt as _;
use crate::piece::{Autodetect, Autodetectable, BulkPiece, Piece};
use crate::pieces::without_flags;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};
use std::process;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Apt {
    /// The package to install
    package: String,
}

impl Piece for Apt {
    fn seed(&self, _ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        Ok((self.to_string(), true, None))
    }
}

impl Autodetectable for Apt {
    fn autodetect(command: &[&str]) -> Result<Autodetect<Self>> {
        if let &["apt", "install", package] = without_flags(command, &["-y", "--yes"]).as_slice()
            && !package.starts_with('-')
        {
            return Ok(Autodetect::Detected(Self {
                package: package.to_string(),
            }));
        }
        if matches!(command, ["apt", ..]) {
            return Ok(Autodetect::Unknown("apt"));
        }
        Ok(Autodetect::NotMatched)
    }
}

impl BulkPiece for Apt {
    fn execute_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        Self::apt_command(&["install"], pieces)
    }

    fn undo_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        Self::apt_command(&["remove", "--autoremove"], pieces)
    }
}

impl Apt {
    fn apt_command(command: &[&str], pieces: Vec<&mut Self>) -> Result<()> {
        process::Command::new("apt")
            .args(command)
            .args(pieces.iter().map(|p| &p.package))
            .status_checked()?;
        Ok(())
    }

    pub fn from_cli(args: &add::Args) -> Result<Self> {
        if args.value.len() != 1 {
            return Err(eyre!(
                "Expected a singular value (package name) for 'apt' piece, got '{:?}'.",
                args.value
            ));
        }
        let package = args.value[0].clone();
        Ok(Self { package })
    }
}

impl Display for Apt {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            shell_words::join(["apt", "install", &self.package])
        )
    }
}
