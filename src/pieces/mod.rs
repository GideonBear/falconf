use crate::cli;
use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::piece::{BulkPiece, NonBulkPiece as _, Piece};
use crate::pieces::apt::Apt;
use crate::pieces::apt_remove::AptRemove;
use crate::pieces::cargo_install::CargoInstall;
use crate::pieces::command::Command;
use crate::pieces::conf::Conf;
use crate::pieces::deb_get::DebGet;
use crate::pieces::falconf_init::FalconfInit;
use crate::pieces::file::File;
use crate::pieces::gsettings::Gsettings;
use crate::pieces::manual::Manual;
use crate::pieces::uv_tool::UvTool;
use crate::utils::print_id;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use itertools::Itertools as _;
use log::{info, warn};
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};
use std::iter;
use std::path::Path;

pub mod apt;
pub mod apt_remove;
pub mod cargo_install;
pub mod command;
pub mod conf;
pub mod deb_get;
pub mod falconf_init;
pub mod file;
pub mod gsettings;
pub mod manual;
pub mod uv_tool;

fn without_flags<'a>(command: &[&'a str], ignored: &[&str]) -> Vec<&'a str> {
    let Some((&program, args)) = command.split_first() else {
        return command.to_vec();
    };
    iter::once(program)
        .chain(args.iter().copied().filter(|word| !ignored.contains(word)))
        .collect()
}

macro_rules! unknown {
    ($command:expr, $target:expr, $args:expr) => {{
        warn!(concat!(
            "Unknown `",
            $command,
            "` command, using 'command' (instead of '",
            $target,
            "')"
        ));
        PieceEnum::NonBulk(NonBulkPieceEnum::Command(Command::from_cli($args)))
    }};
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
#[serde(untagged)]
pub enum PieceEnum {
    Bulk(BulkPieceEnum),
    NonBulk(NonBulkPieceEnum),
}

#[non_exhaustive]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub enum BulkPieceEnum {
    Apt(Apt),
    AptRemove(AptRemove),
    DebGet(DebGet),
    CargoInstall(CargoInstall),
    Conf(Conf),
}

impl BulkPieceEnum {
    fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        match self {
            Self::Apt(apt) => apt.seed(ctx),
            Self::AptRemove(apt_remove) => apt_remove.seed(ctx),
            Self::DebGet(deb_get) => deb_get.seed(ctx),
            Self::CargoInstall(cargo_install) => cargo_install.seed(ctx),
            Self::Conf(conf) => conf.seed(ctx),
        }
    }
}

#[non_exhaustive]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub enum NonBulkPieceEnum {
    Command(Command),
    File(File),
    Manual(Manual),
    Gsettings(Gsettings),
    UvTool(UvTool),
    FalconfInit(FalconfInit),
}

impl NonBulkPieceEnum {
    fn execute(&mut self, ctx: &ExecutionContext) -> Result<()> {
        match self {
            Self::Command(command) => command.execute(ctx),
            Self::File(file) => file.execute(ctx),
            Self::Manual(manual) => manual.execute(ctx),
            Self::Gsettings(gsettings) => gsettings.execute(ctx),
            Self::UvTool(uv_tool) => uv_tool.execute(ctx),
            Self::FalconfInit(falconf_init) => falconf_init.execute(ctx),
        }
    }

    fn undo(&mut self, ctx: &ExecutionContext) -> Result<()> {
        match self {
            Self::Command(command) => command.undo(ctx),
            Self::File(file) => file.undo(ctx),
            Self::Manual(manual) => manual.undo(ctx),
            Self::Gsettings(gsettings) => gsettings.undo(ctx),
            Self::UvTool(uv_tool) => uv_tool.undo(ctx),
            Self::FalconfInit(falconf_init) => falconf_init.undo(ctx),
        }
    }

    fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        match self {
            Self::Command(command) => command.seed(ctx),
            Self::File(file) => file.seed(ctx),
            Self::Manual(manual) => manual.seed(ctx),
            Self::Gsettings(gsettings) => gsettings.seed(ctx),
            Self::UvTool(uv_tool) => uv_tool.seed(ctx),
            Self::FalconfInit(falconf_init) => falconf_init.seed(ctx),
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Execute,
    Undo,
}

impl Action {
    const fn verb(self) -> &'static str {
        match self {
            Self::Execute => "Executing",
            Self::Undo => "Undoing",
        }
    }
}

impl PieceEnum {
    /// Execute multiple pieces
    pub fn execute_multiple<F: FnMut()>(
        pieces: Vec<(u32, &mut Self, F)>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        Self::run_multiple(Action::Execute, pieces, ctx)
    }

