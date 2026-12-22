//! "Uninstall Enweave…" in the main menu: asks what to keep (see
//! `ops::Keep`), uninstalls, says how it went, and quits.

use adw::prelude::*;
use gtk::glib;

use crate::system::home_relative;
use crate::{Ctx, ops};

pub fn show(ctx: &Ctx) {
    let state = ctx.store.state.borrow();
    let library = home_relative(&state.defaults.library_location);
    let records = home_relative(crate::state::file_path().parent().unwrap_or(std::path::Path::new("/")));
    drop(state);

    let dialog = adw::AlertDialog::builder()
        .heading("Uninstall Enweave?")
        .body(
            "Enweave itself, updating apps in the background, the enweave command and Enweave's cache are removed. \
             Choose what else goes: what does is moved to the Trash.",
        )
        .close_response("cancel")
        .build();
    dialog.add_responses(&[("cancel", "_Cancel"), ("uninstall", "_Uninstall")]);
    dialog.set_response_appearance("uninstall", adw::ResponseAppearance::Destructive);

    let keep_library = adw::SwitchRow::builder()
        .title("Keep the library folder")
        .subtitle(format!("{library}: your apps, with their versions and data"))
        .active(true)
        .build();
    let keep_launchers = adw::SwitchRow::builder()
        .title("Keep apps in the app launcher")
        .subtitle("They still start from the app menu, but won't be updated")
        .active(true)
        .build();
    let keep_records = adw::SwitchRow::builder()
        .title("Keep Enweave's records")
        .subtitle(format!("{records}: its settings, the list of apps and the update log, for if it's installed again"))
        .active(true)
        .build();
    // Without the library, there'd be nothing for them to start.
    keep_library.bind_property("active", &keep_launchers, "sensitive").sync_create().build();
    keep_library.connect_active_notify(glib::clone!(#[weak] keep_launchers, move |row| {
        if !row.is_active() {
            keep_launchers.set_active(false);
        }
    }));
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    list.append(&keep_library);
    list.append(&keep_launchers);
    list.append(&keep_records);
    dialog.set_extra_child(Some(&list));

    dialog.connect_response(Some("uninstall"), glib::clone!(#[strong] ctx, move |_, _| {
        let keep = ops::Keep { library: keep_library.is_active(), launchers: keep_launchers.is_active(), records: keep_records.is_active() };
        match ops::uninstall(&ctx.store, keep) {
            Ok(done) => {
                // Nothing more's written (the window's size on closing, a
                // rescan of the library folder it just changed...).
                crate::system::mark_uninstalled();
                finished(&ctx, done);
            }
            Err(why) => ctx.toast(&why),
        }
    }));
    dialog.present(Some(&ctx.window));
}

/// Say how it went, then quit.
fn finished(ctx: &Ctx, done: ops::Done) {
    let mut body = done.message.lines().skip(1).collect::<Vec<_>>().join("\n");
    if !done.problems.is_empty() {
        body += &format!("\n\nWhat went wrong:\n{}", done.problems.join("\n"));
    }
    let dialog = adw::AlertDialog::builder().heading("Enweave Is Uninstalled").body(body).close_response("quit").build();
    dialog.add_response("quit", "_Quit");
    dialog.connect_response(None, glib::clone!(#[weak(rename_to = window)] ctx.window, move |_, _| {
        if let Some(app) = window.application() {
            app.quit();
        }
    }));
    dialog.present(Some(&ctx.window));
}
