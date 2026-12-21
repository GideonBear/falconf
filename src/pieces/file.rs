use crate::cli::add;
use crate::execution_context::ExecutionContext;
use crate::logging::CommandExt as _;
use crate::piece::{Autodetect, Autodetectable, NonBulkPiece, Piece};
use crate::utils::{confirm, create_parent};
use color_eyre::Result;
use color_eyre::eyre::{OptionExt, WrapErr as _, eyre};
use log::{debug, info};
use serde::{Deserialize, Serialize};
use shell_words::quote;
use std::fmt::{Display, Formatter};
use std::fs;
use std::fs::{read_dir, remove_file, rename};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct File {
    /// The location the file should be linked to
    location: PathBuf,
    // TODO(med): Add hardlink support
    //  Check if hardlinks actually work when new versions of files are pulled with git.
    //  See the Trello thing
    // /// If the file should be a hardlink or symlink
    // hardlink: bool,
    // TODO(med): Add sudo support
    // /// If the file should be created as root
    // sudo: bool,
    /// What the file should look like before the operation if it exists
    expected_previous_content: Option<String>,
}

impl Piece for File {
    fn seed(&self, ctx: &ExecutionContext) -> Result<(String, bool, Option<String>)> {
        let target = self.target_file(ctx);
        let content = fs::read_to_string(&target)?;
        if content.contains("EOF") {
            // TODO(low)
            return Err(eyre!("File contains 'EOF' which seed can't handle yet"));
        }
        let path = quote(self.location.to_str().ok_or_eyre("Non-unicode path")?);
        Ok((
            format!("set -o noclobber && cat <<'EOF' > {path}\n{content}\nEOF"),
            true,
            Some(format!(
                "rm -rf {path} && ln {} {path} --symbolic",
                quote(target.to_str().ok_or_eyre("Non-unicode path")?)
            )),
        ))
    }
}

impl Autodetectable for File {
    fn autodetect(command: &[&str]) -> Result<Autodetect<Self>> {
        match command {
            ["ln", ..] => Ok(Autodetect::Unknown("ln")),
            [path] if Path::new(path).exists() => Err(eyre!(
                "Refusing to add command piece which is also a valid path. \
                    Please use -f if you meant to add a file, or -c to explicitly add a command."
            )),
            _ => Ok(Autodetect::NotMatched),
        }
    }
}

impl NonBulkPiece for File {
    fn execute(&mut self, ctx: &ExecutionContext) -> Result<()> {
        let target_file = self.target_file(ctx);

        if !target_file.exists() {
            // TODO(low): possibly do this better
            info!("Repo (target) file doesn't exist, assuming this is newly added");
            debug!(
                "Moving the file into the repo: {} to {}",
                self.location.display(),
                target_file.display()
            );
            create_parent(&target_file)?;
            rename(&self.location, &target_file).wrap_err("Failed to move file into repo")?;
            if target_file.is_dir() && read_dir(&target_file)?.next().is_none() {
                fs::File::create(target_file.join(".falconfkeep"))?;
            }
        }

        if self.location.exists() {
            if self.location.is_symlink() {
                return Err(eyre!("File already exists and is a symlink."));
            }

            // TODO(test): test expected content etc. Test all this logic.
            if let Some(expected_previous_content) = &self.expected_previous_content {
                let actual_content = std::fs::read_to_string(&self.location)?;
                if actual_content != *expected_previous_content {
                    return Err(eyre!(
                        "File already exists and has different content than expected. Expected content: '{expected_previous_content}', actual content: '{actual_content}'."
                    ));
                }
                info!("File already exists but has expected content; overwriting.");
            } else {
                let diff = Command::new("diff")
                    .arg(&target_file)
                    .arg(&self.location)
                    .output_fallible()?;

                #[expect(clippy::collapsible_else_if)] // Clearer this way
                if diff.status.success() {
                    info!("File already exists but is identical; overwriting.");
                } else {
                    if confirm(&format!(
                        "File already exists and is different. Diff between the repo content and actual content:\n{}\nConsider adding an expected content string to the file to prevent this from happening in the future.\nDo you want to overwrite the file?",
                        String::from_utf8_lossy(&diff.stdout)
                    ))? {
                        info!("Overwriting file according to user input.");
                        debug!("Removing file");
                        remove_file(&self.location).wrap_err("Failed to remove file.")?;
                    } else {
                        return Err(eyre!("Aborted"));
                    }
                }
            }
        } else if let Some(expected_previous_content) = &self.expected_previous_content {
            return Err(eyre!(
                "File was expected to exist and have content, but it doesn't exist. Expected content: '{expected_previous_content}'."
            ));
        }

        create_parent(&self.location)?;

        Command::new("ln")
            .arg(target_file)
            .arg(&self.location)
            .arg("--symbolic")
            .status_checked()?;
        Ok(())
    }