    /// Undo multiple pieces.
    pub fn undo_multiple<F: FnMut()>(
        pieces: Vec<(u32, &mut Self, F)>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        Self::run_multiple(Action::Undo, pieces, ctx)
    }

    fn run_multiple<F: FnMut()>(
        action: Action,
        pieces: Vec<(u32, &mut Self, F)>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        // if ctx.dry_run {
        //     warn!("Dry run! Not doing anything.");
        //     return Ok(());
        // }
        let (apt, apt_remove, deb_get, cargo_install, conf, non_bulk) = Self::sort_pieces(pieces);

        // Pieces that we want to run first
        Self::run_bulk(action, apt_remove, ctx)?;

        Self::run_bulk(action, apt, ctx)?;
        Self::run_bulk(action, deb_get, ctx)?;
        Self::run_bulk(action, cargo_install, ctx)?;
        Self::run_bulk(action, conf, ctx)?;
        Self::run_multiple_non_bulk(action, non_bulk, ctx)?;
        Ok(())
    }

    fn run_bulk<F: FnMut(), P: BulkPiece>(
        action: Action,
        pieces: Vec<(u32, &mut P, F)>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        if pieces.is_empty() {
            return Ok(());
        }

        let verb = action.verb();
        if pieces.len() == 1 {
            let (id, piece, _cb) = &pieces[0];
            info!("{verb} piece: {} {piece}", print_id(*id));
        } else {
            info!("{verb} multiple pieces at once:");
            for (id, piece, _cb) in &pieces {
                info!("- {} {piece}", print_id(*id));
            }
        }

        let (_ids, pieces, cbs): (Vec<u32>, Vec<&mut P>, Vec<F>) = pieces.into_iter().multiunzip();
        // As we're executing in bulk, we want to wait with the callbacks until after execution
        if ctx.test_run {
            warn!("Test run! Refraining from execution, but marking as normal.");
        } else {
            match action {
                Action::Execute => P::execute_bulk(pieces, ctx)?,
                Action::Undo => P::undo_bulk(pieces, ctx)?,
            }
        }
        for mut cb in cbs {
            cb();
        }

        Ok(())
    }

    fn run_multiple_non_bulk<F: FnMut()>(
        action: Action,
        pieces: Vec<(u32, &mut NonBulkPieceEnum, F)>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        let verb = action.verb();
        for (id, piece, mut cb) in pieces {
            info!("{} piece: {verb} {piece}", print_id(id));
            if ctx.test_run {
                warn!("Test run! Refraining from execution, but marking as normal.");
            } else {
                match action {
                    Action::Execute => piece.execute(ctx)?,
                    Action::Undo => piece.undo(ctx)?,
                }
            }
            cb();
        }
        Ok(())
    }

    #[expect(clippy::type_complexity)] // This is pretty clean
    pub fn sort_pieces<F: FnMut()>(
        pieces: Vec<(u32, &mut Self, F)>,
    ) -> (
        Vec<(u32, &mut Apt, F)>,
        Vec<(u32, &mut AptRemove, F)>,
        Vec<(u32, &mut DebGet, F)>,
        Vec<(u32, &mut CargoInstall, F)>,
        Vec<(u32, &mut Conf, F)>,
        Vec<(u32, &mut NonBulkPieceEnum, F)>,
    ) {
        let mut apt = vec![];
        let mut apt_remove = vec![];
        let mut deb_get = vec![];
        let mut cargo_install = vec![];
        let mut conf = vec![];
        let mut non_bulk = vec![];
        for (id, piece, cb) in pieces {
            match piece {
                Self::Bulk(BulkPieceEnum::Apt(p)) => apt.push((id, p, cb)),
                Self::Bulk(BulkPieceEnum::AptRemove(p)) => apt_remove.push((id, p, cb)),
                Self::Bulk(BulkPieceEnum::DebGet(p)) => deb_get.push((id, p, cb)),
                Self::Bulk(BulkPieceEnum::CargoInstall(p)) => cargo_install.push((id, p, cb)),
                Self::Bulk(BulkPieceEnum::Conf(p)) => conf.push((id, p, cb)),
                Self::NonBulk(piece) => non_bulk.push((id, piece, cb)),
            }
        }
        (apt, apt_remove, deb_get, cargo_install, conf, non_bulk)
    }

    pub fn from_cli(args: &add::Args) -> Result<Self> {
        Ok(match args.piece {
            None => Self::from_cli_autodetect(args)?,
            Some(piece) => Self::from_cli_known(piece, args)?,
        })
    }

