use gpui_kit::{
    base::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    *,
};
use std::{cell::Cell, rc::Rc};

pub enum Style {
    Regular,
    Compact,
}

pub fn bar(
    id: &'static str,
    handle: &(impl ScrollbarHandle + Clone),
    style: Style,
    cx: &App,
) -> Scrollbar {
    let ink = component::Theme::global(cx).foreground;
    let compact = matches!(style, Style::Compact);
    let width = if compact { 4. } else { 6. };
    let bar = Scrollbar::vertical(handle).id(id).styles(|s| {
        s.track(|t| {
            t.width(px(width + 6.))
                .bg(transparent_black())
                .border_color(transparent_black())
        })
        .thumb(|t| {
            t.width(px(width))
                .radius(px(4.))
                .inset(px(if compact { 2. } else { 3. }))
                .bg(ink.alpha(0.30))
        })
        .thumb_hover(|t| t.width(px(width + 2.)).bg(ink.alpha(0.50)))
        .thumb_active(|t| t.width(px(width + 2.)).bg(ink.alpha(0.68)))
    });
    if compact {
        bar.mode(ScrollbarMode::Hover)
    } else if cfg!(target_os = "macos") {
        bar
    } else {
        bar.mode(ScrollbarMode::Always)
    }
}

// The track spans the page, even when a fixed header or padding makes
// the scrollable viewport shorter. Scale both directions by the same ratio.
#[derive(Clone)]
struct Page<H> {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    content: H,
}

impl<H: ScrollbarHandle> Page<H> {
    fn scale(&self) -> f32 {
        self.bounds.get().size.height.max(px(1.))
            / self.content.viewport_bounds().size.height.max(px(1.))
    }
}

impl<H: ScrollbarHandle> ScrollbarHandle for Page<H> {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    fn content_size(&self) -> Size<Pixels> {
        let mut size = self.bounds.get().size;
        size.height += (self.content.content_size().height
            - self.content.viewport_bounds().size.height)
            * self.scale();
        size
    }

    fn offset(&self) -> Point<Pixels> {
        point(px(0.), self.content.offset().y * self.scale())
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.content
            .set_offset(point(px(0.), offset.y / self.scale()));
    }
}

pub fn page(id: &'static str, content: impl ScrollbarHandle + Clone, cx: &App) -> Div {
    let bounds = Rc::new(Cell::default());
    let handle = Page {
        bounds: bounds.clone(),
        content,
    };
    div()
        .absolute()
        .inset_0()
        .child(
            canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .child(bar(id, &handle, Style::Regular, cx))
}
