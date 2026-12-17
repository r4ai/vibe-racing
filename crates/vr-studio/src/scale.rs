//! The type scale, the same on every screen: four sizes for words and
//! numbers, one more for the marks on a chart. Nothing else sets a size.
//!
//! - [`NOTE`]: what a value is (labels, units, captions, hints).
//! - [`BODY`]: the values and the text read; the default size.
//! - [`TITLE`]: the head of a screen's section, an answer or a panel.
//! - [`FIGURE`]: the one number a panel is about.
//! - [`TICK`]: the numbers on a chart's axes, under [`NOTE`] so they stay
//!   out of the traces' way.

use shadcn_iced::{font, style};

/// `text-xs`: labels, units, captions.
pub const NOTE: f32 = style::text::XS;
/// `text-sm`: values and running text.
pub const BODY: f32 = style::text::SM;
/// `text-base`: the heads of sections, panels and answers.
pub const TITLE: f32 = style::text::BASE;
/// `text-xl`: a panel's one key number.
pub const FIGURE: f32 = style::text::XL;
/// The numbers on a chart's axes.
pub const TICK: f32 = 11.0;

/// A head: [`TITLE`] in the semibold face.
pub fn title<'a>(t: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(t).size(TITLE).font(font::semibold())
}

/// A head inside a section (a card, a group): [`BODY`] in the semibold face.
pub fn head<'a>(t: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(t).size(BODY).font(font::semibold())
}
