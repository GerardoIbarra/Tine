use std::cell::{Cell, RefCell};

use gtk4::cairo;
use gtk4::glib;
use gtk4::graphene;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use tine_core::GraphRowLayout;

const LANE_WIDTH: f64 = 14.0;
const HORIZONTAL_PADDING: f64 = 8.0;
const MAX_VISIBLE_LANES: usize = 12;
const ROW_MIN_HEIGHT: i32 = 30;

/// Harmonious high-contrast palette suitable for both Adwaita Dark and Light themes.
const LANE_PALETTE: &[(f64, f64, f64)] = &[
    (0.38, 0.65, 0.98), // Blue
    (0.34, 0.82, 0.56), // Emerald
    (0.96, 0.66, 0.27), // Amber
    (0.75, 0.52, 0.96), // Purple
    (0.95, 0.45, 0.45), // Coral
    (0.29, 0.79, 0.85), // Cyan
    (0.94, 0.52, 0.76), // Pink
    (0.67, 0.83, 0.34), // Lime
];

fn lane_color(index: usize) -> (f64, f64, f64) {
    LANE_PALETTE[index % LANE_PALETTE.len()]
}

fn lane_x(lane: usize) -> f64 {
    HORIZONTAL_PADDING + (lane as f64 + 0.5) * LANE_WIDTH
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GraphCell {
        pub layout: RefCell<Option<GraphRowLayout>>,
        pub total_lanes: Cell<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GraphCell {
        const NAME: &'static str = "TineGraphCell";
        type Type = super::GraphCell;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for GraphCell {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_vexpand(true);
            obj.set_valign(gtk4::Align::Fill);
            obj.set_overflow(gtk4::Overflow::Hidden);
        }
    }

    impl WidgetImpl for GraphCell {
        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => {
                    let lanes = self.total_lanes.get().clamp(1, MAX_VISIBLE_LANES);
                    let width =
                        (lanes as f64 * LANE_WIDTH + HORIZONTAL_PADDING * 2.0).ceil() as i32;
                    (width, width, -1, -1)
                }
                gtk4::Orientation::Vertical => (ROW_MIN_HEIGHT, ROW_MIN_HEIGHT, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let height = widget.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let layout_ref = self.layout.borrow();
            let Some(layout) = layout_ref.as_ref() else {
                return;
            };

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            let cr = snapshot.append_cairo(&rect);
            let h = f64::from(height);
            let mid_y = h / 2.0;

            cr.set_line_width(2.0);
            cr.set_line_cap(cairo::LineCap::Butt);

            // Draw incoming edges (top edge -> vertical center).
            for edge in &layout.top_edges {
                let (r, g, b) = lane_color(edge.color_index);
                cr.set_source_rgb(r, g, b);
                let x1 = lane_x(edge.from_lane);
                let x2 = lane_x(edge.to_lane);
                cr.move_to(x1, 0.0);
                if edge.from_lane == edge.to_lane {
                    cr.line_to(x2, mid_y);
                } else {
                    cr.curve_to(x1, mid_y * 0.55, x2, mid_y * 0.45, x2, mid_y);
                }
                let _ = cr.stroke();
            }

            // Draw outgoing edges (vertical center -> bottom edge).
            for edge in &layout.bottom_edges {
                let (r, g, b) = lane_color(edge.color_index);
                cr.set_source_rgb(r, g, b);
                let x1 = lane_x(edge.from_lane);
                let x2 = lane_x(edge.to_lane);
                cr.move_to(x1, mid_y);
                if edge.from_lane == edge.to_lane {
                    cr.line_to(x2, h);
                } else {
                    cr.curve_to(
                        x1,
                        mid_y + (h - mid_y) * 0.45,
                        x2,
                        mid_y + (h - mid_y) * 0.55,
                        x2,
                        h,
                    );
                }
                let _ = cr.stroke();
            }

            // Draw the commit node dot on top of edges.
            let cx = lane_x(layout.lane);
            let (r, g, b) = lane_color(layout.color_index);
            cr.set_source_rgb(r, g, b);

            if layout.is_merge {
                cr.arc(cx, mid_y, 4.6, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
                cr.arc(cx, mid_y, 2.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            } else {
                cr.arc(cx, mid_y, 3.8, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
    }
}

glib::wrapper! {
    pub struct GraphCell(ObjectSubclass<imp::GraphCell>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for GraphCell {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphCell {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_layout(&self, layout: GraphRowLayout, total_lanes: usize) {
        let imp = self.imp();
        let prev_lanes = imp.total_lanes.replace(total_lanes);
        imp.layout.replace(Some(layout));
        if prev_lanes != total_lanes {
            self.queue_resize();
        }
        self.queue_draw();
    }
}
