//! How the canvases write and color: text of a size and a color, a color
//! made fainter, a dashed line. Only the look depends on these, so a test
//! cannot see them; the screens example is where they are reviewed.

use iced::widget::canvas::{LineDash, Stroke, Text};
use iced::{Color, Pixels, Point, alignment};

/// `color` with its opacity set to `a`.
pub fn fade(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

/// Text at `position`, its top left unless aligned otherwise.
pub fn text(content: impl Into<String>, position: Point, color: Color, size: f32) -> Text {
    Text {
        content: content.into(),
        position,
        color,
        size: Pixels(size),
        ..Text::default()
    }
}

/// Text centred across its position.
pub fn centred(text: Text) -> Text {
    Text {
        align_x: alignment::Horizontal::Center.into(),
        ..text
    }
}

/// Text ending at its position.
pub fn right(text: Text) -> Text {
    Text {
        align_x: alignment::Horizontal::Right.into(),
        ..text
    }
}

/// Text centred up and down on its position.
pub fn middle(text: Text) -> Text {
    Text {
        align_y: alignment::Vertical::Center,
        ..text
    }
}

/// Text wrapped at `width`.
pub fn narrow(text: Text, width: f32) -> Text {
    Text {
        max_width: width,
        ..text
    }
}

/// A line of short dashes.
pub fn dashed(stroke: Stroke<'_>) -> Stroke<'_> {
    Stroke {
        line_dash: LineDash {
            segments: &[3.0, 4.0],
            offset: 0,
        },
        ..stroke
    }
}
