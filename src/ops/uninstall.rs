//! Uninstalling Enweave: taking away everything it put on the computer,
//! but what the user chooses to keep (see `Keep`). Enweave itself, the
//! timer that updates apps in the background, the link in `~/.local/bin`
//! and its cache always go. Folders go to the Trash, as removing an app's
//! does, so nothing's lost by a wrong choice.

use super::*;

/// What's kept when Enweave is uninstalled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    /// The apps' folders (their versions and data), and the library
    /// folder they're in. Else each goes to the Trash.
    pub library: bool,
    /// The apps' launcher entries, so they still start from the app menu
    /// (only with `library`: they'd start nothing without it).
    pub launchers: bool,
    /// Enweave's records (`~/.local/share/enweave`): its settings, the
    /// list of apps, and the update log, for if it's installed again.
    pub records: bool,
}

impl Keep {
    /// Leave nothing of Enweave's.
    pub const NOTHING: Keep = Keep { library: false, launchers: false, records: false };

    /// What's kept, and what goes, as a list to show before it's done.
    pub fn summary(self, state: &State) -> Vec<String> {
        let library = home_relative(&state.defaults.library_location);
        let apps = state.apps.iter().filter(|app| crate::system::own_app(state).is_none_or(|own| own.name != app.name)).count();
        let elsewhere = state.apps.iter().filter(|app| app.overrides.library_location.is_some()).count();
        let elsewhere = match elsewhere {
            0 => String::new(),
            n => format!(" ({n} kept elsewhere)"),
        };
        let apps = match apps {
            1 => format!("1 app{elsewhere}"),
            n => format!("{n} apps{elsewhere}"),
        };
        let records = home_relative(state::file_path().parent().unwrap_or(Path::new("/")));
        vec![
            "Removed: Enweave itself, updating in the background, the enweave command and Enweave's cache".to_string(),
            match (self.library, self.launchers) {
                (true, true) => format!("Kept: {library}, with {apps}, still in the app launcher (they won't be updated)"),
                (true, false) => format!("Kept: {library}, with {apps}; taken out of the app launcher"),
                (false, _) => format!("Moved to the Trash: {library}, with {apps}, their versions and their data"),
            },
            match self.records {
                true => format!("Kept: {records}, Enweave's settings, list of apps and update log"),
                false => format!("Moved to the Trash: {records}, Enweave's settings, list of apps and update log"),
            },
        ]
    }
}

/// Uninstall Enweave, keeping what `keep` says. Enweave should quit right
/// after, writing nothing more (see `system::mark_uninstalled`, which the
/// caller marks: tests uninstall too, in a process that carries on).
pub fn uninstall(store: &Store, keep: Keep) -> Result<Done, String> {
    if store.installing.get() > 0 {
        return Err("Enweave is busy adding, updating or moving apps: uninstall it once that's done".into());
    }
    let state = &mut *store.state.borrow_mut();
    let mut done = Done::new("Enweave is uninstalled");
    let mut said: Vec<String> = Vec::new();

    // The timer and the link first, while they can still be told to be
    // Enweave's: they run the Enweave installed in the library.
    match crate::schedule::remove(state) {
        Ok(Some(change)) => said.push(change),
        Ok(None) => {}
        Err(why) => done.problems.push(format!("Couldn't stop updating in the background: {why}")),
    }
    match crate::on_path::remove(state) {
        Ok(Some(change)) => said.push(change),
        Ok(None) => {}
        Err(why) => done.problems.push(why),
    }

    // Enweave itself, as installed in the library. (Running from it is
    // fine: it's still running until it quits.)
    let mut own_folder = None;
    if let Some(own) = crate::system::own_app(state).map(|app| app.name.clone()) {
        own_folder = trash_app(state, &own, &mut done);
        if let Some(folder) = &own_folder {
            said.push(format!("Enweave itself ({}) is in the Trash", home_relative(folder)));
        }
    }
    // A copy run from somewhere else (a release unpacked in Downloads, say)
    // is the user's: that's theirs to delete.
    if let Ok(this) = crate::system::this_program()
        && !own_folder.as_ref().is_some_and(|folder| this.starts_with(folder))
        && !cfg!(test)
    {
        said.push(format!("This copy of Enweave, {}, is left as it is: delete it once it's closed", home_relative(&this)));
    }

    // Its apps.
    let names: Vec<String> = state.apps.iter().map(|app| app.name.clone()).collect();
    if !keep.library {
        let library = state.defaults.library_location.clone();
        let count = names.len();
        for name in names {
            trash_app(state, &name, &mut done);
        }
        said.push(match count {
            0 => "There were no apps in the library".into(),
            1 => "Its app, with its versions and data, is in the Trash".into(),
            n => format!("Its {n} apps, with their versions and data, are in the Trash"),
        });
        // The library folder too, once it's empty: anything else in it
        // wasn't Enweave's to take.
        match std::fs::remove_dir(&library) {
            Ok(()) => said.push(format!("{} is removed", home_relative(&library))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => said.push(format!("{} is left: it has files in it that Enweave didn't add", home_relative(&library))),
        }
    } else if !keep.launchers {
        for app in &mut state.apps {
            app.desktop_entry = false;
        }
        said.push("Its apps are out of the app launcher, and stay in the library folder".into());
    } else if !names.is_empty() {
        said.push("Its apps stay in the library folder and the app launcher, without updates".into());
    }
    // The launcher entries of the apps that went, or are out of it.
    done.problems.extend(crate::desktop_entry::sync(state).problems);

    // Its records.
    let records = state::file_path().parent().map(Path::to_path_buf);
    match (keep.records, records) {
        (true, _) => {
            if let Some(problem) = state.save_problem() {
                done.problems.push(problem);
            }
        }
        (false, Some(records)) => match files::trash(&records) {
            Ok(()) => said.push(format!("Its records ({}) are in the Trash", home_relative(&records))),
            Err(e) => done.problems.push(format!("Couldn't move {} to the Trash: {}", home_relative(&records), e.message())),
        },
        (false, None) => {}
    }

    // Its cache: downloads, and its icon. (Not in tests: it's the real one.)
    let cache = glib::user_cache_dir().join(crate::APP_NAME);
    if !cfg!(test)
        && let Err(e) = std::fs::remove_dir_all(&cache)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        done.problems.push(format!("Couldn't delete {}: {e}", home_relative(&cache)));
    }

    for line in said {
        done.message += &format!("\n{line}");
    }
    Ok(done)
}

/// Take an app out of the library, moving its folder to the Trash (and
/// saying so in `done` if it can't be). Returns its folder, if it went.
fn trash_app(state: &mut State, name: &str, done: &mut Done) -> Option<PathBuf> {
    let app = state.app(name)?;
    done.problems.extend(crate::desktop_entry::trash(&crate::desktop_entry::going_with(state, app)));
    let Some(folder) = state.remove_app(name) else {
        // (A name that isn't safe as a folder name: it goes all the same.)
        state.apps.retain(|app| app.name != name);
        return None;
    };
    match files::trash(&folder) {
        Ok(()) => Some(folder),
        Err(e) => {
            done.problems.push(format!("Couldn't move {} to the Trash: {}", home_relative(&folder), e.message()));
            None
        }
    }
}
