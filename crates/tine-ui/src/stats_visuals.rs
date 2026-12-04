use std::cell::{Cell, RefCell};
use std::f64::consts::TAU;

use gtk4::cairo;
use gtk4::glib;
use gtk4::graphene;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use tine_core::{ymd_from_day_index, ChartBucket, ContributionCalendar, LanguageShare};

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -TAU / 4.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, TAU / 4.0);
    cr.arc(x + r, y + h - r, r, TAU / 4.0, TAU / 2.0);
    cr.arc(x + r, y + r, r, TAU / 2.0, 3.0 * TAU / 4.0);
    cr.close_path();
}

fn language_color(lang: &str, idx: usize) -> (f64, f64, f64) {
    match lang {
        "Vue" => (0.25, 0.72, 0.51),
        "TypeScript" => (0.19, 0.47, 0.78),
        "JavaScript" => (0.95, 0.87, 0.35),
        "Rust" => (0.87, 0.45, 0.25),
        "CSS" => (0.34, 0.24, 0.49),
        "SCSS" => (0.78, 0.33, 0.58),
        "Less" => (0.28, 0.38, 0.62),
        "HTML" => (0.89, 0.30, 0.15),
        "Python" => (0.21, 0.46, 0.67),
        "Go" => (0.00, 0.68, 0.85),
        "Java" => (0.69, 0.45, 0.10),
        "Kotlin" => (0.50, 0.32, 0.90),
        "Swift" => (0.94, 0.32, 0.22),
        "Dart" => (0.00, 0.71, 0.67),
        "Ruby" => (0.80, 0.20, 0.18),
        "PHP" => (0.31, 0.36, 0.58),
        "C#" => (0.41, 0.13, 0.47),
        "C" => (0.33, 0.33, 0.33),
        "C++" => (0.95, 0.29, 0.49),
        "Shell" => (0.54, 0.88, 0.32),
        "SQL" => (0.89, 0.55, 0.18),
        "Blueprint" => (0.21, 0.52, 0.89),
        "Svelte" => (1.00, 0.24, 0.00),
        "Otros" => (0.50, 0.54, 0.60),
        _ => {
            const FALLBACK: &[(f64, f64, f64)] = &[
                (0.28, 0.58, 0.96),
                (0.26, 0.76, 0.52),
                (0.95, 0.56, 0.24),
                (0.68, 0.45, 0.94),
                (0.92, 0.36, 0.48),
                (0.20, 0.75, 0.78),
            ];
            FALLBACK[idx % FALLBACK.len()]
        }
    }
}

// ---------------------------------------------------------------------------
// 1. ContributionHeatmap
// ---------------------------------------------------------------------------

mod heatmap_imp {
    use super::*;

    #[derive(Default)]
    pub struct ContributionHeatmap {
        pub calendar: RefCell<ContributionCalendar>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ContributionHeatmap {
        const NAME: &'static str = "TineContributionHeatmap";
        type Type = super::ContributionHeatmap;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for ContributionHeatmap {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_size_request(360, 146);
        }
    }

    impl WidgetImpl for ContributionHeatmap {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (360, 760, -1, -1),
                gtk4::Orientation::Vertical => (146, 146, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        #[allow(deprecated)]
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let height = widget.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let fg = widget.style_context().color();
            let fg_r = f64::from(fg.red());
            let fg_g = f64::from(fg.green());
            let fg_b = f64::from(fg.blue());

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            let cr = snapshot.append_cairo(&rect);
            let w = f64::from(width);
            let h = f64::from(height);

            let cal = self.calendar.borrow();
            if cal.counts.is_empty() {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.5);
                cr.set_font_size(12.0);
                cr.move_to(12.0, h / 2.0);
                let _ = cr.show_text("Sin actividad en el último año");
                return;
            }

            let num_weeks = cal.counts.len().div_ceil(7).max(1);
            let pad_left = 30.0;
            let pad_top = 18.0;
            let pad_right = 8.0;

            let avail_w = (w - pad_left - pad_right).max(1.0);
            let gap = 3.0;
            let cell_size = ((avail_w / num_weeks as f64) - gap).clamp(4.0, 11.0);
            let step = cell_size + gap;
            let grid_w = num_weeks as f64 * step - gap;
            let origin_x = pad_left + ((avail_w - grid_w) / 2.0).max(0.0);

            // Weekday labels on the left (Lun, Mié, Vie -> row 1, 3, 5).
            cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
            cr.set_font_size(10.0);
            for (row, label) in [(1usize, "Lun"), (3, "Mié"), (5, "Vie")] {
                let y = pad_top + row as f64 * step + cell_size * 0.8;
                cr.move_to(2.0, y);
                let _ = cr.show_text(label);
            }

