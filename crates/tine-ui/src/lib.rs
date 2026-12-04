mod graph_cell;
mod personal_stats;
mod repo_view;
mod stats_chart;
mod stats_visuals;
pub mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;

pub const APP_ID: &str = "io.github.gerardoibarra.Tine";

/// Register compiled GResources (`.blp` -> `.ui` and `style.css`) embedded in the binary.
fn register_resources() {
    static BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tine.gresource"));
    let resource = gio::Resource::from_data(&glib::Bytes::from_static(BYTES))
        .expect("embedded tine.gresource must be valid");
    gio::resources_register(&resource);
}

fn load_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_resource("/io/github/gerardoibarra/Tine/style.css");

    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Launch the GTK 4 / Libadwaita application.
pub fn run(initial_repo: Option<PathBuf>) -> ExitCode {
    register_resources();

    let app = adw::Application::builder().application_id(APP_ID).build();

    app.set_accels_for_action("win.open-repo", &["<Control>o", "<Control>t"]);
    app.set_accels_for_action("win.close-tab", &["<Control>w"]);
    app.set_accels_for_action("win.refresh", &["<Control>r", "F5"]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);

    let quit_action = gio::SimpleAction::new("quit", None);
    let app_weak = app.downgrade();
    quit_action.connect_activate(move |_, _| {
        if let Some(app) = app_weak.upgrade() {
            app.quit();
        }
    });
    app.add_action(&quit_action);

    app.connect_startup(|_| {
        load_css();
    });

    app.connect_activate(move |app| {
        let win = window::TineWindow::new(app);
        win.present();

        if let Some(ref path) = initial_repo {
            win.open_repository(path.clone());
        }
    });

    // Pass empty args to GTK so custom CLI flags don't fail GTK's parser.
    if app.run_with_args::<&str>(&[]) == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
