//! Replays the core's keyboard and printer pictures (spec §6.4, §6.10) with
//! Cairo.

use gtk::prelude::*;
use gtk::{cairo, pango};
use juku::keyboard::drawing::{Label, Op, ops};

/// 0xRRGGBBAA as Cairo takes it.
pub fn channels(rgba: u32) -> (f64, f64, f64, f64) {
    let channel = |shift: u32| ((rgba >> shift) & 0xFF) as f64 / 255.0;
    (channel(24), channel(16), channel(8), channel(0))
}

fn set_color(ctx: &cairo::Context, rgba: u32) {
    let (r, g, b, a) = channels(rgba);
    ctx.set_source_rgba(r, g, b, a);
}

/// Fills the path with a gradient that goes on at both ends.
fn fill_gradient(ctx: &cairo::Context, gradient: &cairo::Gradient, stops: &[(f32, u32)]) -> Result<(), cairo::Error> {
    for &(offset, rgba) in stops {
        let (r, g, b, a) = channels(rgba);
        gradient.add_color_stop_rgba(offset as f64, r, g, b, a);
    }

    gradient.set_extend(cairo::Extend::Pad);
    ctx.set_source(gradient)?;
    ctx.fill()
}

/// Where a picture of `size` goes in a view of `view`, as large as fits and
/// centered: its left and top edges and its scale.
pub fn fit(view: (f64, f64), size: (f32, f32)) -> (f64, f64, f64) {
    let (width, height) = (size.0 as f64, size.1 as f64);
    let scale = (view.0 / width).min(view.1 / height);
    ((view.0 - width * scale) / 2.0, (view.1 - height * scale) / 2.0, scale)
}

/// Draws `picture` with the context's transformation. `widget` gives the
/// interface font for the key labels, whose texts `labels` gives by keycap.
pub fn replay(ctx: &cairo::Context, widget: &gtk::Widget, picture: &[u8], labels: &dyn Fn(u16) -> Option<String>) -> Result<(), cairo::Error> {
    let (f, mut at) = (f64::from, (0.0, 0.0));
    ctx.set_fill_rule(cairo::FillRule::Winding);
    ctx.set_line_cap(cairo::LineCap::Butt);
    ctx.set_line_join(cairo::LineJoin::Miter);
    ctx.new_path();

    for op in ops(picture) {
        match op {
            Op::Background(rgba) => {
                set_color(ctx, rgba);
                ctx.paint()?;
            }
            Op::Move(x, y) => {
                ctx.move_to(f(x), f(y));
                at = (f(x), f(y));
            }
            Op::Line(x, y) => {
                ctx.line_to(f(x), f(y));
                at = (f(x), f(y));
            }
            // Cairo has cubic curves only.
            Op::Quad(cx, cy, x, y) => {
                let (c, to) = ((f(cx), f(cy)), (f(x), f(y)));
                let control = |p: (f64, f64)| (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
                let (a, b) = (control(at), control(to));
                ctx.curve_to(a.0, a.1, b.0, b.1, to.0, to.1);
                at = to;
            }
            Op::Cubic(ax, ay, bx, by, x, y) => {
                ctx.curve_to(f(ax), f(ay), f(bx), f(by), f(x), f(y));
                at = (f(x), f(y));
            }
            Op::Close => ctx.close_path(),
            Op::Fill(rgba) => {
                set_color(ctx, rgba);
                ctx.fill()?;
            }
            Op::Linear { from, to, stops } => {
                fill_gradient(ctx, &cairo::LinearGradient::new(f(from.0), f(from.1), f(to.0), f(to.1)), &stops)?;
            }
            Op::Radial { center: (x, y), radius, stops } => {
                fill_gradient(ctx, &cairo::RadialGradient::new(f(x), f(y), 0.0, f(x), f(y), f(radius)), &stops)?;
            }
            Op::Stroke { width, color } => {
                set_color(ctx, color);
                ctx.set_line_width(f(width));
                ctx.stroke()?;
            }
            Op::Label(l) => {
                if let Some(text) = labels(l.index).filter(|t| !t.is_empty()) {
                    label(ctx, widget, &l, &text)?;
                }
            }
        }
    }

    Ok(())
}

/// A key label (`juku::keyboard::drawing`, LABEL).
fn label(ctx: &cairo::Context, widget: &gtk::Widget, l: &Label, text: &str) -> Result<(), cairo::Error> {
    let layout = widget.create_pango_layout(Some(text));
    let mut font = widget.pango_context().font_description().unwrap_or_default();
    font.set_weight(pango::Weight::Semibold);
    let mut measure = |size: f32| {
        font.set_absolute_size(f64::from(size) * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        let (_, extents) = layout.extents();
        (extents.width() as f32 / pango::SCALE as f32, extents.height() as f32 / pango::SCALE as f32)
    };
    let (mut width, mut height) = measure(l.font_size);

    if width + l.padding > l.max_width && width > 0.0 {
        (width, height) = measure(l.font_size * (l.max_width - l.padding) / width);
    }

    let f = f64::from;
    let chip = l.height.max(width.ceil() + l.padding);
    let (left, top, right, bottom, r) = (f(l.center_x - chip / 2.0), f(l.top), f(l.center_x + chip / 2.0), f(l.top + l.height), f(l.radius));
    let quarter = std::f64::consts::FRAC_PI_2;
    ctx.new_path();
    ctx.arc(right - r, top + r, r, -quarter, 0.0);
    ctx.arc(right - r, bottom - r, r, 0.0, quarter);
    ctx.arc(left + r, bottom - r, r, quarter, 2.0 * quarter);
    ctx.arc(left + r, top + r, r, 2.0 * quarter, 3.0 * quarter);
    ctx.close_path();
    set_color(ctx, l.fill);
    ctx.fill()?;

    set_color(ctx, l.text);
    ctx.move_to(f(l.center_x - width / 2.0), f(l.top + (l.height - height) / 2.0));
    pangocairo::functions::update_layout(ctx, &layout);
    pangocairo::functions::show_layout(ctx, &layout);
    ctx.new_path();
    Ok(())
}
