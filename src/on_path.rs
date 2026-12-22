//! "Add to PATH": so `enweave` can be typed in a terminal, from any folder,
//! without saying where Enweave is. Enweave is just a file the user put
//! somewhere, so when they want this, a link to it goes in `~/.local/bin`,
//! the folder of a user's own programs, which most distributions put on
//! the PATH.
//!
//! Only while the setting is on (`addToPath`; off by default): `sync`
//! makes the link when it's turned on, takes it away when it's turned
//! off, and when the user asks (Sync, or `enweave sync`: see
//! `ops::sync_preferences`), puts it back if it's gone, or points it at this copy of
//! Enweave if it was moved (as the update timer does: see `schedule`).
//! Opening the window only looks. A file there that isn't Enweave's is
//! never touched.

use std::io;
use std::path::{Path, PathBuf};

use gtk::glib;

use crate::system::home_relative;

/// `~/.local/bin`.
fn bin_folder() -> PathBuf {
    glib::home_dir().join(".local").join("bin")
}

/// `~/.local/bin/enweave`.
fn link_path() -> PathBuf {
    bin_folder().join(crate::APP_NAME)
}

/// What's at the link's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Nothing.
    Missing,
    /// A link to this copy of Enweave (or this copy itself, put there).
    Here,
    /// A link Enweave made, to a copy that isn't there any more, or
    /// another copy of Enweave.
    Elsewhere(PathBuf),
    /// Something else, which is left alone.
    Other,
}

/// The link as it is now, and whether its folder is on the PATH.
#[derive(Debug, Clone)]
pub struct Status {
    pub link: Link,
    pub link_path: PathBuf,
    pub on_path: bool,
}

pub fn status(state: &crate::state::State) -> Status {
    let program = crate::system::own_program(state).ok();
    let path = std::env::var_os("PATH").unwrap_or_default();
    status_of(&link_path(), program.as_deref(), &path)
}

fn status_of(link_path: &Path, program: Option<&Path>, path: &std::ffi::OsStr) -> Status {
    let folder = link_path.parent().unwrap_or(Path::new("/"));
    let on_path = std::env::split_paths(path).any(|dir| dir == folder);
    Status { link: link_at(link_path, program), link_path: link_path.to_path_buf(), on_path }
}

fn link_at(link_path: &Path, program: Option<&Path>) -> Link {
    let Ok(metadata) = link_path.symlink_metadata() else { return Link::Missing };
    let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if program.is_some_and(|program| same(link_path, program)) {
        return Link::Here;
    }
    if !metadata.is_symlink() {
        return Link::Other;
    }
    let Ok(target) = std::fs::read_link(link_path) else { return Link::Other };
    let target = link_path.parent().unwrap_or(Path::new("/")).join(target);
    // Enweave's own: one to nothing (what it linked to was moved or
    // deleted), or to a program called `enweave`.
    if !target.exists() || target.file_name().is_some_and(|name| name == crate::APP_NAME) {
        Link::Elsewhere(target)
    } else {
        Link::Other
    }
}

impl Status {
    /// What's wrong, if it's `wanted` (or still there, if it isn't).
    pub fn problem(&self, wanted: bool) -> Option<String> {
        let link = home_relative(&self.link_path);
        match (&self.link, wanted) {
            // (Enweave itself, put there by the user, is theirs to keep.)
            (Link::Here, false) if !self.is_link() => None,
            (Link::Here | Link::Elsewhere(_), false) => Some(format!("{link} is still there")),
            (_, false) => None,
            (Link::Missing, true) => Some(format!("{link} isn't there")),
            (Link::Elsewhere(target), true) if target.exists() => Some(format!("{link} runs another copy of Enweave, {}", home_relative(target))),
            (Link::Elsewhere(target), true) => Some(format!("{link} links to {}, which isn't there any more", home_relative(target))),
            (Link::Other, true) => Some(format!("{link} is already there, and isn't Enweave: move it away, and Enweave will put its own there")),
            (Link::Here, true) if !self.on_path => Some(format!(
                "{} isn't on your PATH yet: log out and back in (or add it to PATH in your shell's settings)",
                home_relative(self.link_path.parent().unwrap_or(Path::new("/")))
            )),
            (Link::Here, true) => None,
        }
    }