    fn undo(&mut self, _ctx: &ExecutionContext) -> Result<()> {
        if !self.location.is_symlink() {
            return Err(eyre!("File is not a symlink."));
        }
        remove_file(&self.location).wrap_err("Failed to remove file as part of undo")
    }
}

impl File {
    /// Return the file's location in the file dir; the target of the symlink
    fn target_file(&self, ctx: &ExecutionContext) -> PathBuf {
        ctx.file_dir.join(self.relative_location())
    }

    /// Return the file's location relative to /; the target of the symlink relative to the file dir
    pub fn relative_location(&self) -> &Path {
        #[expect(clippy::missing_panics_doc, reason = "illegal configuration")]
        self.location
            .strip_prefix("/").expect("Invalid file location (no leading slash). Unreachable, we checked for this at construction time.")
    }

    pub fn from_cli(args: &add::Args) -> Result<Self> {
        if args.value.len() != 1 {
            return Err(eyre!(
                "Expected a singular value (file location) for 'file' piece, got '{:?}'.",
                args.value
            ));
        }

        let location = args.value[0].clone();
        // TODO(low): This does resolve symlinks, is that okay?
        let location = std::fs::canonicalize(&location).wrap_err_with(|| {
            format!("Failed to canonicalize file '{location}'. Does it exist?")
        })?;

        if !location.starts_with(PathBuf::from("/")) {
            return Err(eyre!(
                "File location must be an absolute path (starting with '/'), got '{location:?}'. Unreachable because we just canonicalized it."
            ));
        }

        Ok(Self {
            location,
            expected_previous_content: None,
        })
    }
}

impl Display for File {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tracking file at: {}", self.location.display())
    }
}

// File is mostly tested in sync
#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::add::tests::add_util_no_test_run;
    use crate::cli::sync::sync;
    use crate::cli::{TopLevelArgs, sync};
    use crate::testing::TestEnv;
    use color_eyre::eyre::OptionExt;
    use std::fs::create_dir;
    use std::{fs, io};

    #[test]
    fn test_file_dir() -> Result<()> {
        let mut env = TestEnv::new(2)?;
        let test_d = env.fs.join("dir");

        env.with(0, |f| {
            create_dir(&test_d)?;
            fs::write(test_d.join("test_1"), b"test_1_content")?;
            fs::write(test_d.join("test_2"), b"test_2_content")?;

            let test_d_s = test_d.to_str().ok_or_eyre("Invalid path")?.to_string();
            add_util_no_test_run(f, crate::cli::add::Piece::File, vec![test_d_s])?;

            assert!(test_d.join("test_1").is_file());
            Ok(())
        })?;

        env.with(1, |f| {
            // Another machine, the dir doesn't exist yet
            assert!(!test_d.exists());

            let top_level_args = TopLevelArgs::new_testing(f.clone(), false);
            sync(top_level_args, sync::Args {})?;

            // After syncing, the dir is created
            assert_eq!(fs::read_to_string(test_d.join("test_1"))?, "test_1_content");
            assert_eq!(fs::read_to_string(test_d.join("test_2"))?, "test_2_content");
            Ok(())
        })?;

        Ok(())
    }

    #[test]
    fn test_empty_dir() -> Result<()> {
        let mut env = TestEnv::new(2)?;
        let test_d = env.fs.join("dir");

        env.with(0, |f| {
            create_dir(&test_d)?;

            let test_d_s = test_d.to_str().ok_or_eyre("Invalid path")?.to_string();
            add_util_no_test_run(f, crate::cli::add::Piece::File, vec![test_d_s])?;
            Ok(())
        })?;

        env.with(1, |f| {
            let top_level_args = TopLevelArgs::new_testing(f.clone(), false);
            let args = sync::Args {};
            sync(top_level_args, args)?;

            // After syncing, the dir is created
            assert!(test_d.exists());
            // TODO(low): it would be nice if there is no .falconfkeep in it
            assert_eq!(
                read_dir(&test_d)?
                    .map(|d| d.map(|d| d.path()))
                    .collect::<io::Result<Vec<_>>>()?,
                vec![test_d.join(".falconfkeep")]
            );
            Ok(())
        })?;

        Ok(())
    }
}
