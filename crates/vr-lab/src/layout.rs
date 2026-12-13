//! Where each panel of the dashboard sits: a tree of splits whose leaves
//! are panels, the shape a tiling window manager keeps. The user drags and
//! resizes panels; the agent says the same in rows (`arrangeBoard`). Both
//! end up here, so the board is kept and told to the agent in one form.

use serde::{Deserialize, Serialize};

/// Which way a split lays its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Side by side.
    Row,
    /// One over the other.
    Column,
}

/// A panel, or a split of the space in two.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Layout {
    Panel(String),
    Split {
        axis: Axis,
        /// The share of the first side, 0 to 1.
        ratio: f32,
        a: Box<Layout>,
        b: Box<Layout>,
    },
}

/// One row of an arrangement: its panels left to right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub panels: Vec<String>,
    /// Its height against the other rows; 1 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Each panel's width against the others in the row; 1 each when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widths: Option<Vec<f32>>,
}

/// A side's share of a split, kept off the edges so no panel vanishes.
fn share(first: f32, all: f32) -> f32 {
    (first / all).clamp(0.1, 0.9)
}

/// Splits `items` one after another along `axis`, each its weight's share.
fn chain(axis: Axis, mut items: Vec<(Layout, f32)>) -> Option<Layout> {
    let (first, w) = items.first().cloned()?;
    if items.len() == 1 {
        return Some(first);
    }
    let rest_w: f32 = items[1..].iter().map(|(_, w)| w).sum();
    let rest = chain(axis, items.split_off(1))?;
    Some(Layout::Split {
        axis,
        ratio: share(w, w + rest_w),
        a: Box::new(first),
        b: Box::new(rest),
    })
}

/// A weight as given: positive and finite, else 1.
fn weight(w: Option<f32>) -> f32 {
    w.filter(|w| w.is_finite() && *w > 0.0).unwrap_or(1.0)
}

impl Layout {
    /// Rows one over the other, panels side by side in each. None for no
    /// panel at all.
    pub fn rows(rows: &[Row]) -> Option<Layout> {
        let built: Vec<(Layout, f32)> = rows
            .iter()
            .filter_map(|r| {
                let cells = r
                    .panels
                    .iter()
                    .enumerate()
                    .map(|(k, p)| {
                        let w = r.widths.as_ref().and_then(|ws| ws.get(k)).copied();
                        (Layout::Panel(p.clone()), weight(w))
                    })
                    .collect();
                Some((chain(Axis::Row, cells)?, weight(r.height)))
            })
            .collect();
        chain(Axis::Column, built)
    }

    /// The panels, left to right and top to bottom.
    pub fn panels(&self) -> Vec<&str> {
        match self {
            Layout::Panel(id) => vec![id.as_str()],
            Layout::Split { a, b, .. } => {
                let mut out = a.panels();
                out.extend(b.panels());
                out
            }
        }
    }

    /// Each panel with its width and height as shares of the whole.
    fn areas(&self, (w, h): (f32, f32), out: &mut Vec<(String, f32, f32)>) {
        match self {
            Layout::Panel(id) => out.push((id.clone(), w, h)),
            Layout::Split { axis, ratio, a, b } => {
                let (sa, sb) = match axis {
                    Axis::Row => ((w * ratio, h), (w * (1.0 - ratio), h)),
                    Axis::Column => ((w, h * ratio), (w, h * (1.0 - ratio))),
                };
                a.areas(sa, out);
                b.areas(sb, out);
            }
        }
    }

    /// `id` added where there is most room: the largest panel splits in
    /// two along its longer side (the window is wider than tall).
    pub fn insert(self, id: &str) -> Layout {
        let mut areas = Vec::new();
        self.areas((16.0, 9.0), &mut areas);
        let Some((big, w, h)) = areas
            .into_iter()
            .reduce(|m, x| if x.1 * x.2 > m.1 * m.2 { x } else { m })
        else {
            return Layout::Panel(id.to_string());
        };
        let axis = if w >= h { Axis::Row } else { Axis::Column };
        self.replace(&big, &|old| Layout::Split {
            axis,
            ratio: 0.5,
            a: Box::new(old),
            b: Box::new(Layout::Panel(id.to_string())),
        })
    }

