//! Typage: fingers on the pages. One finger scrolls them, and glides on when lifted at speed; two
//! move and zoom them whatever the tool; a page shown alone turns when it is swiped past its edge.
//!
//! egui gives the first finger down as the mouse, so a finger's drag would select text or draw as
//! a mouse's does. While it scrolls, the press is taken from the pages as Escape takes it
//! ([`DocView::cancel_pointer_gestures`]); a tap stays a click. A drag stays the tool's when the
//! tool draws, when it is on something selected (a comment, a field) or a handle of it, and after
//! a double tap on text, which selects. Windows reports a pen as a finger, so it scrolls too.

use egui::{Rect, Vec2};

use super::DocView;
use crate::QuickTool;
use crate::page_router::{CommentPart, Owner};

/// How far a page shown alone is swiped to turn it, in points.
const SWIPE: f32 = 60.0;

/// What the fingers on the pages are doing, until the last drag frame.
#[derive(Debug, Default)]
pub(crate) struct Touch {
    /// What the drag in progress is; `None` before it is known.
    drag: Option<Drag>,
    /// How far the content moves this frame.
    pub moved: Vec2,
    /// Whether the last press was a finger's.
    pub pressed: bool,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// The tool's, or of what it began on.
    Tool,
    Scroll {
        /// How far the finger went.
        total: Vec2,
        /// A second finger came: it doesn't turn pages or glide.
        pinched: bool,
        /// The page shown alone and the edges that showed as it began: top, bottom, left, right.
        edges: Option<(usize, [bool; 4])>,
    },
}

/// Whether a finger's drag with `tool` scrolls, its press being on `owner` (of `page`).
fn scrolls(view: &DocView, tool: QuickTool, press: Option<(Option<usize>, Option<Owner>, bool)>) -> bool {
    if tool == QuickTool::Hand {
        return true;
    }
    if !matches!(tool, QuickTool::Select | QuickTool::Typst | QuickTool::Stamp(_) | QuickTool::CustomStamp(_)) {
        return false;
    }
    let Some((page, owner, declines)) = press else { return false };
    declines
        || match owner {
            None | Some(Owner::Link { .. } | Owner::TextLink { .. } | Owner::Field { .. }) => true,
            Some(Owner::Comment { index, part: CommentPart::Body }) => !page.is_some_and(|p| view.comments.is_selected((p, index))),
            Some(Owner::PrepareField { .. }) => view.prepare.selected.is_none(),
            Some(_) => false,
        }
}

/// Reads this frame's fingers, before the pages are laid out: how far they move the content
/// ([`Touch::moved`]), a pinch's zoom, and what lifting them does. `enabled`: nothing covers the
/// pages. `glide`: a lift at speed may glide on.
pub(super) fn update(ui: &egui::Ui, view: &mut DocView, tool: QuickTool, enabled: bool, glide: bool) {
    view.touch.moved = Vec2::ZERO;
    let ctx = ui.ctx();
    if let Some(by_finger) = ui.input(|i| i.pointer.any_pressed().then(|| i.any_touches())) {
        view.touch.pressed = by_finger;
    }
    let id = view.page_widget.filter(|_| enabled);
    let dragged = id.is_some_and(|id| ctx.is_being_dragged(id));
    let held = dragged || id.is_some_and(|id| ctx.read_response(id).is_some_and(|r| r.is_pointer_button_down_on()));
    let (now, touching, multi, delta, origin, total_delta) =
        ui.input(|i| (i.time, i.any_touches(), i.multi_touch(), i.pointer.delta(), i.pointer.press_origin(), i.pointer.total_drag_delta()));
    if !held || !touching {
        if let Some(Drag::Scroll { total, pinched, edges }) = view.touch.drag.take()
            && enabled
            && !pinched
            && !turn(view, total, edges)
            && glide
        {
            view.fling.lift(now);
        }
        return;
    }
    if multi.is_some() && !matches!(view.touch.drag, Some(Drag::Scroll { .. })) {
        view.touch.drag = Some(begin(view));
    } else if dragged && view.touch.drag.is_none() {
        // A double tap selected the word under it: the drag goes on selecting.
        let selecting = view.clicks >= 2 && view.last_press_pos.is_some() && view.last_press_pos == origin && view.selection.is_some();
        // A press of this very frame is not on anything yet: the next one tells.
        let press = view.router.held();
        if press.is_some() || tool == QuickTool::Hand {
            view.touch.drag = Some(if !selecting && scrolls(view, tool, press) { begin(view) } else { Drag::Tool });
        }
        if matches!(view.touch.drag, Some(Drag::Scroll { .. })) {
            // All the finger moved until egui told the drag from a tap.
            scroll_by(view, now, total_delta.unwrap_or(delta));
            return;
        }
    }
    if let Some(m) = multi {
        if let Some(Drag::Scroll { pinched, .. }) = &mut view.touch.drag {
            *pinched = true;
        }
        scroll_by(view, now, m.translation_delta);
    } else {
        scroll_by(view, now, delta);
    }
}

