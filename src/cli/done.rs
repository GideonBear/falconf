use crate::cli::{PieceRef, TopLevelArgs, complete};
use crate::execution_context::ExecutionContext;
use crate::installation::Installation;
use clap_complete::ArgValueCandidates;
use color_eyre::Result;
use color_eyre::eyre::OptionExt;
use log::warn;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Specify piece ids. '-' is a shortcut for the last piece.
    #[clap(required = true)]
    #[arg(add = ArgValueCandidates::new(complete::pieces))]
    pub(crate) pieces: Vec<PieceRef>,

    /// Mark the pieces as not done, without undoing them
    #[arg(long)]
    undo: bool,

    /// Apply to all machines instead of only this machine (with --undo, clears done_on; without
    /// --undo, marks done on all machines in each piece's group)
    #[arg(short, long)]
    all: bool,
}

#[allow(clippy::needless_pass_by_value)]
pub fn done(top_level_args: TopLevelArgs, args: Args) -> Result<()> {
    let mut installation = Installation::get(&top_level_args)?;
    let ctx = ExecutionContext::new(&installation, &top_level_args)?;
    let repo = installation.repo_mut();
    let (pieces, machines) = repo.data_mut().as_mut_parts();

    let to_done: Vec<_> = args
        .pieces
        .into_iter()
        .map(|piece| {
            let id = piece.resolve(pieces)?;
            pieces.get(&id).ok_or_eyre("Piece not found")?;
            Ok(id)
        })
        .collect::<Result<_>>()?;

    if args.all && !args.undo {
        warn!("Marking piece(s) as done on all machines in their group without executing them");
    }

    for piece in to_done {
        #[expect(clippy::missing_panics_doc, reason = "Checked above")]
        let piece = pieces.get_mut(&piece).unwrap();
        match (args.undo, args.all) {
            (true, true) => piece.not_done_all(),
            (true, false) => piece.not_done(ctx.machine),
            (false, true) => piece.done_all(machines),
            (false, false) => piece.done(ctx.machine),
        }
    }

    // Push changes
    repo.write_and_push(vec![], None)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::add;
    use crate::cli::add::tests::{add_util, add_util_group};
    use crate::cli::sync::tests::sync_util;
    use crate::testing::{TestEnv, get_piece};

    fn done_util(
        falconf_path: &std::path::Path,
        piece: PieceRef,
        undo: bool,
        all: bool,
    ) -> Result<()> {
        done(
            TopLevelArgs::new_testing(falconf_path.to_path_buf(), true),
            Args {
                pieces: vec![piece],
                undo,
                all,
            },
        )
    }

    #[test]
    fn test_done_undo_all() -> Result<()> {
        let mut env = TestEnv::new(2)?;
        env.with(0, |f| {
            add_util(f, add::Piece::Command, vec!["true".to_string()])
        })?;
        env.with(1, |f| sync_util(f))?;

        env.with(0, |f| {
            let piece = get_piece(f, 1)?;
            let PieceRef::Id(piece_id) = piece else {
                unreachable!();
            };

            let inst = Installation::get(&TopLevelArgs::new_testing(f.clone(), true))?;
            assert_eq!(inst.repo().data().pieces()[&piece_id].done_on().len(), 2);

            done_util(f, piece, true, true)?;

            let inst = Installation::get(&TopLevelArgs::new_testing(f.clone(), true))?;
            assert!(inst.repo().data().pieces()[&piece_id].done_on().is_empty());
            Ok(())
        })?;

        Ok(())
    }

    #[test]
    fn test_done_all_respects_group() -> Result<()> {
        let mut env = TestEnv::new(2)?;
        env.with(0, |f| {
            add_util(f, add::Piece::Command, vec!["true".to_string()])?;
            let inst = Installation::get(&TopLevelArgs::new_testing(f.clone(), true))?;
            let m0_name = inst
                .repo()
                .data()
                .machines()
                .values()
                .next()
                .unwrap()
                .name
                .clone();
            add_util_group(f, add::Piece::Command, vec!["true".to_string()], m0_name)?;

            let all_piece = get_piece(f, 1)?;
            let m0_only_piece = get_piece(f, 2)?;
            let (PieceRef::Id(all_id), PieceRef::Id(m0_only_id)) = (all_piece, m0_only_piece)
            else {
                unreachable!();
            };

            done_util(f, all_piece, true, true)?;
            done_util(f, m0_only_piece, true, true)?;

            done_util(f, all_piece, false, true)?;
            done_util(f, m0_only_piece, false, true)?;

            let inst = Installation::get(&TopLevelArgs::new_testing(f.clone(), true))?;
            let pieces = inst.repo().data().pieces();
            assert_eq!(pieces[&all_id].done_on().len(), 2);
            assert_eq!(pieces[&m0_only_id].done_on().len(), 1);
            Ok(())
        })?;

        Ok(())
    }
}
