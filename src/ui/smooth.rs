//! Glides a list to where the wheel sends it; iced alone jumps there in one step.

use std::time::{Duration, Instant};

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::mouse::{self, ScrollDelta};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, window};

/// How far one notch of the wheel goes.
const NOTCH: f32 = 100.0;
/// Waking up adds a few ms, which makes this about 60 frames a second.
const FRAME: Duration = Duration::from_millis(12);

struct Smooth<'a, M>(Element<'a, M>);

#[derive(Default)]
struct State {
    /// The way still to go, and when it was last shortened.
    left: f32,
    last: Option<Instant>,
}

/// Wraps something that scrolls up and down.
pub fn smooth<'a, M: 'a>(list: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Smooth(list.into()))
}

/// How much of `left` to move after `time`: fast at first, then slower, in whole pixels.
fn step(left: f32, time: Duration) -> f32 {
    let part = left * (1.0 - (-time.as_secs_f32().min(0.05) / 0.06).exp());
    if left.abs() <= 1.0 { left } else { part.abs().ceil().copysign(left) }
}

impl<M> Widget<M, Theme, Renderer> for Smooth<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.0.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.0.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && let Some(at) = cursor.position()
        {
            super::menu::PRESSED.set(at);
        }
        let state = tree.state.downcast_mut::<State>();
        let list = &mut tree.children[0];
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta: ScrollDelta::Lines { y, .. } }) if *y != 0.0 && cursor.is_over(layout.bounds()) => {
                if state.left * y < 0.0 {
                    state.left = 0.0;
                }
                state.left += y * NOTCH;
                state.last.get_or_insert_with(|| Instant::now() - FRAME);
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            Event::Window(window::Event::RedrawRequested(now)) if let Some(last) = state.last => {
                let y = step(state.left, now.saturating_duration_since(last));
                if y != 0.0 {
                    let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta: ScrollDelta::Pixels { x: 0.0, y } });
                    self.0.as_widget_mut().update(list, &wheel, layout, cursor, renderer, clipboard, shell, viewport);
                }
                state.left -= y;
                state.last = (state.left != 0.0).then_some(*now);
                if state.last.is_some() {
                    shell.request_redraw_at(*now + FRAME);
                }
            }
            _ => {}
        }
        self.0.as_widget_mut().update(list, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.0.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.0.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_arrives_exactly_and_soon() {
        for way in [100.0, -100.0, 0.4] {
            let (mut left, mut frames) = (way, 0);
            while left != 0.0 {
                left -= step(left, FRAME);
                frames += 1;
                assert!(left * way >= 0.0, "went too far");
            }
            assert!(frames < 25, "{frames} frames");
        }
    }
}
