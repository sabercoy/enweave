//! The command line: `enweave <command>` changes the library without the
//! window (`enweave remove Foo`, say); plain `enweave` opens the window.
//!
//! Enweave runs once per session (GApplication's single instance): a
//! command typed while the window is open is handed to the window's
//! process and carried out there, so only one process ever changes
//! `enweave.json`, and the window shows the change. What the command
//! prints still appears on the terminal it was typed in, and the process
//! started there exits with the command's status.
//!
//! The arguments are first checked in the process they were typed into
//! ([`prepare`]): that one has the terminal, so it prints help and
//! mistakes, and asks before removing an app.

// Shared by the modules below, which each start with `use super::*`.
use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

use adw::prelude::*;
use clap::{Parser, Subcommand};
use gtk::{gio, glib};

use crate::releases::{self, Found};
use crate::state::{CORE, AddAction, LibraryLayout, Outcome, RunIn, State, Target, AutoUpdate, VersionLimit};
use crate::scan::Unknown;
use crate::{Shared, app_page, inspect, ops};

mod out;
mod report;
mod slow;

use out::*;
use report::*;
use slow::*;

#[derive(Parser)]
#[command(name = crate::APP_NAME, version, about = "A library of AppImages, programs and scripts. With no command, opens its window.")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List the apps in the library
    List {
        /// Print each app's entry in enweave.json, as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove an app, moving its folder (all its versions, and its data) to
    /// the Trash; or, given a version, just that version
    Remove {
        app: String,
        version: Option<String>,
        /// Don't ask before removing an app
        #[arg(short, long)]
        yes: bool,
    },
    /// Rename an app, and its folder to match
    Rename { app: String, new_name: String },
    /// Pin a version of an app: it's the one that runs, even once newer ones are added
    Pin { app: String, version: String },
    /// Unpin an app, so its newest version runs
    Unpin { app: String },
    /// Add a program to the library, as a new app or a new version of one:
    /// one or more files (one of them the program, the rest going beside
    /// it in the version's folder), or a folder with the program in it,
    /// with what the Add to Library form would suggest, unless told
    /// otherwise. Or a recipe, on its own: its app's latest release is
    /// downloaded and added as a new app, with the recipe's details (one
    /// recipe at a time)
    Add {
        /// The program and the files that go with it, a folder, or a recipe
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Add it as a new version of this app (otherwise, as a new app)
        #[arg(long, value_name = "APP")]
        to: Option<String>,
        /// Keep the new app in this folder (another drive, say), instead of
        /// the library folder
        #[arg(long, value_name = "FOLDER", conflicts_with = "to")]
        folder: Option<PathBuf>,
        /// Add it to --folder even if programs can't run from there
        #[arg(long, requires = "folder")]
        anyway: bool,
        /// The app's name (otherwise, from the program's file, or the folder)
        #[arg(long, conflicts_with = "to")]
        name: Option<String>,
        /// The version's name (otherwise, from the program's file, or the folder)
        #[arg(long)]
        version: Option<String>,
        /// With several programs: the app's, as a path within the version's
        /// folder (e.g. bin/app)
        #[arg(long)]
        program: Option<String>,
        /// Its repository (on GitHub, or a Gitea or Forgejo site such as
        /// Codeberg), an update feed (a …-linux.yml address) or a zsync file
        /// (a ….zsync address), for updates
        #[arg(long)]
        source: Option<String>,
        /// Which of a release's files is the app's, with * for the version
        /// (e.g. "foo-*-x86_64.AppImage")
        #[arg(long)]
        pattern: Option<String>,
        /// Move it into the library (otherwise, as Preferences say)
        #[arg(long = "move", conflicts_with = "copy")]
        move_: bool,
        /// Copy it into the library (otherwise, as Preferences say)
        #[arg(long)]
        copy: bool,
        /// Unpack an AppImage into its version's folder, to run without FUSE
        /// (otherwise, only if it can't run here as it is, or its app's are)
        #[arg(long, conflicts_with = "no_unpack")]
        unpack: bool,
        /// Add an AppImage as it is, not unpacked
        #[arg(long)]
        no_unpack: bool,
    },
    /// Check apps (with none given, every one that can be) for a newer
    /// release, without installing it
    Check { apps: Vec<String> },
    /// Show the library's settings, or an app's details and options
    Show {
        app: Option<String>,
        /// Print the app's recipe instead, to share: anyone can add the app
        /// from it (as Export Recipe… saves it)
        #[arg(long, requires = "app")]
        recipe: bool,
    },
    /// Change one of the library's settings, or one of an app's options
    #[command(after_help = SETTINGS_HELP)]
    Set {
        /// [APP] SETTING VALUE
        #[arg(num_args = 2..=3, required = true, allow_hyphen_values = true, value_names = ["APP", "SETTING", "VALUE"])]
        args: Vec<String>,
    },
    /// Start an app, as its Launch button does
    Launch {
        app: String,
        /// Passed on to the app, right after its program
        #[arg(last = true)]
        args: Vec<String>,
        /// The same, as handed on (see `prepare`)
        #[arg(long = "arg", hide = true, allow_hyphen_values = true)]
        handed_on: Vec<String>,
    },
    /// Move an app's folder into another folder (another drive, say), or
    /// back into the library folder
    Move {
        app: String,
        #[arg(required_unless_present = "library")]
        folder: Option<PathBuf>,
        /// Back into the library folder
        #[arg(long, conflicts_with = "folder")]
        library: bool,
        /// Move it even where programs can't run
        #[arg(long)]
        anyway: bool,
    },
    /// Make another folder the library folder, and move the apps in the
    /// current one there (not those kept elsewhere)
    MoveLibrary {
        folder: PathBuf,
        /// Move them even where programs can't run
        #[arg(long)]
        anyway: bool,
    },
    /// Install the latest release of apps (with none given, every one that
    /// can be checked)
    Update {
        apps: Vec<String>,
        /// Only the apps due by their Auto update setting, saying only what
        /// was installed or went wrong: what the timer that updates apps in
        /// the background runs, every hour
        #[arg(long, conflicts_with = "apps")]
        scheduled: bool,
    },
    /// Show every attempt to check for or install an update, oldest first
    Log {
        /// Only this app's
        app: Option<String>,
        /// Only the attempts that failed
        #[arg(long)]
        failed: bool,
    },
    /// Compare the library folder with the library: report missing files,
    /// and files in the folder that aren't in the library
    Rescan {
        /// Add the files that aren't in the library, where they are
        #[arg(long)]
        add: bool,
    },
    /// Bring the system in sync with the Auto update and Add to PATH
    /// preferences: set up (or take away) the timer that updates apps in
    /// the background, and the link that lets enweave be typed in a
    /// terminal. Needed after moving Enweave, say: enweave show says when
    Sync,
    /// Install this Enweave in its library, as an app like the others: in
    /// the app launcher, with its icon. (Or, run from a newer release, add
    /// it as a new version of the one installed.)
    Install {
        /// Make this the library folder (only while the library is empty)
        #[arg(long, value_name = "FOLDER")]
        folder: Option<PathBuf>,
    },
    /// Uninstall Enweave: Enweave itself, updating in the background, the
    /// enweave command and its cache go. Your apps, their launcher entries
    /// and Enweave's records are kept, unless you say otherwise; what goes
    /// is moved to the Trash
    Uninstall {
        /// Move the library folder to the Trash: every app, with its
        /// versions and data (and so their launcher entries go too)
        #[arg(long)]
        remove_library: bool,
        /// Take the apps out of the app launcher, keeping their files
        #[arg(long)]
        remove_launchers: bool,
        /// Move Enweave's records to the Trash (~/.local/share/enweave: its
        /// settings, the list of apps, and the update log)
        #[arg(long)]
        remove_records: bool,
        /// All of the above: leave nothing of Enweave's
        #[arg(long)]
        everything: bool,
        /// Don't ask first
        #[arg(short, long)]
        yes: bool,
    },
    /// Print what Enweave finds in files, without adding them
    Inspect {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

const SETTINGS_HELP: &str = "\
The library's settings (enweave set SETTING VALUE):
  version-limit    how many versions each app keeps: a number, or none
  auto-update      hourly, daily or off
  when-added       copy or move: what's done with a file added to the library
  make-executable  yes or no: whether new apps' files may run as programs
  layout           list or grid: how the Library shows apps
  add-to-path      yes or no: whether enweave can be typed in a terminal, from
                   any folder (it's linked to from ~/.local/bin)

An app's options (enweave set APP SETTING VALUE):
  version-limit    a number, none, or default (the library's)
  auto-update      hourly, daily, off, or default (the library's)
  executable       yes or no: whether its files may run as programs
  run-in           home, data or version: the folder it runs in
  launch-options   e.g. \"%command% --verbose\" (\"\" for none); in them,
                   $ENWEAVE_DATA_FOLDER and $ENWEAVE_VERSION_FOLDER are its
                   data folder and its version's folder, e.g.
                   'SAVES=\"$ENWEAVE_DATA_FOLDER\" %command%'
  source           its repository (on GitHub, or a Gitea or Forgejo site such
                   as Codeberg), an update feed (an address of a …-linux.yml
                   file) or a zsync file (an address of a ….zsync file), for
                   updates (none for none): enweave check APP tries it
  pattern          which of a release's files is its, with * for the version (none for none)
  homepage         a link (none for none)
  desktop-entry    yes or no: whether Enweave makes it a desktop entry file, for
                   the desktop's app launcher (one it made itself stays, and
                   is given its launch options, run-in and terminal)
  terminal         yes or no: whether it's run in a terminal, kept open once it
                   ends (by enweave launch, Launch, and its desktop entry)
  keywords         words it's found by in the app launcher, besides its name,
                   separated by commas, semicolons or spaces, e.g.
                   \"photo, editor\" (none for none)
  categories       where menus that group apps file it, separated by commas,
                   semicolons or spaces, e.g. \"Graphics, Photography\": one or
                   more of AudioVideo, Audio, Video, Development, Education,
                   Game, Graphics, Network, Office, Science, Settings, System,
                   Utility, and any others (none for its own entry's)
  window-class     what its windows are called, so the dock shows them as it,
                   not as another app with a generic icon: as xprop WM_CLASS
                   shows it, e.g. \"Blender\" (none for the one Enweave found,
                   or its own entry gives)
  unpack           yes or no, for an AppImage: whether its versions are unpacked
                   into their folders and run from there, without FUSE (yes
                   unpacks the versions it has, too)
  pre-releases     yes or no, for an app released in a repository: whether its
                   updates include pre-releases
  icon-image       its icon, as an image, the same for every version: a file
                   (PNG, SVG, JPEG...) or a web address, e.g.
                   ~/Pictures/app.png (one from the web is fetched again if
                   it's lost)
  icon-path        its icon, as one of its files: a path within its version's
                   folder, e.g. share/icons/app.svg, each version showing its
                   own (none for the one it started with: see icon)
  icon-name        its icon, as the icon theme's by this name, whatever its
                   files name, e.g. utilities-terminal (none for the one its
                   files name: see icon)
  icon             theme or own, in place of an image, file or name chosen:
                   the icon theme's that its files name (the default), or
                   its own, as an AppImage's";

/// The arguments to hand on (see `prepare`), and whether they're a
/// command, rather than just opening the window.
pub struct Prepared {
    pub args: Vec<String>,
    pub command: bool,
}

/// Check the arguments in the process they were typed into, before they're
/// handed on. Returns the arguments to hand on, or the exit status if
/// there's nothing more to do (help was printed, say).
pub fn prepare() -> Result<Prepared, glib::ExitCode> {
    let args: Vec<OsString> = std::env::args_os().collect();
    // Prints help, the version, or what's wrong, and exits.
    let cli = Cli::parse_from(&args);
    let command = cli.command.is_some();
    let mut args: Vec<String> = match args.into_iter().map(OsString::into_string).collect() {
        Ok(args) => args,
        Err(arg) => {
            eprintln!("Can't use {}: arguments have to be valid UTF-8", arg.to_string_lossy());
            return Err(glib::ExitCode::FAILURE);
        }
    };
    let args = match cli.command {
        // Reads files only, so there's no need to hand it on.
        Some(Command::Inspect { files }) => {
            for path in files {
                println!("{:#?}", inspect::inspect(&path));
            }
            Err(glib::ExitCode::SUCCESS)
        }
        // GLib takes out a "--" before handing arguments on (or doesn't,
        // depending on what follows), so what's passed to the app goes as
        // options it leaves alone.
        Some(Command::Launch { app, args: passed, .. }) if !passed.is_empty() => {
            let mut handed_on = vec![args[0].clone(), "launch".into(), app];
            handed_on.extend(passed.iter().map(|arg| format!("--arg={arg}")));
            Ok(handed_on)
        }
        Some(Command::Remove { app, version: None, yes: false }) => {
            if confirm(&app) {
                args.push("--yes".into());
                Ok(args)
            } else {
                Err(glib::ExitCode::FAILURE)
            }
        }
        Some(Command::Uninstall { remove_library, remove_launchers, remove_records, everything, yes: false }) => {
            let keep = keep_of(remove_library, remove_launchers, remove_records, everything);
            if confirm_uninstall(keep) {
                args.push("--yes".into());
                Ok(args)
            } else {
                Err(glib::ExitCode::FAILURE)
            }
        }
        _ => Ok(args),
    }?;
    Ok(Prepared { args, command })
}

/// What `enweave uninstall`'s options keep.
fn keep_of(remove_library: bool, remove_launchers: bool, remove_records: bool, everything: bool) -> ops::Keep {
    if everything {
        return ops::Keep::NOTHING;
    }
    ops::Keep { library: !remove_library, launchers: !remove_library && !remove_launchers, records: !remove_records }
}

/// Ask before uninstalling, saying what goes and what's kept.
fn confirm_uninstall(keep: ops::Keep) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("Not uninstalling Enweave without asking: add --yes to uninstall it");
        return false;
    }
    for line in keep.summary(&State::load()) {
        eprintln!("{line}");
    }
    eprint!("Uninstall Enweave? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Ask before removing an app, as its window does.
fn confirm(app: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("Not removing “{app}” without asking: add --yes to remove it");
        return false;
    }
    eprint!("Remove “{app}”? All of its versions, and its data folder, will be moved to the Trash. [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Carry out a command, in the process Enweave runs in (the window's, if
/// it's open). With no command, open the window.
pub fn run(app: &gio::Application, cmdline: &gio::ApplicationCommandLine, shared: &Shared) -> glib::ExitCode {
    let out = Out(cmdline.clone());
    // Already checked by `prepare`, unless something else started Enweave.
    let cli = match Cli::try_parse_from(cmdline.arguments()) {
        Ok(cli) => cli,
        Err(e) => {
            out.err(&e.to_string());
            return glib::ExitCode::FAILURE;
        }
    };
    let Some(command) = cli.command else {
        // Running without a display (see `main`), for a command: it can't
        // open the window.
        if !app.is::<adw::Application>() {
            out.err("Enweave is busy with a command, without a display; open it again once that's done");
            return glib::ExitCode::FAILURE;
        }
        app.activate();
        return glib::ExitCode::SUCCESS;
    };

    let store = shared.store();
    // First bring the library in step with its folders, as the window
    // does when it opens: so missing files are known, say.
    let installing = store.installing.get() > 0;
    // (For the timer, an app that updated itself is noticed in the background.)
    let scheduled = matches!(command, Command::Update { scheduled: true, .. });
    let origin = if scheduled { crate::update_log::Origin::Background } else { crate::update_log::Origin::CommandLine };
    let mut scanned = ops::rescan(&mut store.state.borrow_mut(), installing, origin);
    // `enweave.json` that couldn't be loaded (see `State::load`).
    if let Some(problem) = store.state.borrow_mut().load_problem.take() {
        out.err(&problem);
    }
    for note in &scanned.notes {
        out.err(note);
    }

    // These take a while (copying, downloading, unpacking), so they carry
    // on without blocking the window; Enweave, and the command line
    // waiting for them, are kept until they're done.
    let slow = match &command {
        Command::Add { .. } | Command::Check { .. } | Command::Update { .. } | Command::Move { .. } | Command::MoveLibrary { .. } | Command::Install { .. } => true,
        Command::Set { args } => unpacks(args) || sets_icon_image(args),
        _ => false,
    };
    if slow {
        let hold = app.hold();
        let shared = shared.clone();
        let cwd = cmdline.cwd();
        // Run by the timer, no one sees what's printed: an app that updated
        // itself (and had its Auto update turned off) is said in a
        // notification, as an update installed is.
        let noticed = if scheduled { std::mem::take(&mut scanned.noticed) } else { Vec::new() };
        glib::spawn_future_local(async move {
            for noticed in noticed {
                crate::system::notify(&noticed.title(), &noticed.message).await;
            }
            let status = carry_out(&store, command, &out, cwd).await;
            refresh_window(&shared, None, None);
            out.finish(status, &shared);
            drop(hold);
        });
        // Replaced by `finish`'s.
        return glib::ExitCode::SUCCESS;
    }

    let mut renamed = None;
    let result = match command {
        Command::List { json } => {
            out.out(&list(&store.state.borrow(), json));
            if !json && !scanned.unknown.is_empty() {
                out.err(&format!("{} (see enweave rescan)", ops::unknown_message(&scanned.unknown)));
            }
            Ok(None)
        }
        Command::Show { app, recipe } => {
            let state = store.state.borrow();
            match app.map(|app| find_app(&state, &app)).transpose() {
                Ok(Some(name)) if recipe => match state.app(&name).and_then(crate::recipe::Recipe::of) {
                    // Just the recipe, so it can be saved as it's printed.
                    Some(recipe) => {
                        out.0.print_literal(&recipe.to_json());
                        Ok(None)
                    }
                    None => Err(format!("“{name}” has no recipe: its source isn't the address of a repository, an update feed or a zsync file, so there'd be nothing to download")),
                },
                Ok(app) => {
                    out.out(&show(&state, app.as_deref()));
                    Ok(None)
                }
                Err(why) => Err(why),
            }
        }
        Command::Launch { app, mut args, handed_on } => {
            args.splice(0..0, handed_on);
            let found = find_app(&store.state.borrow(), &app);
            // Only heard while Enweave runs on: if its window is open.
            let shared = shared.clone();
            let quit_early = move |why: String| {
                if let Some(ctx) = shared.ctx.borrow().as_ref() {
                    ctx.toast(&why);
                }
            };
            found.and_then(|app| ops::launch(&store, &app, &args, quit_early)).map(Some)
        }
        Command::Rescan { add } => {
            let result = {
                let state = &mut store.state.borrow_mut();
                out.out(&rescan_report(state, &scanned, add));
                if add && !scanned.unknown.is_empty() {
                    let done = ops::add_unknown(state, &scanned.unknown);
                    scanned = ops::rescan(state, installing, crate::update_log::Origin::CommandLine);
                    Ok(Some(done))
                } else {
                    Ok(None)
                }
            };
            // Icons gone from apps' folders, fetched again from their
            // `iconUrl` (see `ops::restore_icons`): that can take a moment,
            // so like the commands above, it carries on without blocking.
            let lost = ops::lost_icons(&store.state.borrow());
            if !lost.is_empty() {
                let status = match result {
                    Ok(Some(done)) => out.done(Ok(done)),
                    _ => glib::ExitCode::SUCCESS,
                };
                let hold = app.hold();
                let shared = shared.clone();
                let unknown = scanned.unknown;
                glib::spawn_future_local(async move {
                    for result in ops::restore_icons(lost).await {
                        match result {
                            Ok(restored) => out.out(&restored),
                            Err(why) => out.err(&why),
                        }
                    }
                    let _ = crate::desktop_entry::sync(&store.state.borrow());
                    refresh_window(&shared, Some(unknown), None);
                    out.finish(status, &shared);
                    drop(hold);
                });
                return glib::ExitCode::SUCCESS;
            }
            result
        }
        Command::Sync => Ok(Some(ops::sync_preferences(&store.state.borrow()))),
        Command::Log { app, failed } => {
            out.out(&update_log_text(app, failed));
            Ok(None)
        }
        Command::Uninstall { remove_library, remove_launchers, remove_records, everything, .. } => {
            let result = ops::uninstall(&store, keep_of(remove_library, remove_launchers, remove_records, everything));
            if result.is_ok() {
                // Nothing more's written, and Enweave quits once this is
                // answered: its window too, if it's open.
                crate::system::mark_uninstalled();
                shared.ctx.take();
                app.quit();
            }
            return out.done(result);
        }
        command => change(&mut store.state.borrow_mut(), command, &mut renamed).map(Some),
    };
    let renamed = renamed.as_ref().map(|(old, new): &(String, String)| (old.as_str(), new.as_str()));
    refresh_window(shared, Some(scanned.unknown), renamed);
    match result {
        Ok(None) => glib::ExitCode::SUCCESS,
        Ok(Some(done)) => out.done(Ok(done)),
        Err(why) => out.done(Err(why)),
    }
}

/// If the window is open, show what a command changed there (and the
/// files a rescan found that aren't in the library, if it's new news).
fn refresh_window(shared: &Shared, unknown: Option<Vec<Unknown>>, renamed: Option<(&str, &str)>) {
    let Some(ctx) = shared.ctx.borrow().clone() else { return };
    if let Some(unknown) = unknown {
        ctx.library.show_unknown(unknown);
    }
    app_page::refresh_open(&ctx, renamed);
    // (`enweave set` or `enweave sync` may have changed it.)
    crate::check_sync(&ctx);
    // (And an update may have been checked for or installed.)
    crate::update_log_page::refresh(&ctx);
}


/// Whether `enweave set` is turning Unpack on for an app (`APP unpack
/// yes`): then the versions it has are unpacked too (see `carry_out`).
fn unpacks(args: &[String]) -> bool {
    matches!(args, [_, setting, value] if setting == "unpack" && matches!(value.as_str(), "yes" | "on" | "true"))
}

/// Whether `enweave set` is giving an app an image for its icon (`APP
/// icon-image FILE`): read, or downloaded (see `carry_out`).
fn sets_icon_image(args: &[String]) -> bool {
    matches!(args, [_, setting, _] if setting == "icon-image")
}

/// A setting typed as `enweave set [APP] SETTING VALUE` (see `SETTINGS_HELP`).
fn parse_setting(setting: &str, value: &str, for_app: bool) -> Result<ops::Setting, String> {
    use ops::Setting;
    let article = if setting.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    let wrong = |expected: &str| format!("“{value}” isn't {article} {setting}: it's {expected}");
    let yes_no = || match value {
        "yes" | "on" | "true" => Ok(true),
        "no" | "off" | "false" => Ok(false),
        _ => Err(wrong("yes or no")),
    };
    let none_or = || (!matches!(value, "none" | "")).then(|| value.to_string());
    let default = for_app && value == "default";
    Ok(match setting {
        "version-limit" => Setting::VersionLimit(match value {
            _ if default => None,
            "none" | "unlimited" => Some(VersionLimit::Unlimited),
            _ => match value.parse::<u32>() {
                Ok(n) if n > 0 => Some(VersionLimit::Keep(n)),
                _ => return Err(wrong(if for_app { "a number, none or default" } else { "a number or none" })),
            },
        }),
        "auto-update" => Setting::AutoUpdate(match value {
            _ if default => None,
            _ => Some(AutoUpdate::ALL.into_iter().find(|s| format!("{s:?}").to_lowercase() == value).ok_or_else(|| {
                wrong(if for_app { "hourly, daily, off or default" } else { "hourly, daily or off" })
            })?),
        }),
        "when-added" => Setting::AddAction(match value {
            "copy" => AddAction::Copy,
            "move" => AddAction::Move,
            _ => return Err(wrong("copy or move")),
        }),
        "make-executable" => Setting::MakeExecutable(yes_no()?),
        "add-to-path" => Setting::AddToPath(yes_no()?),
        "layout" => Setting::LibraryLayout(match value {
            "list" => LibraryLayout::List,
            "grid" => LibraryLayout::Grid,
            _ => return Err(wrong("list or grid")),
        }),
        "executable" => Setting::Executable(yes_no()?),
        "run-in" => Setting::RunIn(match value {
            "home" => RunIn::Home,
            "data" => RunIn::Data,
            "version" => RunIn::Version,
            _ => return Err(wrong("home, data or version")),
        }),
        "launch-options" => Setting::LaunchOptions(value.trim().to_string()),
        "source" => Setting::Source(none_or()),
        "pattern" => Setting::Pattern(none_or()),
        "homepage" => Setting::Homepage(none_or()),
        "desktop-entry" => Setting::DesktopEntry(yes_no()?),
        "terminal" => Setting::Terminal(yes_no()?),
        "keywords" => Setting::Keywords(none_or().map(|words| crate::state::parse_keywords(&words)).unwrap_or_default()),
        "window-class" => Setting::WindowClass(match none_or() {
            Some(text) => crate::state::parse_window_class(&text)?,
            None => None,
        }),
        "categories" => Setting::Categories(match none_or() {
            Some(text) => crate::state::parse_categories(&text)?,
            None => Vec::new(),
        }),
        "unpack" => Setting::Unpack(yes_no()?),
        "pre-releases" => Setting::PreReleases(yes_no()?),
        "icon-path" => Setting::Icon(match none_or() {
            Some(path) => ops::IconChoice::FromFiles(path),
            None => ops::IconChoice::Theme,
        }),
        // (Read or downloaded first: see `carry_out`.)
        "icon-image" => return Err("“icon-image” is an app's option: say which app, as in enweave set APP icon-image FILE".into()),
        "icon-name" => Setting::Icon(match none_or() {
            Some(icon) => ops::IconChoice::Named(icon.trim().to_string()),
            None => ops::IconChoice::Theme,
        }),
        "icon" => Setting::Icon(match value {
            "theme" => ops::IconChoice::Theme,
            "own" => ops::IconChoice::Own,
            _ => return Err(wrong("theme or own")),
        }),
        _ => return Err(format!("There's no setting “{setting}” (see enweave set --help)")),
    })
}

/// Carry out a command that changes the library. `renamed` hears of an
/// app that's renamed (from, to).
fn change(state: &mut State, command: Command, renamed: &mut Option<(String, String)>) -> Result<ops::Done, String> {
    match command {
        Command::Remove { app, version, .. } => {
            let app = find_app(state, &app)?;
            match version {
                Some(version) => ops::remove_version(state, &app, &version),
                None => ops::remove_app(state, &app),
            }
        }
        Command::Rename { app, new_name } => {
            let app = find_app(state, &app)?;
            let (new, done) = ops::rename_app(state, &app, &new_name)?;
            *renamed = Some((app, new));
            Ok(done)
        }
        Command::Pin { app, version } => ops::pin(state, &find_app(state, &app)?, Some(&version)),
        Command::Unpin { app } => ops::pin(state, &find_app(state, &app)?, None),
        Command::Set { args } => {
            let (app, setting, value) = match &args[..] {
                [setting, value] => (None, setting, value),
                [app, setting, value] => (Some(find_app(state, app)?), setting, value),
                _ => unreachable!("clap takes 2 or 3"),
            };
            const LIBRARY_ONLY: [&str; 3] = ["when-added", "make-executable", "layout"];
            const APP_ONLY: [&str; 17] = [
                "executable", "run-in", "launch-options", "source", "pattern", "homepage", "desktop-entry", "terminal", "keywords", "categories",
                "window-class", "unpack", "pre-releases", "icon-image", "icon-path", "icon-name", "icon",
            ];
            if app.is_some() && LIBRARY_ONLY.contains(&setting.as_str()) {
                return Err(format!("“{setting}” is the library's setting, for every app: leave out the app"));
            }
            if app.is_none() && APP_ONLY.contains(&setting.as_str()) {
                return Err(format!("“{setting}” is an app's option: say which app, as in enweave set APP {setting} {value}"));
            }
            // (`none` goes back to its own icon from one of its files, but
            // not from an image chosen for every version.)
            if let Some(name) = &app
                && setting == "icon-path"
                && matches!(value.as_str(), "none" | "")
                && state.app(name).is_some_and(|app| app.icon_path.is_none())
            {
                return Err(format!("“{name}”'s icon isn't one of its files"));
            }
            // (Likewise for one chosen by name.)
            if let Some(name) = &app
                && setting == "icon-name"
                && matches!(value.as_str(), "none" | "")
                && state.app(name).is_some_and(|app| app.chosen_icon_name.is_none())
            {
                return Err(format!("“{name}”'s icon isn't one chosen by name"));
            }
            let setting = parse_setting(setting, value, app.is_some())?;
            ops::set(state, app.as_deref(), setting)
        }
        _ => unreachable!("handled before"),
    }
}

/// The app with the name typed, or else the one whose name differs from
/// it only in case, if just one does.
fn find_app(state: &State, typed: &str) -> Result<String, String> {
    if let Some(app) = state.app(typed) {
        return Ok(app.name.clone());
    }
    let lower = typed.to_lowercase();
    let mut close = state.apps.iter().filter(|app| app.name.to_lowercase() == lower);
    match (close.next(), close.next()) {
        (Some(app), None) => Ok(app.name.clone()),
        _ => Err(format!("“{typed}” isn't in the library (see enweave list)")),
    }
}
