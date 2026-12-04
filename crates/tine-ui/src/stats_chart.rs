use std::cell::{Cell, RefCell};

use gtk4::glib;
use gtk4::graphene;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use tine_core::ChartBucket;

const CHART_MIN_HEIGHT: i32 = 165;
const PAD_LEFT: f64 = 38.0;
const PAD_RIGHT: f64 = 12.0;
const PAD_TOP: f64 = 14.0;
const PAD_BOTTOM: f64 = 24.0;

mod imp {
    use super::*;

    pub struct StatsBarChart {
        pub buckets: RefCell<Vec<ChartBucket>>,
        pub bar_color: Cell<(f64, f64, f64)>,
    }

    impl Default for StatsBarChart {
        fn default() -> Self {
            Self {
                buckets: RefCell::new(Vec::new()),
                bar_color: Cell::new((0.28, 0.58, 0.96)),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatsBarChart {
        const NAME: &'static str = "TineStatsBarChart";
        type Type = super::StatsBarChart;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for StatsBarChart {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_size_request(220, CHART_MIN_HEIGHT);
        }
    }

    impl WidgetImpl for StatsBarChart {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (220, 420, -1, -1),
                gtk4::Orientation::Vertical => (CHART_MIN_HEIGHT, CHART_MIN_HEIGHT, -1, -1),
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

            let plot_w = (w - PAD_LEFT - PAD_RIGHT).max(1.0);
            let plot_h = (h - PAD_TOP - PAD_BOTTOM).max(1.0);

            let buckets = self.buckets.borrow();
            if buckets.is_empty() {
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.45);
                cr.set_font_size(12.0);
                cr.move_to(PAD_LEFT, PAD_TOP + plot_h / 2.0);
                let _ = cr.show_text("Sin commits en el rango seleccionado");
                return;
            }

            let max_val = buckets.iter().map(|b| b.count).max().unwrap_or(1).max(1);

            // Subtle horizontal gridlines + Y labels (0, mid, max).
            cr.set_font_size(10.0);
            cr.set_line_width(1.0);
            for step in 0..=2 {
                let frac = f64::from(step) / 2.0;
                let y = PAD_TOP + plot_h * (1.0 - frac);
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.12);
                cr.move_to(PAD_LEFT, y);
                cr.line_to(w - PAD_RIGHT, y);
                let _ = cr.stroke();

                let val = ((max_val as f64) * frac).round() as usize;
                cr.set_source_rgba(fg_r, fg_g, fg_b, 0.55);
                cr.move_to(4.0, y + 3.5);
                let _ = cr.show_text(&val.to_string());
            }

            // Draw vertical bars.
            let n = buckets.len();
            let slot_w = plot_w / n as f64;
            let bar_w = (slot_w * 0.68).clamp(2.0, 34.0);
            let (br, bg, bb) = self.bar_color.get();

            for (i, bucket) in buckets.iter().enumerate() {
                if bucket.count == 0 {
                    continue;
                }
                let bar_h = ((bucket.count as f64 / max_val as f64) * plot_h).max(2.0);
                let x = PAD_LEFT + i as f64 * slot_w + (slot_w - bar_w) / 2.0;
                let y = PAD_TOP + plot_h - bar_h;

                cr.set_source_rgba(br, bg, bb, 0.88);
                cr.rectangle(x, y, bar_w, bar_h);
                let _ = cr.fill();
            }

            // Draw X-axis tick labels thinned to avoid overlap.
            let max_labels = ((plot_w / 46.0).floor() as usize).max(2);
            let step = (n / max_labels).max(1);
            cr.set_source_rgba(fg_r, fg_g, fg_b, 0.62);
            cr.set_font_size(10.0);

            for (i, bucket) in buckets.iter().enumerate() {
                if i % step != 0 && i != n - 1 {
                    continue;
                }
                let cx = PAD_LEFT + (i as f64 + 0.5) * slot_w;
                if let Ok(ext) = cr.text_extents(&bucket.label) {
                    let tx = (cx - ext.width() / 2.0).clamp(PAD_LEFT, w - PAD_RIGHT - ext.width());
                    cr.move_to(tx, h - 6.0);
                    let _ = cr.show_text(&bucket.label);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct StatsBarChart(ObjectSubclass<imp::StatsBarChart>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for StatsBarChart {
    fn default() -> Self {
        Self::new()
    }
}

impl StatsBarChart {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_bar_color(&self, r: f64, g: f64, b: f64) {
        self.imp().bar_color.set((r, g, b));
        self.queue_draw();
    }

    pub fn set_buckets(&self, buckets: Vec<ChartBucket>) {
        self.imp().buckets.replace(buckets);
        self.queue_draw();
    }
}