    /// The panel `id` turned into what `f` makes of it.
    fn replace(self, id: &str, f: &dyn Fn(Layout) -> Layout) -> Layout {
        match self {
            Layout::Panel(p) if p == id => f(Layout::Panel(p)),
            Layout::Split { axis, ratio, a, b } => Layout::Split {
                axis,
                ratio,
                a: Box::new(a.replace(id, f)),
                b: Box::new(b.replace(id, f)),
            },
            other => other,
        }
    }

    /// Without the panel `id`: the other side of its split takes the room.
    /// None where it was the only panel.
    pub fn remove(self, id: &str) -> Option<Layout> {
        match self {
            Layout::Panel(p) => (p != id).then_some(Layout::Panel(p)),
            Layout::Split { axis, ratio, a, b } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Layout::Split {
                    axis,
                    ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (one, other) => one.or(other),
            },
        }
    }

    /// The layout of exactly `ids`: panels gone are taken out, new ones put
    /// where there is room, in their order.
    pub fn fit(layout: Option<Layout>, ids: &[&str]) -> Option<Layout> {
        let mut out = layout;
        let gone: Vec<String> = out
            .as_ref()
            .map(|l| l.panels())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| !ids.contains(p))
            .map(str::to_string)
            .collect();
        for p in gone {
            out = out.and_then(|l| l.remove(&p));
        }
        for id in ids {
            let has = out.as_ref().is_some_and(|l| l.panels().contains(id));
            if !has {
                out = Some(match out {
                    Some(l) => l.insert(id),
                    None => Layout::Panel(id.to_string()),
                });
            }
        }
        out
    }

    /// The layout as the agent reads it, one line: `[a | b] / c` is a and b
    /// side by side over c, with each first side's share.
    pub fn describe(&self) -> String {
        match self {
            Layout::Panel(id) => id.clone(),
            Layout::Split { axis, ratio, a, b } => {
                let sep = match axis {
                    Axis::Row => "|",
                    Axis::Column => "/",
                };
                format!(
                    "[{} {sep}{:.0}% {}]",
                    a.describe(),
                    ratio * 100.0,
                    b.describe()
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str) -> Layout {
        Layout::Panel(id.into())
    }

    fn split(axis: Axis, ratio: f32, a: Layout, b: Layout) -> Layout {
        Layout::Split {
            axis,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn row(panels: &[&str], height: Option<f32>, widths: Option<Vec<f32>>) -> Row {
        Row {
            panels: panels.iter().map(|s| s.to_string()).collect(),
            height,
            widths,
        }
    }

    #[test]
    fn rows_are_splits_one_over_the_other() {
        let l = Layout::rows(&[
            row(&["a", "b"], Some(2.0), Some(vec![3.0, 1.0])),
            row(&["c"], None, None),
        ])
        .unwrap();
        let want = split(
            Axis::Column,
            2.0 / 3.0,
            split(Axis::Row, 0.75, p("a"), p("b")),
            p("c"),
        );
        assert_eq!(l, want);
        assert_eq!(l.panels(), ["a", "b", "c"]);
        assert_eq!(l.describe(), "[[a |75% b] /67% c]");
        // Three in a row: a third, then half of the rest.
        let three = Layout::rows(&[row(&["a", "b", "c"], None, None)]).unwrap();
        assert_eq!(
            three,
            split(
                Axis::Row,
                1.0 / 3.0,
                p("a"),
                split(Axis::Row, 0.5, p("b"), p("c"))
            )
        );
        // Weights that make no sense count as 1; a share stays off the edge.
        let odd = Layout::rows(&[row(&["a", "b"], Some(-1.0), Some(vec![f32::NAN, 0.0]))]);
        assert_eq!(odd, Some(split(Axis::Row, 0.5, p("a"), p("b"))));
        let lop = Layout::rows(&[row(&["a", "b"], None, Some(vec![100.0, 1.0]))]);
        assert_eq!(lop, Some(split(Axis::Row, 0.9, p("a"), p("b"))));
        let tiny = Layout::rows(&[row(&["a", "b"], None, Some(vec![1.0, 100.0]))]);
        assert_eq!(tiny, Some(split(Axis::Row, 0.1, p("a"), p("b"))));
        assert_eq!(Layout::rows(&[]), None);
        assert_eq!(Layout::rows(&[row(&[], None, None)]), None);
        assert_eq!(
            Layout::rows(&[row(&[], None, None), row(&["a"], None, None)]),
            Some(p("a"))
        );
    }

    #[test]
    fn a_new_panel_halves_the_largest_along_its_longer_side() {
        // The whole window is wider than tall: side by side.
        assert_eq!(p("a").insert("b"), split(Axis::Row, 0.5, p("a"), p("b")));
        // a is 8 x 9, b 8 x 9: the first of equals splits, one over the other.
        let two = split(Axis::Row, 0.5, p("a"), p("b"));
        assert_eq!(
            two.clone().insert("c"),
            split(
                Axis::Row,
                0.5,
                split(Axis::Column, 0.5, p("a"), p("c")),
                p("b")
            )
        );
        // The larger of two takes it.
        let wide_b = split(Axis::Row, 0.25, p("a"), p("b"));
        assert_eq!(
            wide_b.insert("c"),
            split(
                Axis::Row,
                0.25,
                p("a"),
                split(Axis::Row, 0.5, p("b"), p("c"))
            )
        );
        let tall = split(Axis::Column, 0.75, p("a"), p("b"));
        assert_eq!(
            tall.insert("c"),
            split(
                Axis::Column,
                0.75,
                split(Axis::Row, 0.5, p("a"), p("c")),
                p("b")
            )
        );
        // The lower of two, when it is the larger.
        let low = split(Axis::Column, 0.25, p("a"), p("b"));
        assert_eq!(
            low.insert("c"),
            split(
                Axis::Column,
                0.25,
                p("a"),
                split(Axis::Row, 0.5, p("b"), p("c"))
            )
        );
    }

    #[test]
    fn a_panel_taken_out_leaves_its_room_to_the_other_side() {
        let l = split(
            Axis::Column,
            0.6,
            split(Axis::Row, 0.5, p("a"), p("b")),
            p("c"),
        );
        assert_eq!(
            l.clone().remove("b"),
            Some(split(Axis::Column, 0.6, p("a"), p("c")))
        );
        assert_eq!(
            l.clone().remove("c"),
            Some(split(Axis::Row, 0.5, p("a"), p("b")))
        );
        assert_eq!(l.clone().remove("x"), Some(l));
        assert_eq!(p("a").remove("a"), None);
    }

    #[test]
    fn a_layout_is_fitted_to_the_panels_there_are() {
        let l = split(Axis::Row, 0.3, p("a"), p("b"));
        assert_eq!(
            Layout::fit(Some(l.clone()), &["b", "c"]),
            Some(split(Axis::Row, 0.5, p("b"), p("c")))
        );
        assert_eq!(Layout::fit(Some(l.clone()), &["a", "b"]), Some(l));
        assert_eq!(
            Layout::fit(None, &["a", "b"]),
            Some(split(Axis::Row, 0.5, p("a"), p("b")))
        );
        assert_eq!(Layout::fit(Some(p("a")), &[]), None);
        assert_eq!(Layout::fit(None, &[]), None);
    }

    #[test]
    fn a_layout_is_kept_as_json() {
        let l = split(Axis::Column, 0.5, p("a"), p("b"));
        let text = serde_json::to_string(&l).unwrap();
        assert_eq!(text, r#"{"axis":"column","ratio":0.5,"a":"a","b":"b"}"#);
        assert_eq!(serde_json::from_str::<Layout>(&text).unwrap(), l);
    }
}
