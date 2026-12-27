//! The words of a message: they can be selected and copied, and web addresses open with a click.

use std::ops::Range;

use iced::advanced::graphics::text::Paragraph;
use iced::advanced::graphics::text::cosmic_text::Cursor;
use iced::advanced::text::{Alignment, Difference, LineHeight, Paragraph as _, Shaping, Span, Text, Wrapping};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, clipboard, layout, mouse, renderer, text::Renderer as _};
use iced::{Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, alignment, keyboard};

use super::{Msg, files};

struct Words<'a> {
    text: &'a str,
    size: f32,
    /// The color of a web address, and of what is selected.
    link: Color,
    mark: Color,
}

#[derive(Default)]
struct State {
    text: String,
    link: Option<Color>,
    /// Where the web addresses are, and which piece of the paragraph each one is.
    links: Vec<(Range<usize>, usize)>,
    paragraph: Paragraph,
    /// Where the selection began and where it is now.
    marked: Option<(Cursor, Cursor)>,
    dragging: bool,
    last: Option<mouse::Click>,
}

pub fn words<'a>(text: &'a str, size: f32, link: Color, mark: Color) -> Element<'a, Msg> {
    Element::new(Words { text, size, link, mark })
}

fn shape<T>(content: T, bounds: Size, size: f32, font: iced::Font) -> Text<T, iced::Font> {
    Text {
        content,
        bounds,
        size: Pixels(size),
        line_height: LineHeight::default(),
        font,
        align_x: Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        // An address longer than the bubble is broken, not cut.
        wrapping: Wrapping::WordOrGlyph,
    }
}

impl State {
    /// The selection in reading order, if it holds anything.
    fn range(&self) -> Option<(Cursor, Cursor)> {
        let (a, b) = self.marked?;
        let (a, b) = if (a.line, a.index) <= (b.line, b.index) { (a, b) } else { (b, a) };
        ((a.line, a.index) != (b.line, b.index)).then_some((a, b))
    }

    fn chosen(&self) -> Option<String> {
        let (a, b) = self.range()?;
        let lines = self.paragraph.buffer().lines.iter().enumerate().skip(a.line).take(b.line - a.line + 1);
        let pieces = lines.filter_map(|(i, line)| {
            let line = line.text();
            line.get(if i == a.line { a.index } else { 0 }..if i == b.line { b.index } else { line.len() })
        });
        Some(pieces.collect::<Vec<_>>().join("\n"))
    }

    fn at(&self, point: Point) -> Option<Cursor> {
        self.paragraph.buffer().hit(point.x, point.y)
    }

    /// Everything between two spaces, or the whole message.
    fn grow(&mut self, all: bool) {
        let Some((at, _)) = self.marked else { return };
        let lines = &self.paragraph.buffer().lines;
        let (mut a, mut b) = (at, at);
        if all {
            let last = lines.len().saturating_sub(1);
            (a.line, a.index, b.line, b.index) = (0, 0, last, lines.get(last).map_or(0, |line| line.text().len()));
        } else if let Some((before, after)) = lines.get(at.line).and_then(|line| line.text().split_at_checked(at.index)) {
            a.index = before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
            b.index = at.index + after.find(char::is_whitespace).unwrap_or(after.len());
        }
        self.marked = Some((a, b));
    }

    fn link(&self, point: Point) -> Option<&str> {
        let (range, _) = self.links.iter().find(|(_, piece)| self.paragraph.span_bounds(*piece).iter().any(|area| area.contains(point)))?;
        self.text.get(range.clone())
    }
}

