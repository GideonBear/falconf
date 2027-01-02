use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::group::Group;
use crate::machine::{Machine, MachineData};
use crate::piece::Piece as _;
use crate::pieces::PieceEnum;
use crate::utils::print_id;
use color_eyre::Result;
use color_eyre::eyre::eyre;
use color_eyre::owo_colors::OwoColorize as _;
use indexmap::IndexMap;
use itertools::Itertools as _;
use rand::Rng as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::mem;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct FullPiece {
    pub piece: PieceEnum,
    /// An optional comment to clarify the use of the piece
    pub comment: Option<String>,
    /// The machines on which this piece is done
    // Uses a BTreeSet instead of a HashSet to avoid shuffling when writing data again
    done_on: BTreeSet<Machine>,
    /// The group on which this piece should be done
    pub group: Group,
    /// Labels assigned to this piece
    // Uses a BTreeSet instead of a HashSet to avoid shuffling when writing data again
    pub labels: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub enum Todo {
    Noop,
    Execute,
    Undo,
}

type IdPiecePair<'a> = (u32, &'a mut FullPiece);

impl FullPiece {
    // TODO(low): one-time support (in all below methods), and then in cli
    pub const fn new(
        piece: PieceEnum,
        comment: Option<String>,
        group: Group,
        labels: BTreeSet<String>,
    ) -> Self {
        Self {
            piece,
            comment,
            done_on: BTreeSet::new(),
            group,
            labels,
        }
    }

    pub fn todo(&self, ctx: &ExecutionContext) -> Todo {
        let done = self.done_on.contains(&ctx.machine);
        let should_do = ctx.machine_data.in_group(ctx.machine, &self.group);

        #[expect(clippy::match_same_arms)]
        match (done, should_do) {
            (false, true) => Todo::Execute,
            (false, false) => Todo::Noop,
            (true, true) => Todo::Noop,
            (true, false) => Todo::Undo,
        }
    }