    fn is_link(&self) -> bool {
        self.link_path.symlink_metadata().is_ok_and(|m| m.is_symlink())
    }

    /// Whether `sync` can fix the `problem` (not someone else's file, nor
    /// the PATH).
    pub fn fixable(&self, wanted: bool) -> bool {
        match self.link {
            Link::Missing | Link::Elsewhere(_) => wanted,
            Link::Here => !wanted,
            Link::Other => false,
        }
    }

    /// One line, for Preferences and `enweave show`.
    pub fn summary(&self, wanted: bool) -> String {
        match self.problem(wanted) {
            Some(problem) => format!("Not working: {problem}"),
            None if !wanted => "Off: type Enweave's full path to use it in a terminal".into(),
            None => format!("On: {} runs Enweave", home_relative(&self.link_path)),
        }
    }
}

/// Make the link, or take it away, to match `wanted`. Does nothing if
/// it's already as wanted. Returns what changed, to tell the user, if
/// anything did; it's an error if it can't be done, or isn't working
/// after (`~/.local/bin` not on the PATH).
pub fn sync(state: &crate::state::State) -> Result<Option<String>, String> {
    // Tests change settings, but never the computer's PATH. (Nor does an
    // uninstalled Enweave: see `system::uninstalled`.)
    if cfg!(test) || crate::system::uninstalled() {
        return Ok(None);
    }
    let program = crate::system::own_program(state)?;
    sync_at(&link_path(), &program, state.add_to_path, &std::env::var_os("PATH").unwrap_or_default())
}

/// Take the link away, whatever Add to PATH says (it's left as it is, for
/// if Enweave's installed again): when Enweave is uninstalled. Only a link
/// Enweave made: Enweave itself, put there by the user, is theirs.
pub fn remove(state: &crate::state::State) -> Result<Option<String>, String> {
    if cfg!(test) {
        return Ok(None);
    }
    let program = crate::system::own_program(state)?;
    sync_at(&link_path(), &program, false, &std::env::var_os("PATH").unwrap_or_default())
}

