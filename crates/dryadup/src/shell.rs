//! Putting `bin/` on the user's `PATH`.
//!
//! `dryadup` writes one small script (`<home>/env`) that adds `bin/` to `PATH`
//! when it is not there already, and one line in the shell's profile that runs
//! it. The line sits between markers so it can be recognised, replaced and
//! removed without touching anything else in the file.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::io;
use crate::{Error, Home};

const BEGIN: &str = "# >>> dryadup >>>";
const END: &str = "# <<< dryadup <<<";

/// A family of shells that share a syntax and profile files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// bash.
    Bash,
    /// zsh.
    Zsh,
    /// fish.
    Fish,
    /// Any other POSIX shell.
    Sh,
}

impl Shell {
    /// The shell `$SHELL` names (a path such as `/usr/bin/zsh`).
    pub fn detect(shell: Option<&str>) -> Self {
        let name = shell.and_then(|path| path.rsplit('/').next()).unwrap_or("");
        match name {
            "bash" => Self::Bash,
            "zsh" => Self::Zsh,
            "fish" => Self::Fish,
            _ => Self::Sh,
        }
    }

    /// The shell called `name` on the command line.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "fish" => Some(Self::Fish),
            "sh" => Some(Self::Sh),
            _ => None,
        }
    }

    /// Profile files that get the line, relative to the user's home. A file
    /// is created if it does not exist.
    fn profiles(self) -> &'static [&'static str] {
        match self {
            Self::Bash => &[".bashrc", ".profile"],
            Self::Zsh => &[".zshenv"],
            Self::Fish => &[".config/fish/conf.d/dryadup.fish"],
            Self::Sh => &[".profile"],
        }
    }

    /// The setup script's file name inside the Oak home.
    fn script_name(self) -> &'static str {
        match self {
            Self::Fish => "env.fish",
            _ => "env",
        }
    }
}

/// Quotes `text` for a POSIX shell.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The script that puts `bin` on `PATH` (once) in `shell`.
pub fn env_script(shell: Shell, bin: &Path) -> String {
    let bin = bin.display().to_string();
    match shell {
        Shell::Fish => format!(
            "# Added by dryadup.\nif not contains -- {q} $PATH\n    set -gx PATH {q} $PATH\nend\n",
            q = quote(&bin)
        ),
        _ => format!(
            "#!/bin/sh\n# Added by dryadup.\ncase \":${{PATH}}:\" in\n    *:{q}:*) ;;\n    *) export PATH={q}\":$PATH\" ;;\nesac\n",
            q = quote(&bin)
        ),
    }
}

/// The lines added to a profile: run the setup script.
fn block(shell: Shell, script: &Path) -> String {
    let run = match shell {
        Shell::Fish => format!("source {}", quote(&script.display().to_string())),
        _ => format!(". {}", quote(&script.display().to_string())),
    };
    format!("{BEGIN}\n{run}\n{END}\n")
}

/// `text` with the dryadup block removed, if there was one.
fn without_block(text: &str) -> String {
    let (Some(start), Some(end)) = (text.find(BEGIN), text.find(END)) else {
        return text.to_owned();
    };
    match end < start {
        true => text.to_owned(),
        false => {
            let tail = &text[end + END.len()..];
            let head = &text[..start];
            // The blank line that separated the block from what came before
            // goes with it.
            let head = match head.ends_with("\n\n") {
                true => &head[..head.len() - 1],
                false => head,
            };
            format!("{head}{}", tail.strip_prefix('\n').unwrap_or(tail))
        }
    }
}

/// `text` with exactly one up-to-date block at the end.
fn with_block(text: &str, block: &str) -> String {
    let mut clean = without_block(text);
    if !clean.is_empty() && !clean.ends_with('\n') {
        clean.push('\n');
    }
    if !clean.is_empty() {
        clean.push('\n');
    }
    clean.push_str(block);
    clean
}

/// What happened to one profile file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileChange {
    /// The file.
    pub path: PathBuf,
    /// It was written (false: it already said the right thing).
    pub changed: bool,
}

fn rewrite(path: &Path, edit: impl Fn(&str) -> String) -> Result<ProfileChange, Error> {
    let before = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(io(path)(error)),
    };
    let after = edit(&before);
    let changed = after != before;
    if changed {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io(parent))?;
        }
        fs::write(path, after).map_err(io(path))?;
    }
    Ok(ProfileChange {
        path: path.to_owned(),
        changed,
    })
}

/// Writes the setup script and adds the line to the profiles of `shell`,
/// which live below `user_home`.
pub fn enable(home: &Home, shell: Shell, user_home: &Path) -> Result<Vec<ProfileChange>, Error> {
    let script = home.root().join(shell.script_name());
    fs::create_dir_all(home.root()).map_err(io(home.root()))?;
    fs::write(&script, env_script(shell, &home.bin())).map_err(io(&script))?;
    let block = block(shell, &script);
    shell
        .profiles()
        .iter()
        .map(|relative| rewrite(&user_home.join(relative), |text| with_block(text, &block)))
        .collect()
}

/// Takes the line out of the profiles of `shell` again.
pub fn disable(shell: Shell, user_home: &Path) -> Result<Vec<ProfileChange>, Error> {
    shell
        .profiles()
        .iter()
        .map(|relative| user_home.join(relative))
        .filter(|path| path.exists())
        .map(|path| rewrite(&path, without_block))
        .collect()
}

