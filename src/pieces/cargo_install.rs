use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::logging::CommandExt;
use crate::piece::{Autodetect, Autodetectable, BulkPiece, Piece};
use crate::pieces::without_flags;
use crate::utils::which;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use serde::{Deserialize, Serialize};
use shell_words::quote;
use std::fmt::{Display, Formatter};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct CargoInstall {
    /// The crate to install
    crate_: String,
}

impl Piece for CargoInstall {
    fn seed(&self, _ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        Ok((
            format!(
                "if command -v cargo-binstall >/dev/null 2>&1; then \
                        cargo binstall -y {}; \
                    else \
                        cargo install -y {}; \
                    fi",
                quote(&self.crate_),
                quote(&self.crate_)
            ),
            true,
            None,
        ))
    }
}

impl Autodetectable for CargoInstall {
    fn autodetect(command: &[&str]) -> Result<Autodetect<Self>> {
        if let &["cargo", "install" | "binstall", crate_] =
            without_flags(command, &["-y", "--no-confirm"]).as_slice()
            && !crate_.starts_with('-')
        {
            return Ok(Autodetect::Detected(Self {
                crate_: crate_.to_string(),
            }));
        }
        match command {
            ["cargo", "install", ..] => Ok(Autodetect::Unknown("cargo install")),
            ["cargo", "binstall", ..] => Ok(Autodetect::Unknown("cargo binstall")),
            _ => Ok(Autodetect::NotMatched),
        }
    }
}

impl BulkPiece for CargoInstall {
    fn execute_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        let mut cmd = Command::new("cargo");
        if which("cargo-binstall")?.is_some() {
            cmd.arg("binstall");
        } else {
            cmd.arg("install");
        }
        cmd.arg("-y");
        cmd.args(pieces.iter().map(|p| &p.crate_));
        cmd.status_checked()?;
        Ok(())
    }

    fn undo_bulk(pieces: Vec<&mut Self>, _ctx: &ExecutionContext) -> Result<()> {
        Command::new("cargo")
            .arg("uninstall")
            .args(pieces.iter().map(|p| &p.crate_))
            .status_checked()?;
        Ok(())
    }
}

impl CargoInstall {
    pub fn from_cli(args: &add::Args) -> Result<Self> {
        if args.value.len() != 1 {
            return Err(eyre!(
                "Expected a singular value (crate name) for 'cargo-install' piece, got '{:?}'.",
                args.value
            ));
        }
        let crate_ = args.value[0].clone();
        Ok(Self { crate_ })
    }
}

impl Display for CargoInstall {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            shell_words::join(["cargo", "install", &self.crate_])
        )
    }
}