/// Takes the press from the pages: nothing it began is done.
fn begin(view: &mut DocView) -> Drag {
    if view.selection_drag {
        view.clear_selection();
    }
    view.cancel_pointer_gestures();
    view.press_cancelled = true;
    let alone = (!view.continuous && view.goto.is_none()).then_some(view.single_edges).flatten();
    let edges = alone.zip(view.side_edges).map(|((page, top, bottom), (left, right))| (page, [top, bottom, left, right]));
    Drag::Scroll { total: Vec2::ZERO, pinched: false, edges }
}

fn scroll_by(view: &mut DocView, now: f64, by: Vec2) {
    let Some(Drag::Scroll { total, .. }) = &mut view.touch.drag else { return };
    if by == Vec2::ZERO || !by.is_finite() {
        return;
    }
    *total += by;
    view.touch.moved = by;
    view.fling.push(now, by);
    view.end_find_following();
}

/// A page shown alone, swiped by `total` past an edge that showed as the swipe began, turns.
fn turn(view: &mut DocView, total: Vec2, edges: Option<(usize, [bool; 4])>) -> bool {
    let Some((page, [top, bottom, left, right])) = edges else { return false };
    let along = if total.y.abs() >= total.x.abs() { (total.y, bottom, top) } else { (total.x, right, left) };
    let (by, forward_edge, back_edge) = along;
    let forward = by < 0.0;
    if view.continuous || page != view.current || by.abs() < SWIPE || !(if forward { forward_edge } else { back_edge }) {
        return false;
    }
    view.step_page(forward);
    if view.current == page {
        return false;
    }
    if !forward && total.y.abs() >= total.x.abs() {
        // Going back up lands on the bottom of the previous page, as the wheel does.
        view.goto = Some((view.current, 1.0));
    }
    true
}

