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

/// Keep every line but omit labels that would overlap or run past the graph.
/// Zooming in reveals the crowded names.
pub(crate) fn markers<'a>(
    frame: &mut iced::widget::canvas::Frame,
    strips: &[iced::Rectangle],
    position: impl Fn(f64) -> Option<f32>,
    marks: impl Iterator<Item = (f64, &'a String)>,
    offset: f32,
    color: Color,
    dashed_line: bool,
) {
    use crate::scale::TICK;
    use iced::widget::canvas::Path;
    let (Some(first), Some(last)) = (strips.first(), strips.last()) else {
        return;
    };
    let stroke = Stroke::default().with_color(fade(color, color.a * 0.6));
    let stroke = if dashed_line { dashed(stroke) } else { stroke };
    let mut free = first.x;
    for (at, name) in marks {
        let Some(x) = position(at) else { continue };
        frame.stroke(
            &Path::line(Point::new(x, first.y), Point::new(x, last.y + last.height)),
            stroke,
        );
        // Reserve one em for Japanese characters, less for Latin digits.
        let left = x + 3.0;
        let right = left
            + name
                .chars()
                .map(|c| if c.is_ascii_digit() { 0.65 } else { 1.0 })
                .sum::<f32>()
                * TICK;
        if left >= free && right <= first.x + first.width {
            frame.fill_text(text(name, Point::new(left, first.y + offset), color, TICK));
            free = right + 4.0;
        }
    }
}
