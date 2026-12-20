use crate::full_piece::FullPiece;
use clap::{Args, CommandFactory as _, Parser, Subcommand};
use clap_complete::CompleteEnv;
use color_eyre::Result;
use color_eyre::eyre::OptionExt as _;
use expanduser::expanduser;
use indexmap::IndexMap;
use log::{LevelFilter, debug};
use std::io;
use std::path::PathBuf;
use std::str::FromStr;

pub use add::Piece;

pub mod add;
mod complete;
mod done;
mod edit;
mod exec;
pub mod init;
mod list;
mod machines;
mod push;
mod remove;
pub mod seed;
pub mod sync;
pub mod undo;
mod watch_conf;
mod watch_gsettings;

const DEFAULT_PATH: &str = "~/.falconf";

fn parse_path(s: &str) -> Result<PathBuf> {
    Ok(expanduser(s)?)
}

#[derive(Parser, Debug)]
#[command(name = "falconf", version)]
#[command(about = "A simple distro-agnostic personal configuration and setup manager")] // TODO(med): Edit the description here, in GitHub, in Cargo.toml
pub struct Cli {
    #[command(subcommand)]
    command: Commands,
    #[clap(flatten)]
    pub top_level: TopLevelArgs,
}

#[derive(Args, Debug, Clone)]
pub struct TopLevelArgs {
    /// The log level to use.
    #[arg(long, short, default_value = "info")]
    log_level: String,

    /// Output debug logs. Alias for `--log-level debug`.
    #[arg(long, short)]
    verbose: bool,

    /// The path to the falconf directory.
    #[arg(long, short, default_value = DEFAULT_PATH, value_parser = parse_path, env = "FALCONF_PATH")]
    pub path: PathBuf,

    // /// Don't execute any commands, and do not mark pieces as executed. WARNING: this
    // /// is not a complete dry run, and certain commands (like push) will still retain
    // /// their functionality. It does guarantee the data file isn't changed.
    // #[arg(long, short)]
    // pub dry_run: bool,
    /// Don't execute any commands, but mark pieces as executed. WARNING: this
    /// is not safe to use, and is meant for testing purposes only.
    #[arg(long, hide = true)]
    pub test_run: bool,
}

impl TopLevelArgs {
    fn effective_log_level(&self) -> &str {
        if self.verbose {
            "debug"
        } else {
            &self.log_level
        }
    }

    #[cfg(test)]
    pub const fn new_testing(falconf_path: PathBuf, test_run: bool) -> Self {
        Self {
            log_level: String::new(),
            verbose: false,
            path: falconf_path,
            // dry_run: false,
            test_run,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Commands {
    #[command(about = "Initialize a new or existing Falconf repo on this machine")]
    Init(init::Args),

    #[command(about = "Synchronize changes in the repo to this machine")]
    Sync(sync::Args),

    #[command(about = "Execute or undo specific pieces")]
    Exec(exec::Args),

    #[command(about = "Add a new piece")]
    Add(add::Args),

    #[command(about = "List all pieces")]
    List(list::Args),

    #[command(about = "Undo a piece")]
    Undo(undo::Args),

    #[command(about = "Remove a piece")]
    Remove(remove::Args),

    #[command(about = "Push local changes in files to the repo")]
    Push(push::Args),

    #[command(
        about = "Edit a piece. The value of a piece cannot be edited, create a new piece instead"
    )]
    Edit(edit::Args),

    #[command(about = "Watch gsettings for changes while you edit settings")]
    WatchGsettings(watch_gsettings::Args),

    #[command(about = "Watch a conf/ini file for changes while you edit settings")]
    WatchConf(watch_conf::Args),

    #[command(
        about = "Mark a piece as done (or with --undo, not done) on this machine without executing or undoing it"
    )]
    Done(done::Args),

    #[command(about = "Generate a script to init a fresh machine")]
    Seed(seed::Args),

    #[command(about = "Show or edit machines")]
    Machines(machines::Args),
}

#[derive(Debug, Clone, Copy)]
pub enum PieceRef {
    Last,
    Id(u32),
}

impl PieceRef {
    fn resolve(self, pieces: &IndexMap<u32, FullPiece>) -> Result<u32> {
        match self {
            Self::Last => Ok(*pieces
                .last()
                .ok_or_eyre("Attempted to get last piece (with '-') when no pieces are present")?
                .0),
            Self::Id(id) => Ok(id),
        }
    }
}

impl FromStr for PieceRef {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "-" {
            return Ok(PieceRef::Last);
        }
        if s.len() != 8 {
            return Err("Value must be exactly 8 hex digits".to_owned());
        }
        u32::from_str_radix(s, 16)
            .map_err(|_| "Invalid hex format".to_owned())
            .map(PieceRef::Id)
    }
}

pub fn main() -> Result<()> {
    CompleteEnv::with_factory(Cli::command).complete();

    let cli = Cli::parse();

    env_logger::Builder::new()
        .filter_level(LevelFilter::from_str(cli.top_level.effective_log_level())?)
        .init();

    debug!("{cli:?}");

    let Cli { command, top_level } = cli;

    match command {
        Commands::Init(args) => init::init(top_level, args),
        Commands::Sync(args) => sync::sync(top_level, args),
        Commands::Exec(args) => exec::exec(top_level, args),
        Commands::Add(args) => add::add(top_level, args),
        Commands::List(args) => list::list(top_level, args, &mut io::stdout().lock()),
        Commands::Undo(args) => undo::undo(top_level, args),
        Commands::Remove(args) => remove::remove(top_level, args),
        Commands::Push(args) => push::push(top_level, args),
        Commands::Edit(args) => edit::edit(top_level, args),
        Commands::WatchGsettings(args) => watch_gsettings::watch_gsettings(top_level, args),
        Commands::WatchConf(args) => watch_conf::watch_conf(top_level, args),
        Commands::Done(args) => done::done(top_level, args),
        Commands::Seed(args) => seed::seed(top_level, args, &mut io::stdout().lock()),
        Commands::Machines(args) => machines::machines(top_level, args),
    }
}
