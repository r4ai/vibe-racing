//! A spinner at a calm frame rate.
//!
//! The spinner of shadcn_iced asks for the next frame as soon as it is drawn,
//! which redraws the whole window at the monitor's rate (144 Hz and more) for
//! as long as the agent thinks. This one draws the same, but asks for a frame
//! at most every [`FRAME`]: still smooth, a fraction of the CPU.

use iced::time::{Duration, Instant};
use iced::widget::canvas::{self, Canvas};
use iced::{Element, Event, Length, Rectangle, Renderer, Theme, mouse, window};
use shadcn_iced::spinner::Spinner;

/// The time between frames of the spinner (about 30 per second).
pub const FRAME: Duration = Duration::from_millis(33);

/// A spinner of `size` px that turns at about 30 frames per second.
pub fn paced_spinner<'a, Message: 'a>(size: f32) -> Element<'a, Message> {
    Canvas::new(Paced(shadcn_iced::spinner::spinner().size(size)))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct Paced(Spinner);

impl<Message> canvas::Program<Message> for Paced {
    type State = ();

    /// The next frame, [`FRAME`] after this one; none while animations are off.
    fn update(
        &self,
        _state: &mut (),
        event: &Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        (shadcn_iced::animation::enabled()
            && matches!(event, Event::Window(window::Event::RedrawRequested(_))))
        .then(|| canvas::Action::request_redraw_at(Instant::now() + FRAME))
    }

    fn draw(
        &self,
        state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        canvas::Program::<Message>::draw(&self.0, state, renderer, theme, bounds, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::window::RedrawRequest;

    fn update(event: Event) -> Option<RedrawRequest> {
        let paced = Paced(shadcn_iced::spinner::spinner());
        let action = canvas::Program::<()>::update(
            &paced,
            &mut (),
            &event,
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        )?;
        Some(action.into_inner().1)
    }

    fn snapshot(element: Element<'_, ()>, path: &std::path::Path) -> bool {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), (48.0, 48.0), element);
        ui.snapshot(&Theme::Dark)
            .unwrap()
            .matches_hash(path)
            .unwrap()
    }

    #[test]
    fn frames_come_a_frame_time_apart_and_look_like_the_spinner() {
        let before = Instant::now();
        let redraw = update(Event::Window(window::Event::RedrawRequested(before)));
        let after = Instant::now();
        match redraw {
            Some(RedrawRequest::At(at)) => {
                assert!(at >= before + FRAME && at <= after + FRAME, "{at:?}");
            }
            other => panic!("{other:?}"),
        }
        // Other events do not ask for frames.
        assert_eq!(update(Event::Window(window::Event::Focused)), None);

        // Still, without moving: drawn as the spinner it stands for.
        shadcn_iced::animation::set_enabled(false);
        assert_eq!(
            update(Event::Window(window::Event::RedrawRequested(after))),
            None
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spinner.png");
        assert!(snapshot(paced_spinner(32.0), &path));
        assert!(snapshot(
            shadcn_iced::spinner::spinner().size(32.0).into(),
            &path
        ));
        let blank = dir.path().join("blank.png");
        assert!(snapshot(iced::widget::Space::new().into(), &blank));
        assert!(!snapshot(paced_spinner(32.0), &blank));
        shadcn_iced::animation::set_enabled(true);
    }
}