    /// The type of this piece as given to `--piece`, or `None` if it cannot be added from the cli
    pub const fn cli_piece(&self) -> Option<cli::Piece> {
        Some(match self {
            Self::Bulk(BulkPieceEnum::Apt(_)) => cli::Piece::Apt,
            Self::Bulk(BulkPieceEnum::AptRemove(_)) => cli::Piece::AptRemove,
            Self::Bulk(BulkPieceEnum::DebGet(_)) => cli::Piece::DebGet,
            Self::Bulk(BulkPieceEnum::CargoInstall(_)) => cli::Piece::CargoInstall,
            Self::Bulk(BulkPieceEnum::Conf(_)) => cli::Piece::Conf,
            Self::NonBulk(NonBulkPieceEnum::Command(_)) => cli::Piece::Command,
            Self::NonBulk(NonBulkPieceEnum::File(_)) => cli::Piece::File,
            Self::NonBulk(NonBulkPieceEnum::Manual(_)) => cli::Piece::Manual,
            Self::NonBulk(NonBulkPieceEnum::Gsettings(_)) => cli::Piece::Gsettings,
            Self::NonBulk(NonBulkPieceEnum::UvTool(_)) => cli::Piece::UvTool,
            Self::NonBulk(NonBulkPieceEnum::FalconfInit(_)) => return None,
        })
    }

    fn from_cli_known(piece: cli::Piece, args: &add::Args) -> Result<Self> {
        Ok(match piece {
            cli::Piece::Apt => Self::Bulk(BulkPieceEnum::Apt(Apt::from_cli(args)?)),
            cli::Piece::AptRemove => {
                Self::Bulk(BulkPieceEnum::AptRemove(AptRemove::from_cli(args)?))
            }
            cli::Piece::Command => {
                Self::NonBulk(NonBulkPieceEnum::Command(Command::from_cli(args)))
            }
            cli::Piece::File => Self::NonBulk(NonBulkPieceEnum::File(File::from_cli(args)?)),
            cli::Piece::Manual => Self::NonBulk(NonBulkPieceEnum::Manual(Manual::from_cli(args))),
            cli::Piece::Gsettings => {
                Self::NonBulk(NonBulkPieceEnum::Gsettings(Gsettings::from_cli(args)?))
            }
            cli::Piece::DebGet => Self::Bulk(BulkPieceEnum::DebGet(DebGet::from_cli(args)?)),
            cli::Piece::CargoInstall => {
                Self::Bulk(BulkPieceEnum::CargoInstall(CargoInstall::from_cli(args)?))
            }
            cli::Piece::Conf => Self::Bulk(BulkPieceEnum::Conf(Conf::from_cli(args)?)),
            cli::Piece::UvTool => Self::NonBulk(NonBulkPieceEnum::UvTool(UvTool::from_cli(args)?)),
        })
    }

    fn from_cli_autodetect(args: &add::Args) -> Result<Self> {
        let mut command = args.value.clone();
        // When the piece is known, we leave the value alone
        //  When the piece is unknown, we assume it's a command.
        //  If there's only a single value, split it so we can do proper autodetection.
        if command.len() == 1 {
            command = shell_words::split(&command[0])?;
        }
        let command = command.iter().map(String::as_str).collect::<Vec<&str>>();

        if let ["apt", "install", package] = without_flags(&command, &["-y", "--yes"]).as_slice()
            && !package.starts_with('-')
        {
            info!("Using `apt` piece instead of `command`");
            return Ok(Self::Bulk(BulkPieceEnum::Apt(Apt::from_cli_autodetected(
                args,
                package.to_string(),
            ))));
        }
        if let ["apt", "remove" | "autoremove" | "purge", package] =
            without_flags(&command, &["-y", "--yes", "--autoremove"]).as_slice()
            && !package.starts_with('-')
        {
            info!("Using `apt-remove` piece instead of `command`");
            return Ok(Self::Bulk(BulkPieceEnum::AptRemove(
                AptRemove::from_cli_autodetected(args, package.to_string()),
            )));
        }
        if let ["cargo", "install" | "binstall", crate_] =
            without_flags(&command, &["-y", "--no-confirm"]).as_slice()
            && !crate_.starts_with('-')
        {
            info!("Using `cargo-install` piece instead of `command`");
            return Ok(Self::Bulk(BulkPieceEnum::CargoInstall(
                CargoInstall::from_cli_autodetected(args, crate_.to_string()),
            )));
        }
        Ok(match command.as_slice() {
            ["apt", ..] => unknown!("apt", "apt", args),
            ["ln", ..] => unknown!("ln", "file", args),
            [path] if Path::new(path).exists() => {
                return Err(eyre!(
                    "Refusing to add command piece which is also a valid path. \
                        Please use -f if you meant to add a file, or -c to explicitly add a command."
                ));
            }
            ["gsettings", "set", schema, key, value] => {
                info!("Using `gsettings` piece instead of `command`");
                Self::NonBulk(NonBulkPieceEnum::Gsettings(Gsettings::new(
                    schema.to_string(),
                    key.to_string(),
                    value.to_string(),
                )?))
            }
            ["gsettings", ..] => unknown!("gsettings", "gsettings", args),
            ["deb-get", "install", package] => {
                info!("Using `deb-get` piece instead of `command`");
                Self::Bulk(BulkPieceEnum::DebGet(DebGet::from_cli_autodetected(
                    args,
                    package.to_string(),
                )))
            }
            ["deb-get", ..] => unknown!("deb-get", "deb-get", args),
            ["cargo", "install", ..] => unknown!("cargo install", "cargo-install", args),
            ["cargo", "binstall", ..] => unknown!("cargo binstall", "cargo-install", args),
            ["uv", "tool", "install", package, extra @ ..] if !package.starts_with('-') => {
                info!("Using `uv-tool` piece instead of `command`");
                Self::NonBulk(NonBulkPieceEnum::UvTool(UvTool::from_cli_autodetected(
                    args,
                    package.to_string(),
                    extra.iter().map(|&s| s.to_owned()).collect(),
                )))
            }
            ["uv", "tool", "install", ..] => unknown!("uv tool install", "uv-tool", args),
            _ => Self::NonBulk(NonBulkPieceEnum::Command(Command::from_cli(args))),
        })
    }