    pub fn get_todo<'a>(
        pieces: &'a mut IndexMap<u32, Self>,
        ctx: &ExecutionContext,
    ) -> (Vec<IdPiecePair<'a>>, Vec<IdPiecePair<'a>>) {
        let mut to_execute = vec![];
        let mut to_undo = vec![];

        for (&id, piece) in pieces {
            match piece.todo(ctx) {
                Todo::Noop => {}
                Todo::Execute => to_execute.push((id, piece)),
                Todo::Undo => to_undo.push((id, piece)),
            }
        }

        (to_execute, to_undo)
    }

    pub fn do_todo(pieces: &mut IndexMap<u32, Self>, ctx: &ExecutionContext) -> Result<()> {
        let (to_execute, to_undo) = Self::get_todo(pieces, ctx);
        Self::do_(to_execute, to_undo, ctx)
    }

    pub fn do_(
        mut to_execute: Vec<IdPiecePair>,
        mut to_undo: Vec<IdPiecePair>,
        ctx: &ExecutionContext,
    ) -> Result<()> {
        PieceEnum::undo_multiple(
            to_undo
                .iter_mut()
                .map(|(id, x)| {
                    (*id, &mut x.piece, || {
                        #[expect(
                            clippy::missing_panics_doc,
                            reason = "`todo` only returns `Todo::Undo` if `done_on` contains this machine"
                        )]
                        {
                            assert!(x.done_on.remove(&ctx.machine));
                        }
                    })
                })
                .collect(),
            ctx,
        )?;

        PieceEnum::execute_multiple(
            to_execute
                .iter_mut()
                .map(|(id, x)| {
                    (*id, &mut x.piece, || {
                        x.done_on.insert(ctx.machine);
                    })
                })
                .collect(),
            ctx,
        )?;

        Ok(())
    }

    pub fn done(&mut self, machine: Machine) {
        self.done_on.insert(machine);
    }

    pub fn done_all(&mut self, machines: &IndexMap<Machine, MachineData>) {
        self.done_on
            .extend(self.group.machines(machines).map(|(&machine, _)| machine));
    }

    pub fn not_done(&mut self, machine: Machine) {
        self.done_on.remove(&machine);
    }

    pub fn not_done_all(&mut self) {
        self.done_on.clear();
    }

    pub fn add(&mut self, ctx: &ExecutionContext, done: bool) -> Result<u32> {
        let id = Self::new_id();

        let mut cb = || {
            // Cannot reuse self.done because of partial borrowing
            self.done_on.insert(ctx.machine);
        };

        if done {
            // If we don't execute it, just mark it as executed immediately.
            cb();
        } else {
            // We could bypass `execute_multiple` here, but this is clearer
            PieceEnum::execute_multiple(vec![(id, &mut self.piece, cb)], ctx)?;
        }

        Ok(id)
    }

    pub fn undo(&mut self, id: u32, ctx: &ExecutionContext) -> Result<()> {
        if let Group::None = self.group {
            return Err(eyre!("This piece is already undone"));
        }

        let undo_here = self.done_on.contains(&ctx.machine);

        let mut cb = || {
            // Don't want to assert here; if it doesn't contain it, undo_here is false and we
            //  just want to set the group
            self.done_on.remove(&ctx.machine);
            self.group = Group::None;
        };

        if undo_here {
            // We could bypass `undo_multiple` here, but this is clearer
            PieceEnum::undo_multiple(vec![(id, &mut self.piece, cb)], ctx)?;
        } else {
            // If we don't execute it, just add it immediately.
            cb();
        }

        Ok(())
    }

    /// Returns true if the piece is undone or otherwise should be executed on no machines
    // TODO: This includes groups that temporarily have no machines. Is that okay?
    pub fn undone(&self, machines: &IndexMap<Machine, MachineData>) -> bool {
        self.group.machines(machines).next().is_none()
    }

    /// Returns true if the piece is safe to clean up
    pub fn unused(&self, machines: &IndexMap<Machine, MachineData>) -> bool {
        self.undone(machines) && self.done_on.is_empty()
    }

    pub(crate) fn from_cli(
        mut args: add::Args,
        machines: &IndexMap<Machine, MachineData>,
    ) -> Result<Self> {
        let comment = args.comment.take();
        let group = match args.group.take() {
            None => Group::All,
            Some(group) => Group::parse_for_piece(&group, machines)?,
        };
        let labels = BTreeSet::from_iter(mem::take(&mut args.label));
        Ok(Self::new(
            PieceEnum::from_cli(args)?,
            comment,
            group,
            labels,
        ))
    }

    fn new_id() -> u32 {
        rand::rng().next_u32()
    }

    /// Return information about this piece for printing in the console
    pub fn print(&self, id: u32, machines: &IndexMap<Machine, MachineData>) -> String {
        let id_prefix = print_id(id);

        let undo_suffix = if let PieceEnum::Command(piece) = &self.piece
            && let Some(undo_command) = &piece.undo_command
        {
            format!(" (undo: {undo_command})")
        } else {
            String::new()
        };
        let undo_suffix = undo_suffix.bright_yellow();

        let comment_suffix = self
            .comment
            .as_ref()
            .map_or_else(String::new, |comment| format!(" // {comment}"));
        let comment_suffix = comment_suffix.italic();
        let comment_suffix = comment_suffix.dimmed();

        let label_suffix = if self.labels.is_empty() {
            String::new()
        } else {
            format!(" (labels: {})", self.labels.iter().join(", "))
        };
        let label_suffix = label_suffix.bright_blue();

        let group_suffix = match &self.group {
            Group::Machine(machine) => {
                #[expect(clippy::missing_panics_doc, reason = "Invalid config")]
                let name = &machines.get(machine).unwrap().name;
                format!(" (runs on: {name})")
            }
            Group::Custom(custom) => format!(" (runs on group: {custom})"),
            Group::All | Group::None => String::new(),
        };
        let group_suffix = group_suffix.bright_green();

        let unused_suffix = if self.unused(machines) {
            " (unused)"
        } else {
            ""
        };
        let unused_suffix = unused_suffix.italic();
        let unused_suffix = unused_suffix.bright_cyan();

        // TODO(low): Workaround for https://github.com/owo-colors/owo-colors/issues/45. Fix better.
        if self.undone(machines) {
            format!(
                "{}{}{}{}{}{}{}{}",
                id_prefix.strikethrough(),
                " ".strikethrough(),
                self.piece.strikethrough(),
                undo_suffix.strikethrough(),
                comment_suffix.strikethrough(),
                label_suffix.strikethrough(),
                group_suffix,
                unused_suffix,
            )
        } else {
            format!(
                "{} {}{}{}{}{}{}",
                id_prefix,
                self.piece,
                undo_suffix,
                comment_suffix,
                label_suffix,
                group_suffix,
                unused_suffix,
            )
        }
    }

    pub fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        self.piece.seed(ctx)
    }

    /// If this is a file piece, get the filename relative to the file dir
    pub fn file(&self) -> Option<&Path> {
        if let PieceEnum::File(file) = &self.piece {
            Some(file.relative_location())
        } else {
            None
        }
    }

    pub const fn done_on(&self) -> &BTreeSet<Machine> {
        &self.done_on
    }
}
