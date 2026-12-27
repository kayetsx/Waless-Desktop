//! Draws a moving sticker or GIF. It asks only for its own next frame, so the window is not rebuilt.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use iced::advanced::image::{self, Handle, Renderer as _};
use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse, window};

use crate::media::Pixels;

/// Frames and how long each shows, in ms.
pub struct Reel {
    frames: Vec<(Handle, u32)>,
    size: Size,
}

impl Reel {
    /// Nothing when the picture does not move.
    pub fn new(frames: Vec<(Pixels, u32)>) -> Option<Arc<Self>> {
        let size = frames.first().map(|(p, _)| Size::new(p.width as f32, p.height as f32))?;
        (frames.len() > 1).then(|| Arc::new(Self { frames: frames.into_iter().map(|(p, ms)| (super::handle(p), ms.max(20))).collect(), size }))
    }
}

/// Which frame shows at `time`, and for how much longer.
fn at(lengths: impl Iterator<Item = u32> + Clone, time: u128) -> (usize, u32) {
    let whole: u32 = lengths.clone().sum();
    let mut left = (time % u128::from(whole.max(1))) as u32;
    for (i, ms) in lengths.enumerate() {
        if left < ms {
            return (i, ms - left);
        }
        left -= ms;
    }
    (0, 20)
}

fn now() -> u128 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis()
}

struct Moving {
    reel: Arc<Reel>,
    size: Size,
    play: bool,
}

pub fn moving<'a, M: 'a>(reel: Arc<Reel>, size: Size, play: bool) -> Element<'a, M> {
    Element::new(Moving { reel, size, play })
}

impl<M> Widget<M, Theme, Renderer> for Moving {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size.width), Length::Fixed(self.size.height))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.size.width, self.size.height)
    }

    fn update(&mut self, _: &mut Tree, event: &Event, layout: Layout<'_>, _: mouse::Cursor, _: &Renderer, _: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle) {
        if let Event::Window(window::Event::RedrawRequested(_)) = event
            && self.play
            && layout.bounds().intersects(viewport)
        {
            let (_, left) = at(self.reel.frames.iter().map(|f| f.1), now());
            shell.request_redraw_at(Instant::now() + Duration::from_millis(u64::from(left) + 1));
        }
    }

    fn draw(&self, _: &Tree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, viewport: &Rectangle) {
        let room = layout.bounds();
        let Some(clip) = room.intersection(viewport) else { return };
        let i = if self.play { at(self.reel.frames.iter().map(|f| f.1), now()).0 } else { 0 };
        let zoom = (room.width / self.reel.size.width).min(room.height / self.reel.size.height);
        let size = Size::new(self.reel.size.width * zoom, self.reel.size.height * zoom);
        let place = Rectangle::new(Point::new(room.x + (room.width - size.width) / 2.0, room.y + (room.height - size.height) / 2.0), size);
        renderer.draw_image(image::Image::new(self.reel.frames[i].0.clone()), place, clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_the_clock_and_repeat() {
        let lengths = || [100, 50, 200].into_iter();
        assert_eq!((at(lengths(), 0), at(lengths(), 120), at(lengths(), 349), at(lengths(), 350)), ((0, 100), (1, 30), (2, 1), (0, 100)));
    }
}