impl Widget<Msg, Theme, Renderer> for Words<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        layout::sized(limits, Length::Shrink, Length::Shrink, |limits| {
            let (bounds, font) = (limits.max(), renderer.default_font());
            let same = state.text == self.text && state.link == Some(self.link);
            match state.paragraph.compare(shape((), bounds, self.size, font)) {
                Difference::None if same => {}
                Difference::Bounds if same => state.paragraph.resize(bounds),
                _ => {
                    // Another message may have taken this place in the list.
                    if state.text != self.text {
                        (state.marked, state.dragging, state.last) = (None, false, None);
                    }
                    let mut spans: Vec<Span<'_, (), iced::Font>> = Vec::new();
                    let mut done = 0;
                    state.links.clear();
                    for link in files::links(self.text) {
                        if link.start > done {
                            spans.push(Span::new(&self.text[done..link.start]));
                        }
                        done = link.end;
                        spans.push(Span::new(&self.text[link.clone()]).color(self.link));
                        state.links.push((link, spans.len() - 1));
                    }
                    if done < self.text.len() || spans.is_empty() {
                        spans.push(Span::new(&self.text[done..]));
                    }
                    state.paragraph = Paragraph::with_spans(shape(spans.as_slice(), bounds, self.size, font));
                    (state.text, state.link) = (self.text.into(), Some(self.link));
                }
            }
            state.paragraph.min_bounds()
        })
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, viewport: &Rectangle) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<State>();
        let place = layout.position() - Point::ORIGIN;
        let mut fill = |area: Rectangle, radius: f32, color: Color| {
            if area.width > 0.0 {
                renderer.fill_quad(renderer::Quad { bounds: area + place, border: Border::default().rounded(radius), ..Default::default() }, color);
            }
        };
        if let Some((a, b)) = state.range() {
            for run in state.paragraph.buffer().layout_runs() {
                if let Some((x, width)) = run.highlight(a, b) {
                    fill(Rectangle::new(Point::new(x, run.line_top), Size::new(width, run.line_height)), 2.0, self.mark);
                }
            }
        }
        for (_, piece) in &state.links {
            for area in state.paragraph.span_bounds(*piece) {
                fill(Rectangle::new(Point::new(area.x, (area.y + area.height * 0.86).round()), Size::new(area.width, 1.0)), 0.0, self.link);
            }
        }
        renderer.fill_paragraph(&state.paragraph, bounds.position(), style.text_color, *viewport);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        board: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let origin = layout.position() - Point::ORIGIN;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let had = state.range().is_some();
                state.marked = None;
                if let Some(at) = cursor.position_in(layout.bounds()) {
                    let click = mouse::Click::new(at, mouse::Button::Left, state.last);
                    state.last = Some(click);
                    state.marked = state.at(at).map(|at| (at, at));
                    match click.kind() {
                        mouse::click::Kind::Single => state.dragging = true,
                        mouse::click::Kind::Double => state.grow(false),
                        mouse::click::Kind::Triple => state.grow(true),
                    }
                    shell.capture_event();
                    shell.request_redraw();
                } else if had {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging => {
                if let Some(to) = cursor.position().and_then(|at| state.at(at - origin))
                    && let Some((_, end)) = &mut state.marked
                {
                    *end = to;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if std::mem::take(&mut state.dragging) => {
                if state.range().is_none() {
                    let url = cursor.position_in(layout.bounds()).and_then(|at| state.link(at));
                    // As beside the messages, a plain click goes on writing.
                    shell.publish(url.map_or(Msg::Write, |url| Msg::Files(files::Msg::Link(url.into()))));
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, physical_key, modifiers, .. })
                if modifiers.command() && !modifiers.alt() && key.to_latin(*physical_key) == Some('c') =>
            {
                if let Some(chosen) = state.chosen() {
                    board.write(clipboard::Kind::Standard, chosen);
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        match cursor.position_in(layout.bounds()) {
            Some(at) if tree.state.downcast_ref::<State>().link(at).is_some() => mouse::Interaction::Pointer,
            Some(_) => mouse::Interaction::Text,
            None => mouse::Interaction::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_click_takes_a_word_and_a_triple_click_everything() {
        let spans: [Span<'_, (), iced::Font>; 1] = [Span::new("call +62 812 é👍 now\nsecond line")];
        let mut state = State { paragraph: Paragraph::with_spans(shape(spans.as_slice(), Size::new(400.0, 400.0), 15.0, iced::Font::DEFAULT)), ..Default::default() };
        let mut take = |line, index, all| {
            state.marked = Some((Cursor::new(line, index), Cursor::new(line, index)));
            state.grow(all);
            state.chosen()
        };
        assert_eq!(take(0, 6, false).as_deref(), Some("+62"));
        assert_eq!(take(0, 15, false).as_deref(), Some("é👍"));
        assert_eq!(take(1, 11, false).as_deref(), Some("line"));
        assert_eq!(take(1, 0, true).as_deref(), Some("call +62 812 é👍 now\nsecond line"));
        // Dragged from below to above.
        state.marked = Some((Cursor::new(1, 6), Cursor::new(0, 20)));
        assert_eq!(state.chosen().as_deref(), Some("now\nsecond"));
        state.marked = Some((Cursor::new(0, 3), Cursor::new(0, 3)));
        assert_eq!(state.chosen(), None);
    }
}