/// Whether `bin` is one of the directories of `path_var`.
pub fn on_path(path_var: &str, bin: &Path) -> bool {
    std::env::split_paths(path_var).any(|dir| dir == bin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_comes_from_the_name_of_the_shell_program() {
        let cases = [
            (Some("/usr/bin/zsh"), Shell::Zsh),
            (Some("/bin/bash"), Shell::Bash),
            (Some("/usr/local/bin/fish"), Shell::Fish),
            (Some("/bin/dash"), Shell::Sh),
            (Some(""), Shell::Sh),
            (None, Shell::Sh),
        ];
        for (shell, expected) in cases {
            assert_eq!(Shell::detect(shell), expected, "{shell:?}");
        }
        for name in ["bash", "zsh", "fish", "sh"] {
            assert!(Shell::parse(name).is_some());
        }
        assert_eq!(Shell::parse("powershell"), None);
    }

    #[test]
    fn the_script_adds_bin_once_and_survives_awkward_paths() {
        let posix = env_script(Shell::Bash, Path::new("/home/it's me/.dryad/bin"));
        assert!(posix.contains("case \":${PATH}:\" in"));
        assert!(posix.contains(r"'/home/it'\''s me/.dryad/bin'"), "{posix}");
        let fish = env_script(Shell::Fish, Path::new("/home/a/.dryad/bin"));
        assert!(fish.contains("if not contains -- '/home/a/.dryad/bin' $PATH"));
        assert!(fish.contains("set -gx PATH"));
    }

    #[test]
    fn the_script_really_changes_path_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("a b").join("bin");
        let script = dir.path().join("env");
        fs::write(&script, env_script(Shell::Sh, &bin)).unwrap();
        let run = |start: &str| {
            let output = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!(
                    ". '{}'; . '{}'; printf %s \"$PATH\"",
                    script.display(),
                    script.display()
                ))
                .env("PATH", start)
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()
        };
        let path = run("/usr/bin:/bin");
        assert_eq!(path, format!("{}:/usr/bin:/bin", bin.display()));
        assert_eq!(path.matches("a b").count(), 1);
    }

    #[test]
    fn the_block_is_added_replaced_and_removed_without_touching_the_rest() {
        let block = block(Shell::Bash, Path::new("/h/.dryad/env"));
        let original = "export A=1\n# my stuff\nalias x=y\n";
        let added = with_block(original, &block);
        assert!(added.starts_with(original));
        assert!(added.ends_with(&block));
        assert_eq!(
            with_block(&added, &block),
            added,
            "adding twice changes nothing"
        );
        let moved = block.replace("/h/", "/z/");
        let replaced = with_block(&added, &moved);
        assert_eq!(replaced.matches(BEGIN).count(), 1);
        assert!(replaced.contains("/z/.dryad/env") && !replaced.contains("/h/.dryad/env"));
        assert_eq!(without_block(&added).trim_end(), original.trim_end());
        assert_eq!(without_block(original), original);
    }

    #[test]
    fn a_profile_without_a_trailing_newline_or_empty_still_gets_a_clean_block() {
        let block = block(Shell::Sh, Path::new("/e"));
        assert_eq!(with_block("", &block), block);
        assert_eq!(
            with_block("export A=1", &block),
            format!("export A=1\n\n{block}")
        );
        // Markers in the wrong order are not a block.
        let broken = format!("{END}\nkeep\n{BEGIN}\n");
        assert_eq!(without_block(&broken), broken);
    }

    #[test]
    fn enabling_writes_the_script_and_every_profile_and_is_repeatable() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user");
        fs::create_dir_all(&user).unwrap();
        fs::write(user.join(".bashrc"), "export KEEP=1\n").unwrap();
        let home = Home::new(dir.path().join("dryad"));

        let first = enable(&home, Shell::Bash, &user).unwrap();
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|change| change.changed));
        assert!(fs::read_to_string(user.join(".bashrc"))
            .unwrap()
            .starts_with("export KEEP=1\n"));
        assert!(fs::read_to_string(user.join(".profile"))
            .unwrap()
            .contains(BEGIN));
        assert!(home.root().join("env").is_file());

        let second = enable(&home, Shell::Bash, &user).unwrap();
        assert!(second.iter().all(|change| !change.changed));

        let removed = disable(Shell::Bash, &user).unwrap();
        assert!(removed.iter().all(|change| change.changed));
        assert_eq!(
            fs::read_to_string(user.join(".bashrc")).unwrap().trim_end(),
            "export KEEP=1"
        );
        assert!(!fs::read_to_string(user.join(".profile"))
            .unwrap()
            .contains(BEGIN));
        assert!(disable(Shell::Bash, &user)
            .unwrap()
            .iter()
            .all(|change| !change.changed));
    }

    #[test]
    fn fish_gets_its_own_script_and_config_file() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("dryad"));
        enable(&home, Shell::Fish, dir.path()).unwrap();
        assert!(home.root().join("env.fish").is_file());
        let conf = fs::read_to_string(dir.path().join(".config/fish/conf.d/dryadup.fish")).unwrap();
        assert!(
            conf.contains("source '") && conf.contains("env.fish"),
            "{conf}"
        );
        assert!(
            disable(Shell::Zsh, dir.path()).unwrap().is_empty(),
            "no zsh profile exists"
        );
    }

    #[test]
    fn an_unreadable_profile_is_an_error_not_a_silent_skip() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".profile")).unwrap();
        let home = Home::new(dir.path().join("dryad"));
        assert!(matches!(
            enable(&home, Shell::Sh, dir.path()),
            Err(Error::Io { .. })
        ));
    }

    #[test]
    fn path_membership_is_by_whole_directory() {
        let bin = Path::new("/h/.dryad/bin");
        assert!(on_path("/usr/bin:/h/.dryad/bin:/bin", bin));
        assert!(!on_path("/usr/bin:/h/.dryad/bin2", bin));
        assert!(!on_path("", bin));
    }
}
