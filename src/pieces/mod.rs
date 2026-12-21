use crate::cli;
use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::piece::{Autodetect, BulkPiece, NonBulkPiece, Piece};
use crate::utils::print_id;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use derive_more::{Display, From};
use itertools::Itertools as _;
use log::{info, warn};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::iter;

fn take_args<const N: usize>(
    value: Vec<String>,
    piece: &str,
    expected: &str,
) -> Result<[String; N]> {
    value
        .try_into()
        .map_err(|value| eyre!("Expected {expected} for '{piece}' piece, got {value:?}"))
}

fn without_flags<'a>(command: &[&'a str], ignored: &[&str]) -> Vec<&'a str> {
    let Some((&program, args)) = command.split_first() else {
        return command.to_vec();
    };
    iter::once(program)
        .chain(args.iter().copied().filter(|word| !ignored.contains(word)))
        .collect()
}

type Detector = fn(&[&str]) -> Result<Autodetect<PieceEnum>>;

macro_rules! define_pieces {
    (
        bulk: [$($bulk_mod:ident :: $bulk_variant:ident),* $(,)?],
        non_bulk: [$($non_bulk_mod:ident :: $non_bulk_variant:ident),* $(,)?],
        internal: [$($internal_mod:ident :: $internal_variant:ident),* $(,)?],
    ) => {
        $(pub mod $bulk_mod;)*
        $(pub mod $non_bulk_mod;)*
        $(pub mod $internal_mod;)*

        $(use self::$bulk_mod::$bulk_variant;)*
        $(use self::$non_bulk_mod::$non_bulk_variant;)*
        $(use self::$internal_mod::$internal_variant;)*

        #[non_exhaustive]
        #[derive(Debug, Clone, Serialize, Deserialize, Display, From)]
        #[cfg_attr(test, derive(PartialEq))]
        pub enum PieceEnum {
            $($bulk_variant($bulk_variant),)*
            $($non_bulk_variant($non_bulk_variant),)*
            $($internal_variant($internal_variant),)*
        }

        impl Piece for PieceEnum {
            fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
                match self {
                    $(Self::$bulk_variant(p) => p.seed(ctx),)*
                    $(Self::$non_bulk_variant(p) => p.seed(ctx),)*
                    $(Self::$internal_variant(p) => p.seed(ctx),)*
                }
            }
        }

        impl PieceEnum {
            const DETECTORS: &[(cli::Piece, Detector)] = &[
                $((cli::Piece::$bulk_variant, Self::detect::<$bulk_variant>),)*
                $((cli::Piece::$non_bulk_variant, Self::detect::<$non_bulk_variant>),)*
            ];

            fn run_multiple<F: FnMut()>(
                action: Action,
                pieces: Vec<(u32, &mut Self, F)>,
                ctx: &ExecutionContext,
            ) -> Result<()> {
                $(let mut $bulk_mod = vec![];)*
                let mut non_bulk: Vec<(u32, &mut dyn NonBulkPiece, F)> = vec![];
                for (id, piece, cb) in pieces {
                    match piece {
                        $(Self::$bulk_variant(p) => $bulk_mod.push((id, p, cb)),)*
                        $(Self::$non_bulk_variant(p) => non_bulk.push((id, p, cb)),)*
                        $(Self::$internal_variant(p) => non_bulk.push((id, p, cb)),)*
                    }
                }
                $(Self::run_bulk(action, $bulk_mod, ctx)?;)*
                Self::run_multiple_non_bulk(action, non_bulk, ctx)?;
                Ok(())
            }

            /// The type of this piece as given to `--piece`, or `None` if it cannot be added from the cli
            pub const fn cli_piece(&self) -> Option<cli::Piece> {
                Some(match self {
                    $(Self::$bulk_variant(_) => cli::Piece::$bulk_variant,)*
                    $(Self::$non_bulk_variant(_) => cli::Piece::$non_bulk_variant,)*
                    $(Self::$internal_variant(_) => return None,)*
                })
            }

            fn from_cli_known(piece: cli::Piece, args: add::Args) -> Result<Self> {
                Ok(match piece {
                    $(cli::Piece::$bulk_variant => Self::$bulk_variant($bulk_variant::from_cli(args)?),)*
                    $(cli::Piece::$non_bulk_variant => Self::$non_bulk_variant($non_bulk_variant::from_cli(args)?),)*
                })
            }
        }
    };
}

