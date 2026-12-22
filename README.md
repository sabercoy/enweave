# Enweave

<p align="center">
  <img width="150" src="data/dev.sabercoy.Enweave.svg" alt="Enweave's icon: a white rose on violet">
</p>

Enweave keeps your AppImages, programs and scripts in one library on Linux. Drop a file onto its window and Enweave adds it to your app launcher, keeps its earlier versions, and installs its updates for you.

It's a GTK 4 and libadwaita app, so it looks at home on GNOME. You can do everything from the window or from the command line.

<p align="center">
  <img src="docs/library.png" alt="Enweave's library: six apps shown as large icons in a grid">
</p>

## What it does

- **Adds apps by drag and drop.** Drop in an AppImage, a program, a script, a folder, or a `.zip` or `.tar.gz` from a release page. Enweave looks inside the file without running it, and fills in the name, version and icon it finds.
- **Puts apps in your app launcher.** Each app gets a launcher entry with its own icon, so it shows up in GNOME's app grid, KDE's launcher and the like. If an app makes its own launcher entry, Enweave keeps that one, and has it use the launch options you've set.
- **Keeps updates coming.** Give an app its repository (on GitHub, Codeberg, or any other Gitea or Forgejo site), an update feed (`latest-linux.yml`) or a zsync file. Enweave checks for new releases hourly or daily, and downloads them over HTTPS. The update log records every check and install.
- **Keeps earlier versions.** Each update is added beside the ones before it, up to a limit you set. You can pin a version to keep running it, or go back to an older one.
- **Runs AppImages without FUSE.** If an AppImage can't run on your system, Enweave unpacks it and runs it from its folder.
- **Shares apps as recipes.** A recipe is a small JSON file that says where an app comes from. Anyone with Enweave can add the app from it in one step.
- **Has launch options**, like Steam's: `MANGOHUD=1 %command% --fullscreen`. Each app also has a data folder that all its versions share.
- **Lets you put apps anywhere.** Move one app to another drive, or move the whole library folder. Enweave notices files you change outside it, and offers to add files it finds in the library folder.

## Requirements

A 64-bit PC (x86_64) with glibc 2.39, GTK 4.12, libadwaita 1.5 and libsoup 3, or newer. That covers Ubuntu 24.04, Linux Mint 22, Fedora 40 and later.

## Install

1. Download `enweave-<version>-x86_64.tar.gz` from the [latest release](https://github.com/sabercoy/enweave/releases/latest).
2. Extract it and run `enweave` from the extracted folder.
3. Enweave offers to install itself in its library. Say yes, and it's added to your app launcher and keeps itself up to date like any other app. You can then delete the extracted folder.

If you said no, choose **Install Enweave…** from the menu later, or run `enweave install`.

## Using the window

- **Add an app:** drop files onto the window, or choose **Add App…**. A form shows what Enweave found and lets you change it before adding.
- **Add from a recipe:** drop a recipe file onto the window, or choose **Add from Recipe…**. Enweave downloads the app's latest release.
- **App pages:** click an app to launch it, see and pin its versions, check for updates, set its launch options and folders, or export its recipe.
- **Preferences** (Ctrl+,) set how often apps update, how many versions to keep, and whether added files are copied or moved.

## Using the command line

Enweave has the same features from a terminal. Turn on **Add to PATH** in Preferences (or run `enweave set add-to-path yes`) to type `enweave` from any folder.

```sh
enweave add ~/Downloads/SomeApp-1.2.0-x86_64.AppImage     # add a new app
enweave add SomeApp-1.3.0.AppImage --to SomeApp           # add a new version of an app
enweave add someapp.json                                  # add an app from a recipe
enweave list                                              # list the library
enweave launch SomeApp -- --some-flag                     # start an app
enweave check                                             # look for updates
enweave update                                            # install them
enweave pin SomeApp 1.2.0                                 # keep running this version
enweave show SomeApp                                      # an app's details and options
enweave show SomeApp --recipe > someapp.json              # export its recipe
enweave set auto-update daily                             # change a library setting
enweave set SomeApp run-in data                           # change an app's option
enweave set SomeApp icon-image ~/Pictures/someapp.png     # give it an image as its icon
enweave set SomeApp icon-name utilities-terminal          # or the icon theme's icon by that name
enweave log --failed                                      # updates that went wrong
```

Run `enweave help` for every command, and `enweave help set` for every setting.

## Recipes

A recipe lists where an app comes from, plus any details you'd like to share:

```json
{
  "schemaVersion": 1,
  "name": "PhotoCraft",
  "sourceUrl": "https://github.com/storytold/photocraft",
  "assetPattern": "photocraft-*-x86_64.AppImage",
  "iconUrl": "https://photocraft.example/icon.svg",
  "keywords": ["photo", "image", "editor"],
  "categories": ["Graphics", "Photography"]
}
```

Only `sourceUrl` is required: a repository, an update feed or a zsync file. `assetPattern` picks the right file from a release, with `*` standing for the version. `categories` says where menus that group apps file it, in place of the ones the app's own launcher entry gives. `windowClass` is what the app's windows are called, so the dock shows them as the app rather than as another with a generic icon. A recipe never includes anything specific to one computer, such as versions, pins or folders. If you publish an app, you can put a recipe beside your releases so people can add it in one step.

## Where things are kept

- **The library folder** is `~/Enweave` by default, with one folder per app. Each app's folder holds its versions and its `data` folder.
- **The library's state** is `~/.local/share/enweave/enweave.json`. Paths in it are saved relative to your home folder.
- **Launcher entries** go in `~/.local/share/applications`. Background updates run from a systemd user timer.

### Moving to another computer

Copy the library folder and `enweave.json` to the same places on the new computer, then run:

```sh
enweave sync
```

This rebuilds the launcher entries, the background update timer and the `enweave` command in your PATH.

## Uninstall

Choose **Uninstall Enweave…** from the menu, or run `enweave uninstall`. Enweave itself, the background update timer, the `enweave` command and Enweave's cache are removed. You choose what else goes:

- **Your library folder**: your apps, with their versions and data. Kept, they stay in your app launcher and keep working, but they aren't updated.
- **Your apps' launcher entries**, if you keep the library folder.
- **Enweave's records** (`~/.local/share/enweave`): its settings, the list of apps and the update log. Kept, Enweave picks up where it left off if you install it again.

Everything that's removed is moved to the Trash, so a wrong choice can be undone. From the command line, everything is kept unless you say otherwise:

```sh
enweave uninstall                       # remove only Enweave itself
enweave uninstall --remove-launchers    # also take your apps out of the app launcher
enweave uninstall --remove-library      # also move your apps to the Trash
enweave uninstall --remove-records      # also move Enweave's records to the Trash
enweave uninstall --everything          # leave nothing of Enweave's
```

## Building from source

You need Rust 1.85 or newer, and the development files for GTK 4, libadwaita and libsoup 3:

```sh
# Fedora
sudo dnf install gtk4-devel libadwaita-devel libsoup3-devel
# Ubuntu / Debian
sudo apt install libgtk-4-dev libadwaita-1-dev libsoup-3.0-dev

cargo build --release
./target/release/enweave
```

`scripts/release.sh` builds the release archive, and checks that it will still run on the oldest supported distributions.
