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
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "JukuCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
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
        let canvas: Canvas = glib::Object::builder().property("overflow", gtk::Overflow::Hidden).build();
        canvas.set_size_request(width, height);
        let _ = canvas.imp().draw.set(Box::new(draw));
        canvas
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width() as f32, self.height() as f32)
    }

    /// The screen's pixels to one of GTK's.
    pub fn pixel_scale(&self) -> f32 {
        self.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale() as f32)
    }
}