            // Month headers along the top on first week where the month changes.
            const MONTHS: [&str; 12] = [
                "Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov", "Dic",
            ];
            let mut prev_month: Option<u32> = None;
            let mut last_label_x = -100.0_f64;
            for week in 0..num_weeks {
                let day = cal.start_day + (week as i64) * 7;
                let (_, m, _) = ymd_from_day_index(day);
                if prev_month != Some(m) {
                    prev_month = Some(m);
                    let x = origin_x + week as f64 * step;
                    if x - last_label_x >= 26.0 && x + 22.0 <= w {
                        let name = MONTHS
                            .get((m.saturating_sub(1)) as usize)
                            .copied()
                            .unwrap_or("");
                        cr.move_to(x, 12.0);
                        let _ = cr.show_text(name);
                        last_label_x = x;
                    }
                }
            }

            let max_count = cal.counts.iter().copied().max().unwrap_or(0);
            const LEVELS: [(f64, f64, f64); 4] = [
                (0.05, 0.27, 0.16),
                (0.0, 0.43, 0.20),
                (0.15, 0.65, 0.25),
                (0.22, 0.83, 0.33),
            ];

            for (idx, &count) in cal.counts.iter().enumerate() {
                let week = idx / 7;
                let row = idx % 7;
                let x = origin_x + week as f64 * step;
                let y = pad_top + row as f64 * step;

                rounded_rect(&cr, x, y, cell_size, cell_size, 2.0);
                if count == 0 || max_count == 0 {
                    cr.set_source_rgba(fg_r, fg_g, fg_b, 0.08);
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(fg_r, fg_g, fg_b, 0.14);
                    cr.set_line_width(0.8);
                    let _ = cr.stroke();
                } else {
                    let frac = count as f64 / max_count as f64;
                    let level = if frac <= 0.25 {
                        0
                    } else if frac <= 0.50 {
                        1
                    } else if frac <= 0.75 {
                        2
                    } else {
                        3
                    };
                    let (r, g, b) = LEVELS[level];
                    cr.set_source_rgb(r, g, b);
                    let _ = cr.fill();
                }
            }

            // Bottom legend: "Menos [][][][][] Más"
            let legend_y = pad_top + 7.0 * step + 6.0;
            if legend_y + cell_size <= h {
                let sq = cell_size.min(10.0);
                let total_legend_w = 34.0 + 5.0 * (sq + 3.0) + 26.0;
                let mut lx = (origin_x + grid_w - total_legend_w).max(pad_left);

                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.58);
                cr.set_font_size(9.5);
                cr.move_to(lx, legend_y + sq * 0.85);
                let _ = cr.show_text("Menos");
                lx += 34.0;

                // Empty cell sample
                rounded_rect(&cr, lx, legend_y, sq, sq, 2.0);
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.08);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.14);
                cr.set_line_width(0.8);
                let _ = cr.stroke();
                lx += sq + 3.0;

                for (r, g, b) in LEVELS {
                    rounded_rect(&cr, lx, legend_y, sq, sq, 2.0);
                    cr.set_source_rgb(r, g, b);
                    let _ = cr.fill();
                    lx += sq + 3.0;
                }

                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.58);
                cr.move_to(lx + 2.0, legend_y + sq * 0.85);
                let _ = cr.show_text("Más");
            }
        }
    }
}

