use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;
use tine_core::{AppState, RepoEvent, RepoHandle, RepoService, RepoSummary};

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
        pub refresh_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub main_stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub recent_repos_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub recent_repos_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub repo_branch_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub repo_placeholder: TemplateChild<adw::StatusPage>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub app_state: RefCell<AppState>,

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
            let obj = self.obj();
            obj.setup_actions();
            obj.setup_service();
            obj.load_recent_repos();
        }
    }

    impl WidgetImpl for TineWindow {}

    impl WindowImpl for TineWindow {
        fn close_request(&self) -> glib::Propagation {
            if let Some(handle) = self.repo_handle.get() {
                handle.shutdown();
            }
            self.parent_close_request()
        }
    }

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

        let refresh_action = gio::SimpleAction::new("refresh", None);
        let win_weak = self.downgrade();
        refresh_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                if let Some(handle) = win.imp().repo_handle.get() {
                    handle.refresh();
                }
            }
        });
        self.add_action(&refresh_action);
    }

    fn setup_service(&self) {
        let (handle, evt_rx) = RepoService::spawn();
        let _ = self.imp().repo_handle.set(handle);

        let win_weak = self.downgrade();
        glib::spawn_future_local(async move {
            while let Ok(event) = evt_rx.recv().await {
                let Some(win) = win_weak.upgrade() else {
                    break;
                };
                win.handle_repo_event(event);
            }
        });
    }

    fn load_recent_repos(&self) {
        let state = AppState::load();
        self.imp().app_state.replace(state);
        self.rebuild_recent_repos_list();
    }

    fn rebuild_recent_repos_list(&self) {
        let imp = self.imp();
        let list = &imp.recent_repos_list;

        while let Some(child) = list.first_child() {
            list.remove(&child);
        }

        let recent_repos = imp.app_state.borrow().recent_repos.clone();
        imp.recent_repos_box.set_visible(!recent_repos.is_empty());

        for path in recent_repos {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Repositorio");
            let subtitle = path.display().to_string();

            let row = adw::ActionRow::builder()
                .title(name)
                .subtitle(&subtitle)
                .activatable(true)
                .build();
            row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));

            let win_weak = self.downgrade();
            row.connect_activated(move |_| {
                if let Some(win) = win_weak.upgrade() {
                    win.open_repository(path.clone());
                }
            });

            list.append(&row);
        }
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

    /// Dispatch opening a Git repository to the background `RepoService`.
    pub fn open_repository(&self, path: PathBuf) {
        if let Some(handle) = self.imp().repo_handle.get() {
            handle.open_repo(path);
        }
    }

    fn handle_repo_event(&self, event: RepoEvent) {
        match event {
            RepoEvent::RepoOpened(summary) => {
                {
                    let mut state = self.imp().app_state.borrow_mut();
                    state.record_repo(summary.root_path.clone());
                    if let Err(err) = state.save() {
                        tracing::warn!(%err, "failed to persist AppState");
                    }
                }
                self.rebuild_recent_repos_list();
                self.apply_repo_summary(&summary);
            }
            RepoEvent::Error(msg) => {
                tracing::warn!(%msg, "repo service reported an error");
                self.show_toast(&msg);
            }
        }
    }

    fn apply_repo_summary(&self, summary: &RepoSummary) {
        let imp = self.imp();
        let path_str = summary.root_path.display().to_string();

        imp.window_title.set_title(&summary.name);
        imp.window_title.set_subtitle(&path_str);
        imp.refresh_button.set_sensitive(true);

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
