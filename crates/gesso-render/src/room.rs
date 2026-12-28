//! How wide a picture is shown at most, worked out from the blocks around it:
//! columns, widths and shapes. A browser needs to know that before it has the
//! styles, to load the smallest file that is still sharp. Where a style says
//! nothing that can be counted on, the answer is the wider one.

use crate::html::worn;
use crate::model::{ImageAsset, RenderNode, RenderNodeKind};
use gesso_core::css::widths;
use gesso_core::design::Design;
use std::collections::BTreeMap;
use std::fmt::Write as _;

const BANDS: usize = 3;
const REM: f32 = 16.0;
/// What `em` is at most where the size of the words is not known.
const EM: f32 = 24.0;

/// The room at every width, on a tablet and on a phone, in this order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Room([Band; BANDS]);

/// `max(min(share of the window, cap), least)`, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    share: f32,
    cap: f32,
    least: f32,
}

const WHOLE: Band = Band {
    share: 1.0,
    cap: f32::INFINITY,
    least: 0.0,
};

impl Band {
    fn times(self, factor: f32) -> Self {
        Self {
            share: self.share * factor,
            cap: self.cap * factor,
            least: self.least * factor,
        }
    }

    fn at_most(self, px: f32) -> Self {
        Self {
            cap: self.cap.min(px),
            least: self.least.min(px),
            ..self
        }
    }

    /// Apply a width like `50%`, `20rem` or `100vw`.
    fn sized(self, value: &str, em: f32) -> Self {
        match length(value, em) {
            Some(Length::Px(px)) => self.at_most(px),
            Some(Length::Part(part)) if part < 1.0 => self.times(part),
            Some(Length::Window(part)) => Self {
                share: self.share.min(part),
                ..self
            },
            _ => self,
        }
    }
}

enum Length {
    Px(f32),
    /// Of what is around it.
    Part(f32),
    /// Of the window.
    Window(f32),
}

fn length(value: &str, em: f32) -> Option<Length> {
    let value = value.trim();
    let at = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    let number: f32 = value[..at].parse().ok()?;
    Some(match &value[at..] {
        "px" => Length::Px(number),
        "rem" => Length::Px(number * REM),
        "em" => Length::Px(number * em),
        "%" => Length::Part(number / 100.0),
        "vw" => Length::Window(number / 100.0),
        _ => return None,
    })
}

fn px(value: &str) -> Option<f32> {
    match length(value, REM)? {
        Length::Px(px) => Some(px),
        _ => None,
    }
}

/// The styles of a node at one width.
struct Says<'a> {
    node: &'a RenderNode,
    looks: Vec<&'a gesso_core::design::Look>,
    band: usize,
}

impl<'a> Says<'a> {
    fn of(node: &'a RenderNode, design: &'a Design, band: usize) -> Self {
        let looks = worn(node, design).map(|(_, look)| look).collect();
        Self { node, looks, band }
    }

    fn get(&self, prop: &str) -> Option<&'a str> {
        // The styles for a phone go before those for a tablet.
        let widths = &["mobile:", "tablet:"][BANDS - 1 - self.band..];
        let narrow = |all: &'a BTreeMap<String, String>| {
            widths.iter().find_map(|width| {
                let own = |key: &str| key.strip_prefix(width) == Some(prop);
                all.iter()
                    .find_map(|(key, value)| own(key).then_some(value))
            })
        };
        let style = &self.node.style;
        let own = narrow(&style.when).or_else(|| style.props.get(prop));
        let looks = || {
            let mut looks = self.looks.iter().rev();
            looks.find_map(|look| narrow(&look.style).or_else(|| look.style.get(prop)))
        };
        own.or_else(looks).map(String::as_str)
    }

    fn em(&self) -> f32 {
        self.get("font-size").and_then(px).unwrap_or(EM)
    }

    /// The node itself in the room it is given.
    fn within(&self, room: Band) -> Band {
        let em = self.em();
        let mut own = room;
        for prop in ["width", "max-width"] {
            if let Some(value) = self.get(prop) {
                own = own.sized(value, em);
            }
        }
        if let Some(least) = self.get("min-width").and_then(px) {
            own.least = own.least.max(least);
        }
        own
    }
}

