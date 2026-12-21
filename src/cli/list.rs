use crate::cli::machines::MachineRef;
use crate::cli::{TopLevelArgs, add, complete};
use crate::execution_context::ExecutionContext;
use crate::group::Group;
use crate::installation::Installation;
use crate::utils::print_id_raw;
use clap_complete::ArgValueCandidates;
use std::collections::BTreeSet;
use std::io::Write;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Only show pieces applicable to the given machine. 'this' is a shortcut for the current machine.
    #[arg(long = "for")]
    for_: Option<MachineRef>,

    /// Output only ids (e.g. for passing to other commands)
    #[arg(long)]
    ids: bool,

    /// Only show pieces that have this label. When multiple labels are given, only show pieces that have
    /// all the given labels.
    #[arg(long, add = ArgValueCandidates::new(complete::labels))]
    label: Vec<String>,

    /// Only show pieces of this type. When given multiple times, show pieces of any of them.
    #[arg(long)]
    piece: Vec<add::Piece>,

    /// Only show pieces whose group is exactly this group or machine (`all` and `none` included). When given
    /// multiple times, show pieces with any of them.
    #[arg(long, add = ArgValueCandidates::new(complete::piece_groups))]
    group: Vec<String>,
}

#[allow(clippy::needless_pass_by_value)]
pub fn list<W: Write>(
    top_level_args: TopLevelArgs,
    args: Args,
    writer: &mut W,
) -> color_eyre::Result<()> {
    let mut installation = Installation::get(&top_level_args)?;
    let ctx = ExecutionContext::new(&installation, &top_level_args)?;
    let repo = installation.repo_mut();
    let data = repo.data();
    let pieces = data.pieces();
    let machines = data.machines();

    let labels = BTreeSet::from_iter(args.label);
    let groups: Vec<Group> = args
        .group
        .iter()
        .map(|group| Group::parse(group, machines))
        .collect();
    for (&id, piece) in pieces {
        if let Some(for_) = &args.for_ {
            let (machine, machine_data) = for_.resolve(machines, &ctx)?;
            if !machine_data.in_group(machine, &piece.group) {
                continue;
            }
        }
        if !labels.is_subset(&piece.labels) {
            continue;
        }
        if !args.piece.is_empty()
            && !piece
                .piece
                .cli_piece()
                .is_some_and(|kind| args.piece.contains(&kind))
        {
            continue;
        }
        if !groups.is_empty() && !groups.contains(&piece.group) {
            continue;
        }

        if args.ids {
            writeln!(writer, "{}", print_id_raw(id))?;
        } else {
            writeln!(writer, "{}", piece.print(id, machines))?;
        }
    }

    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cli::add::add_internal;
    use crate::cli::add::tests::{add_util, add_util_comment, add_util_group, add_util_labels};
    use crate::cli::edit::edit;
    use crate::cli::machines::MachineRef;
    use crate::cli::undo::tests::undo_util;
    use crate::cli::{PieceRef, add, edit, machines};
    use crate::full_piece::FullPiece;
    use crate::group::Group;
    use crate::pieces::PieceEnum;
    use crate::pieces::conf::Conf;
    use crate::pieces::falconf_init::FalconfInit;
    use crate::pieces::gsettings::Gsettings;
    use crate::testing::TestEnv;
    use color_eyre::Result;
    use log::debug;
    use regex::Regex;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    #[test]
    fn test_list() -> Result<()> {
        let mut env = TestEnv::new(1)?;
        let address = env.remote.address.to_string();

        env.with(0, |f| {
            // Apt
            add_util(f, add::Piece::Apt, vec![String::from("cowsay")])?;
            // Apt-remove
            add_util(f, add::Piece::AptRemove, vec![String::from("cowsay")])?;
            // Command
            add_util(
                f,
                add::Piece::Command,
                vec![String::from("echo"), String::from("some text")],
            )?;
            // Command with undo
            add_util(
                f,
                add::Piece::Command,
                vec![String::from("echo"), String::from("some text")],
            )?;
            edit(
                TopLevelArgs::new_testing(f.clone(), true),
                edit::Args {
                    comment: None,
                    remove_comment: false,
                    piece: PieceRef::Last,
                    group: None,
                    undo: Some("echo I am undoing this piece".to_string()),
                    remove_undo: false,
                    move_after: None,
                    move_before: None,
                    label: vec![],
                    remove_label: vec![],
                },
            )?;
            // File
            let temp = TempDir::new()?;
            let test1 = temp.path().join("test1.txt");
            fs::write(&test1, b"test1")?;
            debug!("Created {test1:?}");
            add_util(f, add::Piece::File, vec![test1.display().to_string()])?;
            // Manual
            add_util(
                f,
                add::Piece::Manual,
                vec![String::from("some"), String::from("message")],
            )?;
            // Gsettings
            // Cannot use add_util as it will attempt to fetch the original value
            add_internal(
                &mut Installation::get(&TopLevelArgs::new_testing(f.to_path_buf(), true))?,
                &TopLevelArgs::new_testing(f.to_path_buf(), true),
                vec![(
                    FullPiece::new(
                        PieceEnum::Gsettings(Gsettings::new_with_original(
                            "org.gnome.desktop.interface".to_string(),
                            "cursor-theme".to_string(),
                            "blah".to_string(),
                            "old".to_string(),
                        )),
                        None,
                        Group::All,
                        BTreeSet::new(),
                    ),
                    false,
                )],
            )?;
            // Deb-get
            add_util(f, add::Piece::DebGet, vec![String::from("cowsay-2")])?;
            // Cargo-install
            add_util(f, add::Piece::CargoInstall, vec![String::from("cowsay")])?;
            // Uv-tool
            add_util(
                f,
                add::Piece::UvTool,
                vec![String::from("yt-dlp --from git+https://github.com/yt-dlp/yt-dlp.git")],
            )?;
            // Conf
            // Cannot use add_util as it will attempt to fetch the original value
            add_internal(
                &mut Installation::get(&TopLevelArgs::new_testing(f.to_path_buf(), true))?,
                &TopLevelArgs::new_testing(f.to_path_buf(), true),
                vec![(
                    FullPiece::new(
                        PieceEnum::Conf(Conf::new_with_original(
                            "/etc/something.conf".parse()?,
                            "Section".to_string(),
                            "cursor-theme".to_string(),
                            "blah".to_string(),
                            None,
                        )),
                        None,
                        Group::All,
                        BTreeSet::new(),
                    ),
                    false,
                )],
            )?;
            // Falconf init
            // Cannot use add_util as FalconfInit is not constructible from the cli
            add_internal(
                &mut Installation::get(&TopLevelArgs::new_testing(f.to_path_buf(), true))?,
                &TopLevelArgs::new_testing(f.to_path_buf(), true),
                vec![(
                    FullPiece::new(
                        PieceEnum::FalconfInit(FalconfInit::new(String::from(
                            "https://github.com/user/repo",
                        ))),
                        None,
                        Group::All,
                        BTreeSet::new(),
                    ),
                    false,
                )],
            )?;
            // With comment
            add_util_comment(
                f,
                add::Piece::Apt,
                vec![String::from("cowsay")],
                String::from("This is a comment!"),
            )?;
            // Undone & unused
            add_util(f, add::Piece::Apt, vec![String::from("cowsay")])?;
            undo_util(f, PieceRef::Last)?;
            // Machine group
            add_util_group(
                f,
                add::Piece::Apt,
                vec![String::from("cowsay")],
                "machine_0".to_string(),
            )?;
            // Custom group
            machines::edit::edit(
                TopLevelArgs::new_testing(f.to_path_buf(), true),
                machines::edit::Args::new_testing(MachineRef::This, "some_group".to_string()),
            )?;
            add_util_group(
                f,
                add::Piece::Apt,
                vec![String::from("cowsay")],
                "some_group".to_string(),
            )?;
            // With label
            add_util_labels(
                f,
                add::Piece::Apt,
                vec![String::from("cowsay")],
                vec!["some_label".to_string(), "some_other_label".to_string()],
            )?;

            let top_level_args = TopLevelArgs::new_testing(f.clone(), true);
            let args = Args {
                for_: None,
                ids: false,
                label: vec![],
                piece: vec![],
                group: vec![],
            };
            let mut writer = vec![];

            list(top_level_args, args, &mut writer)?;

            let id_re = Regex::new(r"[0-9a-fA-F]{8}").unwrap();
            let output = String::from_utf8(writer)?;
            debug!("Got:\n{output}");
            let output = output
                .lines()
                .map(|line| id_re.replace(line, "ID_WAS_HERE").to_string())
                .collect::<Vec<_>>()
                .join("\n");

            let expected = format!(
                "
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m falconf init {}\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt remove --autoremove cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m echo 'some text'\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m echo 'some text'\u{1b}[93m (undo: echo I am undoing this piece)\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m Tracking file at: {}\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m Manual action: some message\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m gsettings set org.gnome.desktop.interface cursor-theme blah\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m deb-get install cowsay-2\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m cargo install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m uv tool install yt-dlp --from git+https://github.com/yt-dlp/yt-dlp.git\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m In /etc/something.conf: [Section] cursor-theme=blah\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m falconf init https://github.com/user/repo\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m // This is a comment!\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[9m\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m\u{1b}[0m\u{1b}[9m \u{1b}[0m\u{1b}[9mapt install cowsay\u{1b}[0m\u{1b}[9m\u{1b}[93m\u{1b}[39m\u{1b}[0m\u{1b}[9m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[0m\u{1b}[9m\u{1b}[94m\u{1b}[39m\u{1b}[0m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m (unused)\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m (runs on: machine_0)\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m\u{1b}[39m\u{1b}[92m (runs on group: some_group)\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
\u{1b}[1m\u{1b}[35m[ID_WAS_HERE]\u{1b}[39m\u{1b}[0m apt install cowsay\u{1b}[93m\u{1b}[39m\u{1b}[2m\u{1b}[3m\u{1b}[0m\u{1b}[0m\u{1b}[94m (labels: some_label, some_other_label)\u{1b}[39m\u{1b}[92m\u{1b}[39m\u{1b}[96m\u{1b}[3m\u{1b}[0m\u{1b}[39m
",
                address,
                test1.display()
            );
            debug!("Expect:{expected}");
            debug!(
                "Got (raw):\n{}",
                format!("{output:?}").trim_matches('"').replace("\\n", "\n")
            );
            debug!(
                "Expect (raw):{}",
                format!("{expected:?}")
                    .trim_matches('"')
                    .replace("\\n", "\n")
            );

            assert_eq!(format!("\n{output}\n"), expected,);

            Ok(())
        })
    }

    fn edit_labels(f: &Path, label: &[&str], remove_label: &[&str]) -> Result<()> {
        edit(
            TopLevelArgs::new_testing(f.to_path_buf(), true),
            edit::Args {
                comment: None,
                remove_comment: false,
                piece: PieceRef::Last,
                group: None,
                undo: None,
                remove_undo: false,
                move_after: None,
                move_before: None,
                label: label.iter().map(|&l| l.to_owned()).collect(),
                remove_label: remove_label.iter().map(|&l| l.to_owned()).collect(),
            },
        )
    }

    fn count_with_labels(f: &Path, label: &[&str]) -> Result<usize> {
        let args = Args {
            for_: None,
            ids: true,
            label: label.iter().map(|&l| l.to_owned()).collect(),
            piece: vec![],
            group: vec![],
        };
        let mut writer = vec![];
        list(
            TopLevelArgs::new_testing(f.to_path_buf(), true),
            args,
            &mut writer,
        )?;
        Ok(String::from_utf8(writer)?.lines().count())
    }

    #[test]
    fn test_list_labels() -> Result<()> {
        let mut env = TestEnv::new(1)?;

        env.with(0, |f| {
            add_util_labels(
                f,
                add::Piece::Apt,
                vec![String::from("a")],
                vec![String::from("x")],
            )?;
            add_util_labels(
                f,
                add::Piece::Apt,
                vec![String::from("b")],
                vec![String::from("x"), String::from("y")],
            )?;
            add_util(f, add::Piece::Apt, vec![String::from("c")])?;

            // Including the falconf init piece
            assert_eq!(count_with_labels(f, &[])?, 4);
            assert_eq!(count_with_labels(f, &["x"])?, 2);
            assert_eq!(count_with_labels(f, &["x", "y"])?, 1);
            assert_eq!(count_with_labels(f, &["z"])?, 0);

            edit_labels(f, &["x", "z"], &[])?;
            assert_eq!(count_with_labels(f, &["x"])?, 3);
            assert_eq!(count_with_labels(f, &["z"])?, 1);

            edit_labels(f, &[], &["z"])?;
            assert_eq!(count_with_labels(f, &["z"])?, 0);
            assert_eq!(count_with_labels(f, &["x"])?, 3);

            assert!(edit_labels(f, &[], &["z"]).is_err());
            assert!(edit_labels(f, &["y"], &["y"]).is_err());
            assert_eq!(count_with_labels(f, &["y"])?, 1);

            Ok(())
        })
    }

    fn count_with_pieces(f: &Path, piece: &[add::Piece]) -> Result<usize> {
        let args = Args {
            for_: None,
            ids: true,
            label: vec![],
            piece: piece.to_vec(),
            group: vec![],
        };
        let mut writer = vec![];
        list(
            TopLevelArgs::new_testing(f.to_path_buf(), true),
            args,
            &mut writer,
        )?;
        Ok(String::from_utf8(writer)?.lines().count())
    }

    #[test]
    fn test_list_piece() -> Result<()> {
        let mut env = TestEnv::new(1)?;

        env.with(0, |f| {
            add_util(f, add::Piece::Apt, vec![String::from("a")])?;
            add_util(f, add::Piece::DebGet, vec![String::from("b")])?;
            add_util(f, add::Piece::DebGet, vec![String::from("c")])?;

            // Including the falconf init piece
            assert_eq!(count_with_pieces(f, &[])?, 4);
            assert_eq!(count_with_pieces(f, &[add::Piece::DebGet])?, 2);
            assert_eq!(
                count_with_pieces(f, &[add::Piece::Apt, add::Piece::DebGet])?,
                3
            );
            assert_eq!(count_with_pieces(f, &[add::Piece::Conf])?, 0);

            Ok(())
        })
    }

    fn count_with_groups(f: &Path, group: &[&str]) -> Result<usize> {
        let args = Args {
            for_: None,
            ids: true,
            label: vec![],
            piece: vec![],
            group: group.iter().map(|&g| g.to_owned()).collect(),
        };
        let mut writer = vec![];
        list(
            TopLevelArgs::new_testing(f.to_path_buf(), true),
            args,
            &mut writer,
        )?;
        Ok(String::from_utf8(writer)?.lines().count())
    }

    #[test]
    fn test_list_group() -> Result<()> {
        let mut env = TestEnv::new(1)?;

        env.with(0, |f| {
            add_util(f, add::Piece::Apt, vec![String::from("a")])?;
            add_util(f, add::Piece::Apt, vec![String::from("b")])?;
            undo_util(f, PieceRef::Last)?;
            add_util_group(
                f,
                add::Piece::Apt,
                vec![String::from("c")],
                "machine_0".to_string(),
            )?;
            machines::edit::edit(
                TopLevelArgs::new_testing(f.to_path_buf(), true),
                machines::edit::Args::new_testing(MachineRef::This, "some_group".to_string()),
            )?;
            add_util_group(
                f,
                add::Piece::Apt,
                vec![String::from("d")],
                "some_group".to_string(),
            )?;

            assert_eq!(count_with_groups(f, &[])?, 5);
            // Including the falconf init piece
            assert_eq!(count_with_groups(f, &["all"])?, 2);
            assert_eq!(count_with_groups(f, &["none"])?, 1);
            assert_eq!(count_with_groups(f, &["machine_0"])?, 1);
            assert_eq!(count_with_groups(f, &["some_group"])?, 1);
            assert_eq!(count_with_groups(f, &["none", "some_group"])?, 2);
            // A group without machines isn't an error
            assert_eq!(count_with_groups(f, &["other_group"])?, 0);

            Ok(())
        })
    }
}