define_pieces! {
    // Bulk pieces, in the order they are executed/undone.
    bulk: [
        // Pieces that we want to run first
        apt_remove::AptRemove,

        apt::Apt,
        deb_get::DebGet,
        cargo_install::CargoInstall,
        conf::Conf,
    ],
    non_bulk: [
        command::Command,
        file::File,
        manual::Manual,
        gsettings::Gsettings,
        uv_tool::UvTool,
    ],
    internal: [
        falconf_init::FalconfInit,
    ],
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
        pieces: Vec<(u32, &mut dyn NonBulkPiece, F)>,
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

    pub fn from_cli(args: add::Args) -> Result<Self> {
        Ok(match args.piece {
            None => Self::from_cli_autodetect(args)?,
            Some(piece) => Self::from_cli_known(piece, args)?,
        })
    }

    fn detect<P: Piece + Into<Self>>(command: &[&str]) -> Result<Autodetect<Self>> {
        Ok(P::autodetect(command)?.map(Into::into))
    }

    fn from_cli_autodetect(args: add::Args) -> Result<Self> {
        // When the piece is known, we leave the value alone
        //  When the piece is unknown, we assume it's a command.
        //  If there's only a single value, split it so we can do proper autodetection.
        let command = if args.value.len() == 1 {
            Cow::Owned(shell_words::split(&args.value[0])?)
        } else {
            Cow::Borrowed(args.value.as_slice())
        };
        let command = command.iter().map(String::as_str).collect::<Vec<&str>>();

        let mut unknown = None;
        for &(target, detect) in Self::DETECTORS {
            match detect(&command)? {
                Autodetect::Detected(piece) => {
                    info!("Using `{target}` piece instead of `command`");
                    return Ok(piece);
                }
                Autodetect::Unknown(cmd) => {
                    unknown.get_or_insert((cmd, target));
                }
                Autodetect::NotMatched => {}
            }
        }

        if let Some((cmd, target)) = unknown {
            warn!("Unknown `{cmd}` command, using 'command' (instead of '{target}')");
        }

        Ok(Self::Command(Command::from_cli(args)?))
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
        let piece = PieceEnum::from_cli(args)?;
        assert!(matches!(piece, PieceEnum::Apt(_)));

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
        let piece = PieceEnum::from_cli(args)?;
        assert!(matches!(piece, PieceEnum::Apt(_)));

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
            let piece = PieceEnum::from_cli(args)?;
            assert!(matches!(piece, PieceEnum::Apt(_)));
            assert_eq!(piece.to_string(), "apt install rolldice");
        }

        for value in ["cargo install -y ripgrep", "cargo binstall ripgrep -y"] {
            let args = add_args_util(None, vec![value.to_string()], None, None, vec![]);
            let piece = PieceEnum::from_cli(args)?;
            assert!(matches!(piece, PieceEnum::CargoInstall(_)));
        }

        for value in [
            "apt install --no-install-recommends rolldice",
            "apt install rolldice cowsay",
            "cargo install --locked ripgrep",
        ] {
            let args = add_args_util(None, vec![value.to_string()], None, None, vec![]);
            let piece = PieceEnum::from_cli(args)?;
            assert!(matches!(piece, PieceEnum::Command(_)));
        }

        Ok(())
    }

    #[test]
    fn test_from_cli_autodetect_pieces() -> Result<()> {
        let args = add_args_util(
            None,
            vec!["apt remove --autoremove -y vlc".to_string()],
            None,
            None,
            vec![],
        );
        let piece = PieceEnum::from_cli(args)?;
        assert!(matches!(piece, PieceEnum::AptRemove(_)));
        assert_eq!(piece.to_string(), "apt remove --autoremove vlc");

        let args = add_args_util(
            None,
            vec!["deb-get install firefox".to_string()],
            None,
            None,
            vec![],
        );
        assert!(matches!(PieceEnum::from_cli(args)?, PieceEnum::DebGet(_)));

        let args = add_args_util(
            None,
            vec!["uv tool install ruff --with foo".to_string()],
            None,
            None,
            vec![],
        );
        let piece = PieceEnum::from_cli(args)?;
        assert!(matches!(piece, PieceEnum::UvTool(_)));
        assert_eq!(piece.to_string(), "uv tool install ruff --with foo");

        let args = add_args_util(None, vec!["ln -s a b".to_string()], None, None, vec![]);
        assert!(matches!(PieceEnum::from_cli(args)?, PieceEnum::Command(_)));

        let args = add_args_util(None, vec!["/".to_string()], None, None, vec![]);
        assert!(PieceEnum::from_cli(args).is_err());

        Ok(())
    }
}
