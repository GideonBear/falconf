use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::logging::CommandExt as _;
use crate::piece::{Autodetect, Autodetectable, NonBulkPiece, Piece};
use color_eyre::Result;
use color_eyre::eyre::eyre;
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct UvTool {
    /// The package to install the tool from, also used as the tool name when uninstalling
    package: String,
    /// Extra arguments for `uv tool install`, for example `--from` or `--with`
    args: Vec<String>,
}

impl Piece for UvTool {
    fn seed(&self, _ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        Ok((self.to_string(), true, None))
    }
}

impl Autodetectable for UvTool {
    fn autodetect(command: &[&str]) -> Result<Autodetect<Self>> {
        match command {
            &["uv", "tool", "install", package, ref extra @ ..] if !package.starts_with('-') => {
                Ok(Autodetect::Detected(Self {
                    package: package.to_string(),
                    args: extra.iter().map(|&s| s.to_owned()).collect(),
                }))
            }
            ["uv", "tool", "install", ..] => Ok(Autodetect::Unknown("uv tool install")),
            _ => Ok(Autodetect::NotMatched),
        }
    }
}

impl NonBulkPiece for UvTool {
    fn execute(&mut self, _ctx: &ExecutionContext) -> Result<()> {
        Command::new("uv")
            .args(["tool", "install", &self.package])
            .args(&self.args)
            .status_checked()?;
        Ok(())
    }

    fn undo(&mut self, _ctx: &ExecutionContext) -> Result<()> {
        Command::new("uv")
            .args(["tool", "uninstall", &self.package])
            .status_checked()?;
        Ok(())
    }
}

impl UvTool {
    pub fn from_cli(args: &add::Args) -> Result<Self> {
        let value = if args.value.len() == 1 {
            shell_words::split(&args.value[0])?
        } else {
            args.value.clone()
        };
        match value.split_first() {
            Some((package, extra)) if !package.starts_with('-') => Ok(Self {
                package: package.clone(),
                args: extra.to_vec(),
            }),
            _ => Err(eyre!(
                "Expected a package name followed by optional `uv tool install` arguments for 'uv-tool' piece, got '{:?}'.",
                args.value
            )),
        }
    }
}

impl Display for UvTool {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            shell_words::join(
                ["uv", "tool", "install", &self.package]
                    .into_iter()
                    .chain(self.args.iter().map(String::as_str))
            )
        )
    }
}