fn sync_at(link_path: &Path, program: &Path, wanted: bool, path: &std::ffi::OsStr) -> Result<Option<String>, String> {
    let before = status_of(link_path, Some(program), path);
    let shown = home_relative(link_path);
    let failed = |e: io::Error| format!("Couldn't change {shown}: {e}");
    if !wanted {
        return match before.link {
            // Not a link to it: Enweave itself, put there by the user.
            Link::Here if !before.is_link() => Ok(None),
            Link::Here | Link::Elsewhere(_) => {
                std::fs::remove_file(link_path).map_err(failed)?;
                Ok(Some("enweave can no longer be typed in a terminal without its full path".into()))
            }
            Link::Missing | Link::Other => Ok(None),
        };
    }
    let change = match &before.link {
        Link::Here => None,
        Link::Other => return Err(before.problem(true).unwrap_or_default()),
        Link::Missing | Link::Elsewhere(_) => {
            if let Some(folder) = link_path.parent() {
                std::fs::create_dir_all(folder).map_err(failed)?;
            }
            // In its place at once: a new link, renamed over the old one.
            let new = link_path.with_file_name(format!(".{}.new", crate::APP_NAME));
            let _ = std::fs::remove_file(&new);
            std::os::unix::fs::symlink(program, &new).map_err(failed)?;
            std::fs::rename(&new, link_path).map_err(|e| {
                let _ = std::fs::remove_file(&new);
                failed(e)
            })?;
            Some(match &before.link {
                Link::Elsewhere(target) if target.exists() => format!("enweave now runs this copy of Enweave, not {}", home_relative(target)),
                Link::Elsewhere(target) => format!("enweave can be typed in a terminal again (it ran {}, which isn't there any more)", home_relative(target)),
                _ => "enweave can now be typed in a terminal, from any folder".into(),
            })
        }
    };
    // Not taken on trust: looked at again.
    match status_of(link_path, Some(program), path).problem(true) {
        // The link's made, but a terminal won't look for it there yet.
        Some(problem) if change.is_some() && matches!(status_of(link_path, Some(program), path).link, Link::Here) => {
            Err(format!("Made {shown}, a link to Enweave, but {problem}; then enweave can be typed in a terminal, from any folder"))
        }
        Some(problem) => Err(problem),
        None => Ok(change),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let thread = format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_alphanumeric(), "");
        let dir = std::env::temp_dir().join(format!("enweave-path-{}-{thread}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("apps")).unwrap();
        dir
    }

    #[test]
    fn the_link_is_made_mended_and_taken_away() {
        let dir = folder();
        let bin = dir.join("bin");
        let link = bin.join("enweave");
        let program = dir.join("apps/enweave");
        std::fs::write(&program, "").unwrap();
        let path = std::env::join_paths([Path::new("/usr/bin"), &bin]).unwrap();

        // Off, and nothing there: nothing to do.
        assert_eq!(sync_at(&link, &program, false, &path), Ok(None));
        assert_eq!(status_of(&link, Some(&program), &path).problem(false), None);

        // On: made, folder and all.
        assert!(sync_at(&link, &program, true, &path).unwrap().unwrap().contains("can now be typed"));
        assert_eq!(std::fs::read_link(&link).unwrap(), program);
        assert_eq!(sync_at(&link, &program, true, &path), Ok(None), "already there");

        // Gone: put back.
        std::fs::remove_file(&link).unwrap();
        assert!(status_of(&link, Some(&program), &path).problem(true).unwrap().contains("isn't there"));
        assert!(sync_at(&link, &program, true, &path).unwrap().unwrap().contains("can now be typed"));

        // Enweave moved: the link follows it.
        let moved = dir.join("apps/moved/enweave");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&program, &moved).unwrap();
        let message = sync_at(&link, &moved, true, &path).unwrap().unwrap();
        assert!(message.contains("isn't there any more"), "{message}");
        assert_eq!(std::fs::read_link(&link).unwrap(), moved);

        // Another copy of Enweave: this one, from now on.
        std::fs::write(&program, "").unwrap();
        assert!(sync_at(&link, &program, true, &path).unwrap().unwrap().contains("runs this copy"));
        assert_eq!(std::fs::read_link(&link).unwrap(), program);

        // Off: taken away.
        assert!(status_of(&link, Some(&program), &path).problem(false).unwrap().contains("still there"));
        assert!(sync_at(&link, &program, false, &path).unwrap().is_some());
        assert!(link.symlink_metadata().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn someone_elses_file_is_left_alone() {
        let dir = folder();
        let link = dir.join("bin/enweave");
        let program = dir.join("apps/enweave");
        std::fs::write(&program, "").unwrap();
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let path = std::env::join_paths([link.parent().unwrap()]).unwrap();

        // A program of the same name.
        std::fs::write(&link, "#!/bin/sh\n").unwrap();
        assert!(sync_at(&link, &program, true, &path).unwrap_err().contains("isn't Enweave"));
        assert_eq!(sync_at(&link, &program, false, &path), Ok(None));
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "#!/bin/sh\n");

        // A link to some other program.
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("/usr/bin/true", &link).unwrap();
        assert_eq!(status_of(&link, Some(&program), &path).link, Link::Other);
        assert!(sync_at(&link, &program, true, &path).is_err());
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("/usr/bin/true"));

        // Enweave itself, put there by the user: that's fine as it is.
        std::fs::remove_file(&link).unwrap();
        std::fs::rename(&program, &link).unwrap();
        assert_eq!(sync_at(&link, &link, true, &path), Ok(None));
        assert_eq!(sync_at(&link, &link, false, &path), Ok(None));
        assert!(link.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_says_when_the_folder_is_not_on_the_path() {
        let dir = folder();
        let link = dir.join("bin/enweave");
        let program = dir.join("apps/enweave");
        std::fs::write(&program, "").unwrap();
        let why = sync_at(&link, &program, true, std::ffi::OsStr::new("/usr/bin")).unwrap_err();
        assert!(why.starts_with("Made ") && why.contains("isn't on your PATH"), "{why}");
        // Made all the same: it works once the PATH has it.
        assert_eq!(std::fs::read_link(&link).unwrap(), program);
        let status = status_of(&link, Some(&program), std::ffi::OsStr::new("/usr/bin"));
        assert!(!status.fixable(true));
        assert!(status.summary(true).starts_with("Not working"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
