use std::cell::{Cell, OnceCell, RefCell};

use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use tine_core::{
    calendar_weekly_curve, compute_personal_stats, AppState, ChartBucket, ContributionCalendar,
    DateRangePreset, GithubProfile, PersonalRepoData, RepoHandle, StatsFilter,
};

use crate::repo_view::clear_list_box;
use crate::stats_chart::StatsBarChart;
use crate::stats_visuals::{ActivityCrossChart, ContributionHeatmap, DonutChart, SmoothAreaChart};

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/personal_stats.ui")]
    pub struct TinePersonalStatsView {
        #[template_child]
        pub date_dropdown: TemplateChild<gtk4::DropDown>,
        #[template_child]
        pub custom_dates_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub from_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub to_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub identity_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub no_merges_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub repos_scanned_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub clear_scans_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub reset_button: TemplateChild<gtk4::Button>,

        #[template_child]
        pub github_status_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub github_connect_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub github_disconnect_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub github_content_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub github_user_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub github_meta_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub github_totals_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub github_cross_host: TemplateChild<gtk4::Box>,

        #[template_child]
        pub kpi_commits_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_lines_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_repos_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_days_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_streak_label: TemplateChild<gtk4::Label>,

        #[template_child]
        pub heatmap_title_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub source_toggle_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub source_local_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub source_github_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub heatmap_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub area_curve_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub lang_commit_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub lang_repo_host: TemplateChild<gtk4::Box>,

        #[template_child]
        pub timeline_title_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub timeline_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub weekday_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub hour_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub repos_list: TemplateChild<gtk4::ListBox>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub github_cross_chart: OnceCell<ActivityCrossChart>,
        pub heatmap_chart: OnceCell<ContributionHeatmap>,
        pub area_curve_chart: OnceCell<SmoothAreaChart>,
        pub lang_commit_chart: OnceCell<DonutChart>,
        pub lang_repo_chart: OnceCell<DonutChart>,
        pub timeline_chart: OnceCell<StatsBarChart>,
        pub weekday_chart: OnceCell<StatsBarChart>,
        pub hour_chart: OnceCell<StatsBarChart>,

        pub repos_data: RefCell<Vec<PersonalRepoData>>,
        pub local_calendar: RefCell<ContributionCalendar>,
        pub local_curve: RefCell<Vec<ChartBucket>>,
        pub github_profile: RefCell<Option<GithubProfile>>,
        pub default_identity: RefCell<String>,
        pub updating_controls: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TinePersonalStatsView {
        const NAME: &'static str = "TinePersonalStatsView";
        type Type = super::TinePersonalStatsView;
        type ParentType = gtk4::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TinePersonalStatsView {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_controls();
        }
    }

    impl WidgetImpl for TinePersonalStatsView {}
    impl BoxImpl for TinePersonalStatsView {}
}