glib::wrapper! {
    pub struct ContributionHeatmap(ObjectSubclass<heatmap_imp::ContributionHeatmap>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for ContributionHeatmap {
    fn default() -> Self {
        Self::new()
    }
}

impl ContributionHeatmap {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_calendar(&self, calendar: ContributionCalendar) {
        self.imp().calendar.replace(calendar);
        self.queue_draw();
    }
}

// ---------------------------------------------------------------------------
// 2. SmoothAreaChart
// ---------------------------------------------------------------------------

mod area_imp {
    use super::*;

    #[derive(Default)]
    pub struct SmoothAreaChart {
        pub buckets: RefCell<Vec<ChartBucket>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SmoothAreaChart {
        const NAME: &'static str = "TineSmoothAreaChart";
        type Type = super::SmoothAreaChart;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for SmoothAreaChart {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_size_request(260, 170);
        }
    }

    impl WidgetImpl for SmoothAreaChart {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (260, 520, -1, -1),
                gtk4::Orientation::Vertical => (170, 170, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        #[allow(deprecated)]
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let height = widget.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let fg = widget.style_context().color();
            let fg_r = f64::from(fg.red());
            let fg_g = f64::from(fg.green());
            let fg_b = f64::from(fg.blue());

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            let cr = snapshot.append_cairo(&rect);
            let w = f64::from(width);
            let h = f64::from(height);

            let pad_left = 12.0;
            let pad_right = 40.0;
            let pad_top = 14.0;
            let pad_bottom = 24.0;
            let plot_w = (w - pad_left - pad_right).max(1.0);
            let plot_h = (h - pad_top - pad_bottom).max(1.0);

            let buckets = self.buckets.borrow();
            if buckets.is_empty() {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.5);
                cr.set_font_size(12.0);
                cr.move_to(pad_left, pad_top + plot_h / 2.0);
                let _ = cr.show_text("Sin commits en el último año");
                return;
            }

            let max_val = buckets.iter().map(|b| b.count).max().unwrap_or(1).max(1);

            // Horizontal gridlines with Y labels on the right (0, mid, max).
            cr.set_font_size(10.0);
            cr.set_line_width(1.0);
            for step in 0..=2 {
                let frac = f64::from(step) / 2.0;
                let y = pad_top + plot_h * (1.0 - frac);
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.12);
                cr.move_to(pad_left, y);
                cr.line_to(pad_left + plot_w, y);
                let _ = cr.stroke();

                let val = ((max_val as f64) * frac).round() as usize;
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.58);
                cr.move_to(pad_left + plot_w + 6.0, y + 3.5);
                let _ = cr.show_text(&val.to_string());
            }

            let n = buckets.len();
            let points: Vec<(f64, f64)> = if n == 1 {
                let y = pad_top + plot_h * (1.0 - buckets[0].count as f64 / max_val as f64);
                vec![(pad_left, y), (pad_left + plot_w, y)]
            } else {
                buckets
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        let x = pad_left + (i as f64 / (n - 1) as f64) * plot_w;
                        let y = pad_top + plot_h * (1.0 - b.count as f64 / max_val as f64);
                        (x, y)
                    })
                    .collect()
            };

            let baseline_y = pad_top + plot_h;

            // Build smooth cubic Bézier path for top stroke and area fill.
            let trace_curve = |cr: &cairo::Context| {
                cr.move_to(points[0].0, points[0].1);
                for win in points.windows(2) {
                    let (x0, y0) = win[0];
                    let (x1, y1) = win[1];
                    let cx = (x0 + x1) / 2.0;
                    cr.curve_to(cx, y0, cx, y1, x1, y1);
                }
            };

            // Area fill
            cr.new_path();
            trace_curve(&cr);
            cr.line_to(points.last().expect("non-empty").0, baseline_y);
            cr.line_to(points[0].0, baseline_y);
            cr.close_path();
            cr.set_source_rgba(0.22, 0.78, 0.40, 0.45);
            let _ = cr.fill();

            // Top line
            cr.new_path();
            trace_curve(&cr);
            cr.set_source_rgba(0.22, 0.78, 0.40, 0.95);
            cr.set_line_width(2.0);
            let _ = cr.stroke();

            // X-axis tick labels (YY/MM) thinned evenly.
            let max_labels = ((plot_w / 62.0).floor() as usize).max(2);
            let step = (n / max_labels).max(1);
            cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
            cr.set_font_size(10.0);
            for (i, b) in buckets.iter().enumerate() {
                if i % step != 0 && i != n - 1 {
                    continue;
                }
                let x = if n == 1 {
                    pad_left + plot_w / 2.0
                } else {
                    pad_left + (i as f64 / (n - 1) as f64) * plot_w
                };
                if let Ok(ext) = cr.text_extents(&b.label) {
                    let tx =
                        (x - ext.width() / 2.0).clamp(pad_left, pad_left + plot_w - ext.width());
                    cr.move_to(tx, h - 6.0);
                    let _ = cr.show_text(&b.label);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct SmoothAreaChart(ObjectSubclass<area_imp::SmoothAreaChart>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for SmoothAreaChart {
    fn default() -> Self {
        Self::new()
    }
}

impl SmoothAreaChart {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_buckets(&self, buckets: Vec<ChartBucket>) {
        self.imp().buckets.replace(buckets);
        self.queue_draw();
    }
}

// ---------------------------------------------------------------------------
// 3. DonutChart
// ---------------------------------------------------------------------------

mod donut_imp {
    use super::*;

    #[derive(Default)]
    pub struct DonutChart {
        pub shares: RefCell<Vec<LanguageShare>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DonutChart {
        const NAME: &'static str = "TineDonutChart";
        type Type = super::DonutChart;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for DonutChart {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_size_request(240, 175);
        }
    }

    impl WidgetImpl for DonutChart {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (240, 360, -1, -1),
                gtk4::Orientation::Vertical => (175, 175, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        #[allow(deprecated)]
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let height = widget.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let fg = widget.style_context().color();
            let fg_r = f64::from(fg.red());
            let fg_g = f64::from(fg.green());
            let fg_b = f64::from(fg.blue());

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            let cr = snapshot.append_cairo(&rect);
            let w = f64::from(width);
            let h = f64::from(height);

            let raw = self.shares.borrow();
            let total: usize = raw.iter().map(|s| s.count).sum();
            if raw.is_empty() || total == 0 {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.5);
                cr.set_font_size(12.0);
                cr.move_to(12.0, h / 2.0);
                let _ = cr.show_text("Sin datos de lenguajes");
                return;
            }

            // Group everything beyond top 5 into "Otros".
            let mut grouped: Vec<LanguageShare> = Vec::with_capacity(6);
            let mut others = 0usize;
            for (idx, item) in raw.iter().enumerate() {
                if idx < 5 {
                    grouped.push(item.clone());
                } else {
                    others += item.count;
                }
            }
            if others > 0 {
                grouped.push(LanguageShare {
                    language: "Otros".to_string(),
                    count: others,
                });
            }

            // Left legend + right donut ring.
            let outer_r = ((h - 20.0) / 2.0).min(w * 0.24).max(28.0);
            let inner_r = outer_r * 0.56;
            let cx = w - outer_r - 16.0;
            let cy = h / 2.0;

            let row_h = 22.0;
            let legend_total_h = grouped.len() as f64 * row_h;
            let start_y = ((h - legend_total_h) / 2.0).max(8.0);
            cr.set_font_size(11.5);

            for (idx, item) in grouped.iter().enumerate() {
                let (r, g, b) = language_color(&item.language, idx);
                let y = start_y + idx as f64 * row_h;

                rounded_rect(&cr, 8.0, y + 3.0, 10.0, 10.0, 2.5);
                cr.set_source_rgb(r, g, b);
                let _ = cr.fill();

                let pct = (item.count as f64 * 100.0) / total as f64;
                let text = format!("{} ({pct:.1}%)", item.language);
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.88);
                cr.move_to(24.0, y + 12.5);
                let _ = cr.show_text(&text);
            }

            let mut angle = -TAU / 4.0;
            for (idx, item) in grouped.iter().enumerate() {
                let sweep = (item.count as f64 / total as f64) * TAU;
                let (r, g, b) = language_color(&item.language, idx);

                cr.new_path();
                cr.arc(cx, cy, outer_r, angle, angle + sweep);
                cr.arc_negative(cx, cy, inner_r, angle + sweep, angle);
                cr.close_path();

                cr.set_source_rgb(r, g, b);
                let _ = cr.fill_preserve();

                if grouped.len() > 1 {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
                    cr.set_line_width(1.2);
                    let _ = cr.stroke();
                } else {
                    cr.new_path();
                }
                angle += sweep;
            }
        }
    }
}

glib::wrapper! {
    pub struct DonutChart(ObjectSubclass<donut_imp::DonutChart>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for DonutChart {
    fn default() -> Self {
        Self::new()
    }
}

impl DonutChart {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_shares(&self, shares: Vec<LanguageShare>) {
        self.imp().shares.replace(shares);
        self.queue_draw();
    }
}

// ---------------------------------------------------------------------------
// 4. ActivityCrossChart
// ---------------------------------------------------------------------------

mod cross_imp {
    use super::*;

    #[derive(Default)]
    pub struct ActivityCrossChart {
        /// `[commits, pull_requests, reviews, issues]` in permille (0..=1000).
        pub permille: Cell<[u32; 4]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ActivityCrossChart {
        const NAME: &'static str = "TineActivityCrossChart";
        type Type = super::ActivityCrossChart;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for ActivityCrossChart {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_size_request(220, 180);
        }
    }

    impl WidgetImpl for ActivityCrossChart {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (220, 280, -1, -1),
                gtk4::Orientation::Vertical => (180, 180, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        #[allow(deprecated)]
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let height = widget.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let fg = widget.style_context().color();
            let fg_r = f64::from(fg.red());
            let fg_g = f64::from(fg.green());
            let fg_b = f64::from(fg.blue());

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            let cr = snapshot.append_cairo(&rect);
            let w = f64::from(width);
            let h = f64::from(height);

            let cx = w / 2.0;
            let cy = h / 2.0;
            let max_r = (w.min(h) * 0.28).max(24.0);
            let min_r = 4.0;

            // Axes: left = commits, top = reviews, right = issues, bottom = pull_requests.
            cr.set_source_rgba(0.22, 0.78, 0.40, 0.45);
            cr.set_line_width(1.6);
            cr.move_to(cx - max_r, cy);
            cr.line_to(cx + max_r, cy);
            cr.move_to(cx, cy - max_r);
            cr.line_to(cx, cy + max_r);
            let _ = cr.stroke();

            let [commits_pm, prs_pm, reviews_pm, issues_pm] = self.permille.get();
            let r_left = min_r + (f64::from(commits_pm) / 1000.0) * (max_r - min_r);
            let r_top = min_r + (f64::from(reviews_pm) / 1000.0) * (max_r - min_r);
            let r_right = min_r + (f64::from(issues_pm) / 1000.0) * (max_r - min_r);
            let r_bottom = min_r + (f64::from(prs_pm) / 1000.0) * (max_r - min_r);

            let pts = [
                (cx - r_left, cy),
                (cx, cy - r_top),
                (cx + r_right, cy),
                (cx, cy + r_bottom),
            ];

            // Translucent polygon connecting the 4 vertices.
            cr.new_path();
            cr.move_to(pts[0].0, pts[0].1);
            for &(px, py) in &pts[1..] {
                cr.line_to(px, py);
            }
            cr.close_path();
            cr.set_source_rgba(0.22, 0.78, 0.40, 0.30);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.22, 0.78, 0.40, 0.90);
            cr.set_line_width(2.0);
            let _ = cr.stroke();

            // Glowing vertex dots.
            for (px, py) in pts {
                cr.set_source_rgba(0.22, 0.83, 0.33, 0.35);
                cr.arc(px, py, 5.5, 0.0, TAU);
                let _ = cr.fill();
                cr.set_source_rgb(0.95, 1.0, 0.96);
                cr.arc(px, py, 2.5, 0.0, TAU);
                let _ = cr.fill();
            }

            // Axis labels + percentages.
            let fmt_pct = |pm: u32| format!("{}%", (pm as f64 / 10.0).round() as u32);
            cr.set_font_size(10.5);

            // Top: Code review
            let top_pct = fmt_pct(reviews_pm);
            if let Ok(ext) = cr.text_extents(&top_pct) {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.88);
                cr.move_to(cx - ext.width() / 2.0, cy - max_r - 20.0);
                let _ = cr.show_text(&top_pct);
            }
            if let Ok(ext) = cr.text_extents("Code review") {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
                cr.move_to(cx - ext.width() / 2.0, cy - max_r - 7.0);
                let _ = cr.show_text("Code review");
            }

            // Bottom: Pull requests
            let bot_pct = fmt_pct(prs_pm);
            if let Ok(ext) = cr.text_extents(&bot_pct) {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.88);
                cr.move_to(cx - ext.width() / 2.0, cy + max_r + 14.0);
                let _ = cr.show_text(&bot_pct);
            }
            if let Ok(ext) = cr.text_extents("Pull requests") {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
                cr.move_to(cx - ext.width() / 2.0, cy + max_r + 27.0);
                let _ = cr.show_text("Pull requests");
            }

            // Left: Commits
            let left_pct = fmt_pct(commits_pm);
            if let Ok(ext) = cr.text_extents(&left_pct) {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.88);
                cr.move_to((cx - max_r - ext.width() - 8.0).max(2.0), cy - 3.0);
                let _ = cr.show_text(&left_pct);
            }
            if let Ok(ext) = cr.text_extents("Commits") {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
                cr.move_to((cx - max_r - ext.width() - 8.0).max(2.0), cy + 11.0);
                let _ = cr.show_text("Commits");
            }

            // Right: Issues
            let right_pct = fmt_pct(issues_pm);
            cr.set_source_rgba(fg_r, fg_g, fg_b, 0.88);
            cr.move_to(cx + max_r + 8.0, cy - 3.0);
            let _ = cr.show_text(&right_pct);
            cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
            cr.move_to(cx + max_r + 8.0, cy + 11.0);
            let _ = cr.show_text("Issues");
        }
    }
}

glib::wrapper! {
    pub struct ActivityCrossChart(ObjectSubclass<cross_imp::ActivityCrossChart>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for ActivityCrossChart {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityCrossChart {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_permille(&self, values: [u32; 4]) {
        self.imp().permille.set(values);
        self.queue_draw();
    }
}
