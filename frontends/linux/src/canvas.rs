//! A widget that draws itself with a function, as `GtkDrawingArea` does, but
//! from GTK's render nodes: a texture among them stays on the graphics
//! processor from one frame to the next.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

type Draw = Box<dyn Fn(&Canvas, &gtk::Snapshot)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub draw: std::cell::OnceCell<Draw>,
        /// Its height for a width of 1, or 0 when the two do not depend on
        /// each other.
        pub shape: std::cell::Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "JukuCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            if self.shape.get() > 0.0 { gtk::SizeRequestMode::HeightForWidth } else { gtk::SizeRequestMode::ConstantSize }
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let height = match orientation {
                gtk::Orientation::Vertical => (for_size.max(0) as f32 * self.shape.get()).round() as i32,
                _ => 0,
            };
            (height, height, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if let Some(draw) = self.draw.get() {
                draw(&self.obj(), snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    /// A widget at least `width` × `height`, drawn by `draw`, which is given
    /// the widget, and cut off at its edges.
    pub fn new(width: i32, height: i32, draw: impl Fn(&Canvas, &gtk::Snapshot) + 'static) -> Canvas {
        let canvas: Canvas = glib::Object::builder().property("overflow", gtk::Overflow::Hidden).property("css-classes", ["canvas"].as_slice()).build();
        canvas.set_size_request(width, height);
        let _ = canvas.imp().draw.set(Box::new(draw));
        canvas
    }

    /// A widget at least `width` wide, and `shape` times as high as it is
    /// wide.
    pub fn with_shape(width: i32, shape: f32, draw: impl Fn(&Canvas, &gtk::Snapshot) + 'static) -> Canvas {
        let canvas = Canvas::new(width, -1, draw);
        canvas.imp().shape.set(shape);
        canvas
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width() as f32, self.height() as f32)
    }

    /// Whether the theme is light: its text is darker than a middle gray.
    /// The widget's color is the theme's text color, which `.canvas` in
    /// tool_window.css sets: the inherited one is paler while the window is
    /// inactive.
    pub fn is_light(&self) -> bool {
        let text = self.color();
        0.299 * text.red() + 0.587 * text.green() + 0.114 * text.blue() < 0.5
    }

    /// The screen's pixels to one of GTK's.
    pub fn pixel_scale(&self) -> f32 {
        self.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale() as f32)
    }
}