glib::wrapper! {
    pub struct TinePersonalStatsView(ObjectSubclass<imp::TinePersonalStatsView>)
        @extends gtk4::Box, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

impl TinePersonalStatsView {
    pub fn new(repo_handle: RepoHandle) -> Self {
        let view: Self = glib::Object::builder().build();
        let _ = view.imp().repo_handle.set(repo_handle);
        view
    }

    pub fn apply_data(
        &self,
        default_identity: Vec<String>,
        repos: Vec<PersonalRepoData>,
        scan_roots_count: usize,
    ) {
        let imp = self.imp();
        let joined = default_identity.join(", ");
        imp.default_identity.replace(joined.clone());

        if imp.identity_entry.text().trim().is_empty() && !joined.is_empty() {
            imp.updating_controls.set(true);
            imp.identity_entry.set_text(&joined);
            imp.updating_controls.set(false);
        }

        let repo_count = repos.len();
        let mut status = format!(
            "{repo_count} {} analizados",
            if repo_count == 1 {
                "repositorio"
            } else {
                "repositorios"
            }
        );
        if scan_roots_count > 0 {
            status.push_str(&format!(
                " ({scan_roots_count} {} escaneadas)",
                if scan_roots_count == 1 {
                    "carpeta"
                } else {
                    "carpetas"
                }
            ));
        }
        imp.repos_scanned_label.set_label(&status);
        imp.clear_scans_button.set_visible(scan_roots_count > 0);
        imp.repos_data.replace(repos);
        self.recompute();
    }

    pub fn apply_github_profile(&self, profile: GithubProfile) {
        let imp = self.imp();
        let display_name = match profile.name.as_deref() {
            Some(name) if !name.is_empty() => format!("@{} — {name}", profile.login),
            _ => format!("@{}", profile.login),
        };
        imp.github_user_label.set_label(&display_name);

        let mut meta_parts = vec![format!("{} repos públicos", profile.public_repos)];
        if !profile.created_at.is_empty() {
            meta_parts.push(format!("Miembro desde {}", profile.created_at));
        }
        if let Some(ref loc) = profile.location {
            meta_parts.push(loc.clone());
        }
        imp.github_meta_label.set_label(&meta_parts.join("  ·  "));

        let mut totals = format!(
            "{} contribuciones  ·  {} commits  ·  {} PRs  ·  {} reviews  ·  {} issues",
            profile.total_contributions,
            profile.commits,
            profile.pull_requests,
            profile.reviews,
            profile.issues
        );
        if profile.restricted > 0 {
            totals.push_str(&format!("  (+{} privadas)", profile.restricted));
        }
        imp.github_totals_label.set_label(&totals);

        if let Some(cross) = imp.github_cross_chart.get() {
            cross.set_permille(profile.activity_permille());
        }

        imp.github_status_label
            .set_label(&format!("Conectado como @{}", profile.login));
        imp.github_connect_button.set_label("Cambiar token…");
        imp.github_disconnect_button.set_visible(true);
        imp.github_content_box.set_visible(true);
        imp.source_toggle_box.set_visible(true);

        imp.github_profile.replace(Some(profile));
        self.refresh_yearly_visuals();
    }

    pub fn apply_github_disconnected(&self) {
        let imp = self.imp();
        imp.github_profile.replace(None);
        imp.github_status_label
            .set_label("Sin conectar — opcional para PRs, reviews e issues");
        imp.github_connect_button.set_label("Conectar token…");
        imp.github_disconnect_button.set_visible(false);
        imp.github_content_box.set_visible(false);
        imp.source_toggle_box.set_visible(false);

        imp.updating_controls.set(true);
        imp.source_local_button.set_active(true);
        imp.updating_controls.set(false);
        self.refresh_yearly_visuals();
    }

    pub fn apply_github_error(&self, message: &str) {
        let imp = self.imp();
        imp.github_status_label
            .set_label(&format!("Error: {message}"));
        imp.github_connect_button.set_label("Conectar token…");
    }

    fn setup_controls(&self) {
        let imp = self.imp();

        let cross_chart = ActivityCrossChart::new();
        imp.github_cross_host.append(&cross_chart);
        let _ = imp.github_cross_chart.set(cross_chart);

        let heatmap_chart = ContributionHeatmap::new();
        imp.heatmap_host.append(&heatmap_chart);
        let _ = imp.heatmap_chart.set(heatmap_chart);

        let area_curve_chart = SmoothAreaChart::new();
        imp.area_curve_host.append(&area_curve_chart);
        let _ = imp.area_curve_chart.set(area_curve_chart);

        let lang_commit_chart = DonutChart::new();
        imp.lang_commit_host.append(&lang_commit_chart);
        let _ = imp.lang_commit_chart.set(lang_commit_chart);

        let lang_repo_chart = DonutChart::new();
        imp.lang_repo_host.append(&lang_repo_chart);
        let _ = imp.lang_repo_chart.set(lang_repo_chart);

        let timeline_chart = StatsBarChart::new();
        timeline_chart.set_bar_color(0.28, 0.58, 0.96);
        imp.timeline_host.append(&timeline_chart);
        let _ = imp.timeline_chart.set(timeline_chart);

        let weekday_chart = StatsBarChart::new();
        weekday_chart.set_bar_color(0.26, 0.76, 0.52);
        imp.weekday_host.append(&weekday_chart);
        let _ = imp.weekday_chart.set(weekday_chart);

        let hour_chart = StatsBarChart::new();
        hour_chart.set_bar_color(0.95, 0.56, 0.24);
        imp.hour_host.append(&hour_chart);
        let _ = imp.hour_chart.set(hour_chart);

        // Default to Last 30 Days for a snappy personal overview.
        imp.updating_controls.set(true);
        imp.date_dropdown.set_selected(2);
        imp.updating_controls.set(false);

        let view_weak = self.downgrade();
        imp.date_dropdown.connect_selected_notify(move |dd| {
            if let Some(view) = view_weak.upgrade() {
                view.imp().custom_dates_box.set_visible(dd.selected() == 5);
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.from_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.to_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.identity_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.no_merges_check.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.reset_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                let imp = view.imp();
                imp.updating_controls.set(true);
                imp.date_dropdown.set_selected(2);
                imp.custom_dates_box.set_visible(false);
                imp.from_entry.set_text("");
                imp.to_entry.set_text("");
                imp.identity_entry.set_text(&imp.default_identity.borrow());
                imp.no_merges_check.set_active(true);
                imp.updating_controls.set(false);
                view.recompute();
            }
        });

        let view_weak = self.downgrade();
        imp.github_connect_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                view.prompt_github_token();
            }
        });

        let view_weak = self.downgrade();
        imp.github_disconnect_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if let Some(handle) = view.imp().repo_handle.get() {
                    handle.clear_github_token();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.source_local_button.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.refresh_yearly_visuals();
                }
            }
        });
    }

    #[allow(deprecated)]
    fn prompt_github_token(&self) {
        let parent_win = self.root().and_then(|r| r.downcast::<gtk4::Window>().ok());
        let dialog = adw::MessageDialog::builder()
            .heading("Conectar con GitHub")
            .body("Personal Access Token con scope read:user (y repo para contribuciones privadas). Se guarda solo para tu usuario (chmod 600).")
            .modal(true)
            .build();
        if let Some(ref win) = parent_win {
            dialog.set_transient_for(Some(win));
        }

        let entry = gtk4::PasswordEntry::builder()
            .show_peek_icon(true)
            .activates_default(true)
            .placeholder_text("ghp_… o github_pat_…")
            .build();
        dialog.set_extra_child(Some(&entry));

        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("ok", "Guardar y conectar");
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("ok"));
        dialog.set_close_response("cancel");

        let entry_clone = entry.clone();
        let view_weak = self.downgrade();
        dialog.connect_response(None, move |dlg, resp| {
            if resp == "ok" {
                let token = entry_clone.text().trim().to_string();
                if !token.is_empty() {
                    if let Some(view) = view_weak.upgrade() {
                        view.imp()
                            .github_status_label
                            .set_label("Conectando con GitHub…");
                        if let Some(handle) = view.imp().repo_handle.get() {
                            handle.save_github_token(token);
                        }
                    }
                }
            }
            dlg.close();
        });

        dialog.present();
        entry.grab_focus();
    }

    fn refresh_yearly_visuals(&self) {
        let imp = self.imp();
        let use_github =
            imp.source_github_button.is_active() && imp.github_profile.borrow().is_some();

        if use_github {
            if let Some(ref profile) = *imp.github_profile.borrow() {
                imp.heatmap_title_label.set_label(&format!(
                    "{} contribuciones en GitHub en el último año",
                    profile.total_contributions
                ));
                if let Some(heatmap) = imp.heatmap_chart.get() {
                    heatmap.set_calendar(profile.calendar.clone());
                }
                if let Some(area) = imp.area_curve_chart.get() {
                    area.set_buckets(calendar_weekly_curve(&profile.calendar));
                }
            }
        } else {
            let cal = imp.local_calendar.borrow();
            imp.heatmap_title_label
                .set_label(&format!("{} commits locales en el último año", cal.total()));
            if let Some(heatmap) = imp.heatmap_chart.get() {
                heatmap.set_calendar(cal.clone());
            }
            if let Some(area) = imp.area_curve_chart.get() {
                area.set_buckets(imp.local_curve.borrow().clone());
            }
        }
    }

    fn recompute(&self) {
        let imp = self.imp();
        let preset = match imp.date_dropdown.selected() {
            1 => DateRangePreset::Last7Days,
            2 => DateRangePreset::Last30Days,
            3 => DateRangePreset::Last90Days,
            4 => DateRangePreset::LastYear,
            5 => DateRangePreset::Custom,
            _ => DateRangePreset::AllTime,
        };

        let from_text = imp.from_entry.text().trim().to_string();
        let to_text = imp.to_entry.text().trim().to_string();
        let filter = StatsFilter {
            preset,
            from_date: (!from_text.is_empty()).then_some(from_text),
            to_date: (!to_text.is_empty()).then_some(to_text),
            contributor_email: None,
            exclude_merges: imp.no_merges_check.is_active(),
            exclude_bots: true,
        };

        let identity_terms: Vec<String> = imp
            .identity_entry
            .text()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let now = AppState::now_unix() as i64;
        let report =
            compute_personal_stats(&imp.repos_data.borrow(), &identity_terms, &filter, now);

        imp.kpi_commits_label
            .set_label(&report.total_commits.to_string());
        imp.kpi_lines_label.set_label(&format!(
            "+{} / -{}",
            format_compact(report.total_additions),
            format_compact(report.total_deletions)
        ));
        imp.kpi_repos_label
            .set_label(&report.active_repos.to_string());
        imp.kpi_days_label
            .set_label(&report.active_days.to_string());
        imp.kpi_streak_label.set_label(&format!(
            "{} d / {} d",
            report.current_streak_days, report.longest_streak_days
        ));

        imp.local_calendar.replace(report.calendar);
        imp.local_curve.replace(report.yearly_curve);
        self.refresh_yearly_visuals();

        if let Some(chart) = imp.lang_commit_chart.get() {
            chart.set_shares(report.languages_by_commit);
        }
        if let Some(chart) = imp.lang_repo_chart.get() {
            chart.set_shares(report.languages_by_repo);
        }

        imp.timeline_title_label.set_label(&report.timeline_title);
        if let Some(chart) = imp.timeline_chart.get() {
            chart.set_buckets(report.timeline);
        }
        if let Some(chart) = imp.weekday_chart.get() {
            chart.set_buckets(report.by_weekday);
        }
        if let Some(chart) = imp.hour_chart.get() {
            chart.set_buckets(report.by_hour);
        }

        clear_list_box(&imp.repos_list);
        for item in report.by_repo {
            let row_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            row_box.set_margin_top(8);
            row_box.set_margin_bottom(8);
            row_box.set_margin_start(12);
            row_box.set_margin_end(12);

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let name_lbl = gtk4::Label::builder()
                .label(&item.repo_name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            name_lbl.add_css_class("heading");

            let pct = f64::from(item.share_permille) / 10.0;
            let count_lbl = gtk4::Label::builder()
                .label(format!("{} commits ({pct:.1}%)", item.commits))
                .xalign(1.0)
                .build();
            count_lbl.add_css_class("caption");
            count_lbl.add_css_class("dim-label");

            top.append(&name_lbl);
            top.append(&count_lbl);

            let progress = gtk4::ProgressBar::new();
            progress.set_fraction(f64::from(item.share_permille) / 1000.0);
            progress.add_css_class("stats-progress");

            row_box.append(&top);
            row_box.append(&progress);

            let list_row = gtk4::ListBoxRow::new();
            list_row.set_child(Some(&row_box));
            list_row.set_activatable(true);

            let path = item.repo_path.clone();
            let view_weak = self.downgrade();
            let click = gtk4::GestureClick::new();
            click.connect_released(move |_, _, _, _| {
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.open_repo(path.clone());
                    }
                }
            });
            list_row.add_controller(click);

            imp.repos_list.append(&list_row);
        }
    }
}

fn format_compact(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
