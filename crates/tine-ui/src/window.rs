use std::cell::RefCell;
use std::path::PathBuf;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;
use tine_core::{GitReader, RepoSummary};

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/window.ui")]
    pub struct TineWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub main_stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub repo_branch_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub repo_placeholder: TemplateChild<adw::StatusPage>,

        #[allow(deprecated)]
        pub file_chooser: RefCell<Option<gtk4::FileChooserNative>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TineWindow {
        const NAME: &'static str = "TineWindow";
        type Type = super::TineWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TineWindow {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_actions();
        }
    }

    impl WidgetImpl for TineWindow {}
    impl WindowImpl for TineWindow {}
    impl ApplicationWindowImpl for TineWindow {}
    impl AdwApplicationWindowImpl for TineWindow {}
}

glib::wrapper! {
    pub struct TineWindow(ObjectSubclass<imp::TineWindow>)
        @extends adw::ApplicationWindow, gtk4::ApplicationWindow, gtk4::Window, gtk4::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk4::Accessible, gtk4::Buildable,
                    gtk4::ConstraintTarget, gtk4::Native, gtk4::Root, gtk4::ShortcutManager;
}

impl TineWindow {
    pub fn new(app: &adw::Application) -> Self {
        glib::Object::builder().property("application", app).build()
    }

    fn setup_actions(&self) {
        let open_action = gio::SimpleAction::new("open-repo", None);
        let win_weak = self.downgrade();
        open_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.prompt_open_repository();
            }
        });
        self.add_action(&open_action);
    }

    /// Show a folder chooser compatible with both GTK 4.8 (Debian 12) and GTK 4.16+ (Flatpak).
    #[allow(deprecated)]
    fn prompt_open_repository(&self) {
        let dialog = gtk4::FileChooserNative::builder()
            .title("Abrir repositorio Git")
            .transient_for(self)
            .modal(true)
            .action(gtk4::FileChooserAction::SelectFolder)
            .accept_label("Abrir")
            .cancel_label("Cancelar")
            .build();

        let win_weak = self.downgrade();
        dialog.connect_response(move |dialog, response| {
            if response == gtk4::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|f| f.path()) {
                    if let Some(win) = win_weak.upgrade() {
                        win.open_repository(path);
                    }
                }
            }
            if let Some(win) = win_weak.upgrade() {
                win.imp().file_chooser.borrow_mut().take();
            }
        });

        dialog.show();
        self.imp().file_chooser.replace(Some(dialog));
    }

    /// Open a Git repository off the GTK main thread and update the UI with its summary.
    pub fn open_repository(&self, path: PathBuf) {
        let win_weak = self.downgrade();

        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                let reader = GitReader::open(&path)?;
                reader.summary()
            })
            .await;

            let Some(win) = win_weak.upgrade() else {
                return;
            };

            match result {
                Ok(Ok(summary)) => win.apply_repo_summary(&summary),
                Ok(Err(err)) => {
                    tracing::warn!(%err, "failed to open repository");
                    win.show_toast(&err.to_string());
                }
                Err(join_err) => {
                    tracing::error!(?join_err, "background worker panicked");
                    win.show_toast("Error interno al abrir el repositorio");
                }
            }
        });
    }

    fn apply_repo_summary(&self, summary: &RepoSummary) {
        let imp = self.imp();
        let path_str = summary.root_path.display().to_string();

        imp.window_title.set_title(&summary.name);
        imp.window_title.set_subtitle(&path_str);

        let branch_text = match &summary.head_branch {
            Some(branch) => format!("HEAD: {branch}"),
            None => "HEAD: detached / sin commits".to_string(),
        };
        imp.repo_branch_label.set_label(&branch_text);
        imp.repo_placeholder.set_title(&summary.name);
        imp.repo_placeholder.set_description(Some(&path_str));
        imp.main_stack.set_visible_child_name("repo");

        self.show_toast(&format!("Repositorio '{}' abierto", summary.name));
    }

    fn show_toast(&self, message: &str) {
        let toast = adw::Toast::new(message);
        self.imp().toast_overlay.add_toast(toast);
    }
}