/// A pinch's zoom by `factor`: what was between the fingers stays there. `false` with fewer than two.
pub(super) fn pinch(ui: &egui::Ui, view: &mut DocView, factor: f32, area: Rect) -> bool {
    let Some(m) = ui.input(|i| i.multi_touch()) else { return false };
    if !matches!(view.touch.drag, Some(Drag::Scroll { .. })) || !area.contains(m.center_pos) {
        return false;
    }
    view.zoom_at(view.zoom * factor, m.center_pos - m.translation_delta);
    if let Some((.., at)) = &mut view.zoom_anchor {
        *at += m.translation_delta;
    }
    true
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, TouchDeviceId, TouchId, TouchPhase, vec2};

    use crate::{PdfCraftApp, QuickTool};

    type H = egui_kittest::Harness<'static, PdfCraftApp>;

    fn open(setup: impl Fn(&mut PdfCraftApp) + 'static) -> H {
        let mut h = egui_kittest::Harness::builder().with_size(vec2(1400.0, 900.0)).with_step_dt(1.0 / 60.0).build_eframe(move |_cc| {
            let mut app = PdfCraftApp::new();
            let line = "The quick brown fox jumps over the lazy dog";
            app.open_bytes("pages.pdf", None, crate::canvas::tests::text_pages_pdf(&[line, line, line, line, line, line])).unwrap();
            app.quick_tool = QuickTool::Select;
            setup(&mut app);
            app
        });
        for _ in 0..600 {
            h.run_steps(2);
            if h.state().views[0].page_screen_rect(0).is_some() && h.state().views[0].page_text(0).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.run_steps(5);
        h
    }

    /// What egui-winit sends for finger `id`; the first is the mouse too.
    fn finger(h: &mut H, id: u64, phase: TouchPhase, pos: Pos2) {
        h.event(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(id), phase, pos, force: None });
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        if id == 1 {
            match phase {
                TouchPhase::Start => {
                    h.event(Event::PointerMoved(pos));
                    h.event(button(true));
                }
                TouchPhase::Move => h.event(Event::PointerMoved(pos)),
                TouchPhase::End | TouchPhase::Cancel => {
                    h.event(button(false));
                    h.event(Event::PointerGone);
                }
            }
        }
    }

    fn swipe(h: &mut H, from: Pos2, by: egui::Vec2) {
        finger(h, 1, TouchPhase::Start, from);
        h.run_steps(1);
        for k in 1..=6 {
            finger(h, 1, TouchPhase::Move, from + by * (k as f32 / 6.0));
            h.run_steps(1);
        }
        finger(h, 1, TouchPhase::End, from + by);
        h.run_steps(1);
    }

    fn scroll(h: &H) -> f32 {
        h.state().views[0].last_scroll.y
    }

    /// Where the first page's words are on screen.
    fn words(h: &H) -> Pos2 {
        let view = &h.state().views[0];
        let text = view.page_text(0).expect("read");
        view.page_xform(0).unwrap().view_rect(text.line_rects(0..4)[0]).center()
    }

    #[test]
    fn a_finger_on_the_words_scrolls_where_a_mouse_selects() {
        let mut h = open(|_| {});
        let from = words(&h);
        let before = scroll(&h);
        swipe(&mut h, from, vec2(0.0, -60.0));
        let lifted = scroll(&h);
        assert!(lifted > before + 30.0, "{before} → {lifted}");
        assert!(h.state().views[0].selection.is_none(), "no text is selected");
        h.run_steps(5);
        assert!(scroll(&h) > lifted, "it glides on");

        let mut h = open(|_| {});
        let from = words(&h);
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + vec2(60.0, 0.0));
        h.run_steps(2);
        h.drop_at(from + vec2(60.0, 0.0));
        h.run_steps(2);
        assert!(h.state().views[0].selection.is_some(), "the mouse still selects");
    }

    #[test]
    fn a_finger_draws_with_a_drawing_tool_and_two_scroll_and_zoom() {
        let ink = QuickTool::Comment(crate::comments::CommentTool::Ink);
        let mut h = open(move |app| app.quick_tool = ink);
        let at = h.state().views[0].viewport_rect().center();
        let before = scroll(&h);
        swipe(&mut h, at, vec2(80.0, -80.0));
        assert_eq!(scroll(&h), before, "one finger is the pencil");

        let mut h = open(move |app| app.quick_tool = ink);
        let zoom = h.state().views[0].zoom;
        finger(&mut h, 1, TouchPhase::Start, at);
        h.run_steps(1);
        finger(&mut h, 2, TouchPhase::Start, at + vec2(100.0, 0.0));
        h.run_steps(1);
        for k in 1..=8 {
            finger(&mut h, 1, TouchPhase::Move, at - vec2(10.0 * k as f32, 0.0));
            finger(&mut h, 2, TouchPhase::Move, at + vec2(100.0 + 10.0 * k as f32, 0.0));
            h.run_steps(1);
        }
        finger(&mut h, 2, TouchPhase::End, at + vec2(180.0, 0.0));
        finger(&mut h, 1, TouchPhase::End, at - vec2(80.0, 0.0));
        h.run_steps(3);
        assert!(h.state().views[0].zoom > zoom * 1.2, "{zoom} → {}", h.state().views[0].zoom);
        let id = h.state().views[0].id;
        assert!(h.state().session.get(id).unwrap().info.annotations.is_empty(), "nothing is drawn");
    }

    #[test]
    fn a_tap_opens_a_text_field_and_a_swipe_on_it_scrolls() {
        let mut h = open(|app| {
            app.open_bytes("form.pdf", None, include_bytes!("../../tests/data/form.pdf").to_vec()).unwrap();
            app.views.remove(0);
            app.active = Some(0);
            app.views[0].set_zoom(3.0);
        });
        let field = |h: &H| {
            let view = &h.state().views[0];
            let doc = h.state().session.get(view.id).unwrap();
            let widget = doc.form.iter().find(|f| f.kind == pdfcraft_engine::FormFieldKind::Text).unwrap().widgets[0].clone();
            view.page_xform(0).unwrap().user_rect_f64(&doc.info, 0, widget.rect).center()
        };
        let at = field(&h);
        swipe(&mut h, at, vec2(0.0, -60.0));
        h.run_steps(60);
        assert!(scroll(&h) > 30.0, "the page scrolls");
        assert!(h.state().views[0].forms.focus.is_none(), "the field stays closed");

        h.state_mut().views[0].go_to_page(0);
        h.run_steps(10);
        let at = field(&h);
        finger(&mut h, 1, TouchPhase::Start, at);
        h.run_steps(3);
        finger(&mut h, 1, TouchPhase::End, at);
        h.run_steps(4);
        assert!(h.state().views[0].forms.focus.is_some(), "a tap opens it");
        h.event(Event::Text("abc".into()));
        h.run_steps(2);
        assert_eq!(h.state().views[0].forms.focus.as_ref().unwrap().text, "abc", "and the keyboard writes in it");
    }

    #[test]
    fn a_swipe_turns_a_page_shown_alone() {
        let mut h = open(|app| {
            app.views[0].set_continuous(false);
            app.views[0].set_fit(crate::canvas::Fit::Page);
        });
        h.run_steps(5);
        let at = h.state().views[0].viewport_rect().center() + vec2(0.0, 150.0);
        swipe(&mut h, at, vec2(0.0, -120.0));
        h.run_steps(3);
        assert_eq!(h.state().views[0].current, 1);
        swipe(&mut h, at, vec2(150.0, 0.0));
        h.run_steps(3);
        assert_eq!(h.state().views[0].current, 0);
        swipe(&mut h, at, vec2(0.0, -30.0));
        h.run_steps(3);
        assert_eq!(h.state().views[0].current, 0, "a short one doesn't");
    }
}