/// The columns of a grid.
#[derive(Debug, PartialEq)]
enum Columns {
    /// Parts of the whole and widths in pixels.
    Fixed(Vec<Column>),
    /// As many as fit, each at least this wide. They grow into the room that
    /// is left where `fits` is true.
    Many { least: f32, fits: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Column {
    Part(f32),
    Px(f32),
    /// As wide as what is in it, or something else that is not known.
    Open,
}

/// Parts of a list of columns, without splitting what is in brackets.
fn split(value: &str, at: char) -> Vec<&str> {
    let mut depth = 0;
    let mut out = Vec::new();
    let mut from = 0;
    for (i, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == at && depth == 0 => {
                out.push(value[from..i].trim());
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(value[from..].trim());
    out.retain(|part| !part.is_empty());
    out
}

fn inside<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    value
        .trim()
        .strip_prefix(name)?
        .strip_prefix('(')?
        .strip_suffix(')')
}

/// Columns above this are no layout anybody made by hand.
const MOST: usize = 24;

fn columns_of(value: &str) -> Option<Columns> {
    fn column(value: &str) -> Column {
        if let Some(both) = inside(value, "minmax") {
            return split(both, ',').get(1).map_or(Column::Open, |v| column(v));
        }
        if let Some(part) = value.strip_suffix("fr").and_then(|n| n.parse().ok()) {
            return Column::Part(part);
        }
        px(value).map_or(Column::Open, Column::Px)
    }
    let mut out = Vec::new();
    for part in split(value, ' ') {
        let Some(repeated) = inside(part, "repeat") else {
            out.push(column(part));
            continue;
        };
        let (times, what) = repeated.split_once(',')?;
        let fits = times.trim() == "auto-fit";
        if fits || times.trim() == "auto-fill" {
            let least = split(inside(what, "minmax")?, ',').first().copied()?;
            // `min(16rem, 100%)` keeps a column inside a narrow window.
            let least = match inside(least, "min") {
                Some(all) => split(all, ',').into_iter().find_map(px),
                None => px(least),
            };
            return Some(Columns::Many {
                least: least?,
                fits,
            });
        }
        let times: usize = times.trim().parse().ok().filter(|n| *n <= MOST)?;
        let these: Vec<Column> = split(what, ' ').into_iter().map(column).collect();
        for _ in 0..times {
            out.extend(&these);
        }
    }
    (1..=MOST)
        .contains(&out.len())
        .then_some(Columns::Fixed(out))
}

/// How many columns a child takes, or `None` for all of them.
fn span(value: Option<&str>) -> Option<usize> {
    let Some(value) = value.map(str::trim) else {
        return Some(1);
    };
    if value == "auto" {
        return Some(1);
    }
    if let Some(n) = value.strip_prefix("span ") {
        return n.trim().parse().ok();
    }
    let (from, to) = value.split_once('/')?;
    if let Some(n) = to.trim().strip_prefix("span ") {
        return n.trim().parse().ok();
    }
    let line = |n: &str| n.trim().parse::<usize>().ok();
    line(to)?.checked_sub(line(from)?).filter(|n| *n > 0)
}

impl Room {
    /// The window itself.
    pub const fn window() -> Self {
        Self([WHOLE; BANDS])
    }

    fn each(self, mut change: impl FnMut(usize, Band) -> Band) -> Self {
        let mut at = 0;
        Self(self.0.map(|band| {
            at += 1;
            change(at - 1, band)
        }))
    }

    /// What `node` leaves for what is in it, in the room it is in itself.
    pub fn of(self, node: &RenderNode, design: &Design) -> Self {
        self.each(|band, room| Says::of(node, design, band).within(room))
    }

    /// Text in half or three quarters of its block. Phones show all of it.
    pub fn part_of_text(self, part: f32) -> Self {
        self.each(|band, room| match band {
            0 => room.times(part),
            _ => room,
        })
    }

    /// One of the columns of a gallery in the text. At 600 px it goes over to
    /// two of them, which is somewhere within what counts as a tablet here.
    pub fn part_of_gallery(self, columns: u32) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let part = |of: u32| 1.0 / of.max(1) as f32;
        self.each(|band, room| match band {
            0 => room.times(part(columns)),
            _ => room.times(part(columns.min(2))),
        })
    }

    /// The room for the pictures in `node` and below. `None` when there are none.
    pub fn within(self, node: &RenderNode, design: &Design) -> Option<Self> {
        has_pictures(node).then(|| self.of(node, design))
    }

    /// The room of each child of `node`, which has this room.
    pub fn children(self, node: &RenderNode, design: &Design) -> Vec<Self> {
        let mut out = vec![self; node.children.len()];
        if matches!(node.kind, RenderNodeKind::Table | RenderNodeKind::Tabs) {
            return out;
        }
        for (band, room) in self.0.into_iter().enumerate() {
            for (own, room) in out.iter_mut().zip(kids_of(room, node, design, band)) {
                own.0[band] = room;
            }
        }
        out
    }

    /// The attribute for a picture in this room. `shown` is what the picture is
    /// made at, or less where a text shows it smaller.
    pub fn sizes(self, shown: Option<u32>) -> String {
        let widths = widths();
        #[allow(clippy::cast_precision_loss)]
        let edge = |band: usize| widths.get(band).copied().flatten().map(|px| px as f32);
        #[allow(clippy::cast_precision_loss)]
        let bands = self
            .0
            .map(|room| shown.map_or(room, |w| room.at_most(w as f32)));
        // Widths that say the same are one.
        let mut said = [const { String::new() }; BANDS];
        for (band, room) in bands.into_iter().enumerate() {
            let next = (band + 1..BANDS).find(|next| bands[*next] != room);
            let to = edge(band).unwrap_or(f32::INFINITY);
            let from = next.and_then(edge).unwrap_or(0.0);
            said[band] = match band > 0 && bands[band - 1] == room {
                true => said[band - 1].clone(),
                false => room.said(from, to, band == 0),
            };
        }
        let [wide, tablet, phone] = said;
        let mut out = String::new();
        let mut put = |band: usize, value: &str| {
            let _ = write!(out, "(max-width:{}px) {value},", widths[band].unwrap_or(0));
        };
        // `(max-width:1200px) 100vw,1200px` says it for the narrow ones too.
        let is_whole = wide.starts_with('(') || wide == "100vw";
        let same = |a: &str| a == wide || (is_whole && a == "100vw");
        if phone != tablet {
            put(2, &phone);
        }
        if !same(&tablet) {
            put(1, &tablet);
        }
        out + &wide
    }

    /// The picture that `node` is, in the room around it.
    pub fn picture(self, node: &RenderNode, img: &ImageAsset, design: &Design) -> String {
        #[allow(clippy::cast_precision_loss)]
        let shape = img.width.zip(img.height).filter(|(w, h)| *w > 0 && *h > 0);
        #[allow(clippy::cast_precision_loss)]
        let shape = shape.map(|(w, h)| w as f32 / h as f32);
        let room = self.each(|band, room| {
            let says = Says::of(node, design, band);
            let own = says.within(room);
            // A picture that fills a shape is larger than the shape on one side.
            if says.get("object-fit") != Some("cover") {
                return own;
            }
            let set = |prop| says.get(prop).filter(|v| *v != "auto");
            let tall = set("height").or_else(|| set("min-height"));
            let Some(shape) = shape else { return WHOLE };
            if let Some(tall) = tall {
                let Some(tall) = px(tall) else { return WHOLE };
                return Band {
                    least: own.least.max(tall * shape),
                    ..own
                };
            }
            match set("aspect-ratio").map(ratio) {
                Some(Some(ratio)) => own.times((shape / ratio).max(1.0)),
                Some(None) => WHOLE,
                None => own,
            }
        });
        room.sizes(img.width.filter(|w| *w > 0))
    }
}

fn has_pictures(node: &RenderNode) -> bool {
    node.kind == RenderNodeKind::Image
        || (node.rich
            && node
                .text
                .as_deref()
                .is_some_and(|text| text.contains("<img")))
        || node.children.iter().any(has_pictures)
}

/// The room of each child at one width. Nothing where all have the whole.
fn kids_of(room: Band, node: &RenderNode, design: &Design, band: usize) -> Vec<Band> {
    let says = Says::of(node, design, band);
    let display = says.get("display").unwrap_or_default();
    let is_grid = matches!(display, "grid" | "inline-grid");
    let is_row = matches!(display, "flex" | "inline-flex")
        && says
            .get("flex-direction")
            .is_none_or(|direction| direction.starts_with("row"));
    if !is_grid && !is_row {
        let columns = says.get("column-count").and_then(|n| n.parse::<u8>().ok());
        let own = columns.filter(|n| *n > 1).map(|n| 1.0 / f32::from(n));
        return own.map_or_else(Vec::new, |part| vec![room.times(part); node.children.len()]);
    }
    let columns = says.get("grid-template-columns").filter(|_| is_grid);
    let columns = columns.and_then(columns_of);
    if is_grid && columns.is_none() {
        return Vec::new();
    }
    let kids = node.children.iter().map(|kid| Says::of(kid, design, band));
    let kids: Vec<Says<'_>> = kids.collect();
    let apart = |kid: &Says<'_>| {
        kid.get("display") == Some("none")
            || matches!(kid.get("position"), Some("absolute" | "fixed"))
    };
    let Some(columns) = columns else {
        let wraps = says.get("flex-wrap").is_some_and(|w| w.starts_with("wrap"));
        let own = kids.iter().map(|kid| match apart(kid) {
            true => room,
            false => in_row(room, &kids, kid, wraps),
        });
        return own.collect();
    };
    let spans: Vec<Option<usize>> = kids.iter().map(|k| span(k.get("grid-column"))).collect();
    let moved = |kid: &Says<'_>| apart(kid) || kid.get("grid-area").is_some();
    let in_order = spans.iter().all(|n| *n == Some(1)) && !kids.iter().any(moved);
    let gap = says.get("column-gap").or_else(|| says.get("gap"));
    let grid = Grid {
        columns,
        of: kids.len(),
        in_order,
        gap: gap.and_then(|gap| px(gap.split(' ').next_back()?)),
    };
    let own = kids
        .iter()
        .zip(spans)
        .enumerate()
        .map(|(index, (kid, span))| {
            let span = span.filter(|_| !apart(kid));
            span.map_or(room, |span| grid.room(room, index, span))
        });
    own.collect()
}

/// `4 / 3` or `1.5`.
fn ratio(value: &str) -> Option<f32> {
    let (w, h) = value.split_once('/').unwrap_or((value, "1"));
    let (w, h): (f32, f32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (w > 0.0 && h > 0.0).then_some(w / h)
}

struct Grid {
    columns: Columns,
    /// How many children there are.
    of: usize,
    /// They fill the columns one after the other.
    in_order: bool,
    gap: Option<f32>,
}

impl Grid {
    #[allow(clippy::cast_precision_loss)]
    fn room(&self, room: Band, index: usize, span: usize) -> Band {
        let columns = match &self.columns {
            Columns::Many { .. } if span > 1 => return room,
            Columns::Many { least, fits } => {
                // With one column more each would be narrower than it may be.
                let most = 2.0 * least + self.gap.unwrap_or(REM * 4.0);
                let most = match fits {
                    true => most.max(room.cap / self.of.max(1) as f32),
                    false => most,
                };
                return room.at_most(most);
            }
            Columns::Fixed(columns) => columns,
        };
        if columns.contains(&Column::Open) {
            return room;
        }
        let parts: f32 = columns
            .iter()
            .map(|c| if let Column::Part(n) = c { *n } else { 0.0 })
            .sum();
        // Less than one part leaves room free.
        let wide = |column: &Column| match column {
            Column::Part(n) => room.times(n / parts.max(1.0)),
            Column::Px(px) => room.at_most(*px),
            Column::Open => room,
        };
        if self.in_order {
            return wide(&columns[index % columns.len()]);
        }
        let most = columns.iter().map(wide).reduce(|a, b| Band {
            share: a.share.max(b.share),
            cap: a.cap.max(b.cap),
            least: a.least.max(b.least),
        });
        let most = most.unwrap_or(room).times(span.min(columns.len()) as f32);
        Band {
            share: most.share.min(room.share),
            cap: most.cap.min(room.cap),
            least: most.least.min(room.least),
        }
    }
}

fn in_row(room: Band, kids: &[Says<'_>], kid: &Says<'_>, wraps: bool) -> Band {
    /// How much it grows, and the width it starts from.
    fn flex<'a>(kid: &Says<'a>) -> (f32, Option<&'a str>) {
        let Some(all) = kid.get("flex") else {
            let grows = kid.get("flex-grow").and_then(|n| n.parse().ok());
            return (grows.unwrap_or(0.0), kid.get("flex-basis"));
        };
        let parts: Vec<&str> = all.split_whitespace().collect();
        let grows = parts.first().and_then(|n| n.parse().ok());
        let basis = match parts[..] {
            [_] if grows.is_some() => Some("0"),
            [_, _, basis] => Some(basis),
            _ => None,
        };
        (grows.unwrap_or(0.0), basis)
    }
    let (grows, basis) = flex(kid);
    if grows == 0.0 {
        return basis.map_or(room, |basis| room.sized(basis, REM));
    }
    let share = |kid: &Says<'_>| {
        let (grows, basis) = flex(kid);
        let even = basis.is_some_and(|b| matches!(b, "0" | "0%" | "0px"));
        (even && grows > 0.0).then_some(grows)
    };
    let all: Option<Vec<f32>> = kids.iter().map(share).collect();
    match all.filter(|_| !wraps) {
        Some(all) => room.times(grows / all.iter().sum::<f32>().max(1.0)),
        None => room,
    }
}

impl Band {
    /// One value for windows between `from` and `to`. The widest band may ask
    /// for the width of the window in front of it.
    fn said(self, from: f32, to: f32, is_last: bool) -> String {
        let share = (self.share * 1000.0 - 0.01).ceil() / 10.0;
        let window = format!("{share}vw");
        let cap = (self.cap - 0.01).ceil();
        let least = (self.least - 0.01).ceil();
        let part = share / 100.0;
        if least > 0.0 && least >= cap.min(part * to) {
            return format!("{least}px");
        }
        let floor = match least > part * from {
            true => least,
            false => 0.0,
        };
        let most = if cap >= part * to || !cap.is_finite() {
            window
        } else if cap <= part * from {
            format!("{cap}px")
        } else if is_last && floor == 0.0 && (part - 1.0).abs() < f32::EPSILON {
            return format!("(max-width:{cap}px) 100vw,{cap}px");
        } else {
            format!("min({window},{cap}px)")
        };
        match floor > 0.0 {
            true => format!("max({most},{floor}px)"),
            false => most,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Style;
    use serde_json::{json, Value};

    fn node(kind: RenderNodeKind, style: &Value, children: Vec<RenderNode>) -> RenderNode {
        let mut node = RenderNode::new("n", kind);
        for (key, value) in style.as_object().unwrap() {
            node.style.set(key, value.as_str().unwrap().to_owned());
        }
        node.children = children;
        node
    }

    fn picture(style: &Value) -> RenderNode {
        let mut node = node(RenderNodeKind::Image, style, Vec::new());
        node.image = Some(ImageAsset::new("/a.jpg", "").with_size(1200, 900));
        node
    }

    /// `sizes` of the picture in the first child, `at` its place.
    fn sizes(around: &Value, column: &Value, at: usize, of: usize, image: &Value) -> String {
        let design = Design::default();
        let kid = |_| node(RenderNodeKind::Container, column, vec![picture(image)]);
        let grid = node(
            RenderNodeKind::Container,
            around,
            (0..of).map(kid).collect(),
        );
        let room = Room::window().of(&grid, &design).children(&grid, &design)[at];
        let kid = &grid.children[at];
        let room = room.of(kid, &design).children(kid, &design)[0];
        let image = &kid.children[0];
        room.picture(image, image.image.as_ref().unwrap(), &design)
    }

    #[test]
    fn pictures_of_a_gallery_in_the_text_share_its_room() {
        let text = Room::window().each(|_, room| room.at_most(900.0));
        assert_eq!(
            text.part_of_gallery(3).sizes(Some(1600)),
            "(max-width:768px) 50vw,min(33.4vw,300px)"
        );
    }

    #[test]
    fn columns_share_the_window() {
        let none = json!({});
        let cards = json!({ "display": "grid", "max-width": "78rem", "gap": "24px",
            "grid-template-columns": "repeat(3, minmax(0, 1fr))",
            "tablet:grid-template-columns": "repeat(2, minmax(0, 1fr))",
            "mobile:grid-template-columns": "minmax(0, 1fr)" });
        assert_eq!(
            sizes(&cards, &none, 1, 6, &none),
            "(max-width:480px) 100vw,(max-width:768px) 50vw,min(33.4vw,416px)"
        );
        let many = json!({ "display": "grid", "gap": "20px",
            "grid-template-columns": "repeat(auto-fill, minmax(min(16rem, 100%), 1fr))" });
        assert_eq!(
            sizes(&many, &none, 0, 9, &none),
            "(max-width:532px) 100vw,532px"
        );
        // With two of them in a wide window each has half of it.
        let fit = json!({ "display": "grid", "max-width": "1200px", "gap": "20px",
            "grid-template-columns": "repeat(auto-fit, minmax(200px, 1fr))" });
        assert_eq!(
            sizes(&fit, &none, 0, 2, &none),
            "(max-width:600px) 100vw,600px"
        );
        let uneven = json!({ "display": "grid", "grid-template-columns": "220px 1fr 2fr" });
        assert_eq!(
            sizes(&uneven, &none, 3, 6, &none),
            "(max-width:220px) 100vw,220px"
        );
        assert_eq!(sizes(&uneven, &none, 2, 6, &none), "min(66.7vw,1200px)");
        let wide = json!({ "grid-column": "span 2" });
        assert_eq!(
            sizes(&cards, &wide, 0, 3, &none),
            "(max-width:768px) 100vw,min(66.7vw,832px)"
        );
        let all = json!({ "grid-column": "1 / -1" });
        assert_eq!(
            sizes(&cards, &all, 0, 3, &none),
            "(max-width:1200px) 100vw,1200px"
        );
        let row = json!({ "display": "flex", "mobile:flex-direction": "column" });
        assert_eq!(
            sizes(&row, &json!({ "flex": "1 1 0" }), 0, 2, &none),
            "(max-width:480px) 100vw,min(50vw,1200px)"
        );
        assert_eq!(
            sizes(&row, &json!({ "flex": "0 0 5rem" }), 0, 2, &none),
            "(max-width:480px) 100vw,80px"
        );
    }

    #[test]
    fn what_is_not_known_asks_for_the_larger_file() {
        let none = json!({});
        let old = "(max-width:1200px) 100vw,1200px";
        for around in [
            json!({}),
            json!({ "display": "grid" }),
            json!({ "display": "grid", "grid-template-columns": "auto 1fr" }),
            json!({ "display": "grid", "grid-template-columns": "var(--x)" }),
            json!({ "display": "flex", "flex-wrap": "wrap" }),
            json!({ "display": "flex", "flex-direction": "column" }),
            json!({ "max-width": "var(--site-wide)" }),
            json!({ "width": "calc(100% - 20px)" }),
        ] {
            assert_eq!(sizes(&around, &none, 0, 2, &none), old, "{around}");
        }
        let half = json!({ "width": "50%", "mobile:width": "100%" });
        let tall = json!({ "object-fit": "cover", "height": "60vh" });
        assert_eq!(sizes(&none, &half, 0, 1, &tall), old);
        // A square out of a wide picture needs more of it.
        let square = json!({ "object-fit": "cover", "aspect-ratio": "1 / 1" });
        assert_eq!(
            sizes(&none, &json!({ "width": "300px" }), 0, 1, &square),
            "min(133.4vw,400px)"
        );
        let low = json!({ "object-fit": "cover", "height": "600px" });
        assert_eq!(
            sizes(&none, &json!({ "width": "300px" }), 0, 1, &low),
            "800px"
        );
        let least = json!({ "width": "25%", "min-width": "280px" });
        assert_eq!(
            sizes(&none, &least, 0, 1, &none),
            "max(min(25vw,1200px),280px)"
        );
    }

    #[test]
    fn styles_with_a_name_count_too() {
        let mut node = node(RenderNodeKind::Container, &json!({}), Vec::new());
        node.style = Style::default();
        assert_eq!(columns_of("1fr 1fr"), columns_of("repeat(2, 1fr)"));
        assert_eq!(columns_of("minmax(0,1fr) 2fr"), columns_of("1fr  2fr"));
        assert_eq!(
            columns_of("subgrid"),
            Some(Columns::Fixed(vec![Column::Open]))
        );
        assert_eq!(columns_of("repeat(500, 1fr)"), None);
        assert_eq!(span(Some("2 / 4")), Some(2));
        assert_eq!(span(Some("2 / span 3")), Some(3));
        assert_eq!(span(Some("1 / -1")), None);
        assert_eq!(span(Some("name")), None);
        assert_eq!(ratio("4 / 3"), Some(4.0 / 3.0));
        assert_eq!(ratio("wide"), None);
    }
}