    pub fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        match self {
            Self::Bulk(piece) => piece.seed(ctx),
            Self::NonBulk(piece) => piece.seed(ctx),
        }
    }
}

impl Display for BulkPieceEnum {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Apt(piece) => piece.fmt(f),
            Self::AptRemove(piece) => piece.fmt(f),
            Self::DebGet(piece) => piece.fmt(f),
            Self::CargoInstall(piece) => piece.fmt(f),
            Self::Conf(piece) => piece.fmt(f),
        }
    }
}

impl Display for NonBulkPieceEnum {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Command(piece) => piece.fmt(f),
            Self::File(piece) => piece.fmt(f),
            Self::Manual(piece) => piece.fmt(f),
            Self::Gsettings(piece) => piece.fmt(f),
            Self::UvTool(piece) => piece.fmt(f),
            Self::FalconfInit(piece) => piece.fmt(f),
        }
    }
}

impl Display for PieceEnum {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bulk(piece) => piece.fmt(f),
            Self::NonBulk(piece) => piece.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::add::tests::add_args_util;

    #[test]
    fn test_from_cli_autodetect_works_split() -> Result<()> {
        let args = add_args_util(
            None,
            vec![
                "apt".to_string(),
                "install".to_string(),
                "rolldice".to_string(),
            ],
            None,
            None,
            vec![],
        );
        let piece = PieceEnum::from_cli(&args)?;
        assert!(matches!(piece, PieceEnum::Bulk(BulkPieceEnum::Apt(_))));

        Ok(())
    }

    #[test]
    fn test_from_cli_autodetect_works_combined() -> Result<()> {
        let args = add_args_util(
            None,
            vec!["apt install rolldice".to_string()],
            None,
            None,
            vec![],
        );
        let piece = PieceEnum::from_cli(&args)?;
        assert!(matches!(piece, PieceEnum::Bulk(BulkPieceEnum::Apt(_))));

        Ok(())
    }
    #[test]
    fn test_from_cli_autodetect_ignores_flags() -> Result<()> {
        for value in [
            "apt install -y rolldice",
            "apt -y install rolldice",
            "apt install rolldice --yes",
        ] {
            let args = add_args_util(None, vec![value.to_string()], None, None, vec![]);
            let piece = PieceEnum::from_cli(&args)?;
            assert!(matches!(piece, PieceEnum::Bulk(BulkPieceEnum::Apt(_))));
            assert_eq!(piece.to_string(), "apt install rolldice");
        }

        for value in ["cargo install -y ripgrep", "cargo binstall ripgrep -y"] {
            let args = add_args_util(None, vec![value.to_string()], None, None, vec![]);
            let piece = PieceEnum::from_cli(&args)?;
            assert!(matches!(
                piece,
                PieceEnum::Bulk(BulkPieceEnum::CargoInstall(_))
            ));
        }

        for value in [
            "apt install --no-install-recommends rolldice",
            "apt install rolldice cowsay",
            "cargo install --locked ripgrep",
        ] {
            let args = add_args_util(None, vec![value.to_string()], None, None, vec![]);
            let piece = PieceEnum::from_cli(&args)?;
            assert!(matches!(
                piece,
                PieceEnum::NonBulk(NonBulkPieceEnum::Command(_))
            ));
        }

        Ok(())
    }
}
