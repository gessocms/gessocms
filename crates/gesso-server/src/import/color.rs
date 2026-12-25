//! Colors of a stylesheet in the form that styles here have: `#rrggbb` or
//! `rgba(…)`. Knows the ways that pages of today write them.

/// Red, green and blue as in sRGB, each from 0 to 1, and alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color(pub [f64; 4]);

const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff \
beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 \
brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 \
cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b \
darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b \
darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 \
darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f \
darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 \
dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 \
fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 \
green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c \
indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 \
lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 \
lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a \
lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 \
lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff \
maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db \
mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc \
mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 \
navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 \
orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee \
palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd \
powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 \
saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d \
silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa \
springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 \
turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 \
yellowgreen 9acd32";

impl Color {
    pub const CLEAR: Self = Self([0.0; 4]);

    /// `current` is what `currentcolor` stands for.
    pub fn read(raw: &str, current: Option<Self>) -> Option<Self> {
        let raw = raw.trim().to_ascii_lowercase();
        if let Some(hex) = raw.strip_prefix('#') {
            return from_hex(hex);
        }
        let Some((name, rest)) = raw.split_once('(') else {
            return match raw.as_str() {
                "transparent" => Some(Self::CLEAR),
                "currentcolor" => current,
                name => {
                    let mut words = NAMES.split_ascii_whitespace();
                    words.by_ref().step_by(2).find(|w| *w == name)?;
                    let at = NAMES.split_ascii_whitespace().position(|w| w == name)?;
                    from_hex(NAMES.split_ascii_whitespace().nth(at + 1)?)
                }
            };
        };
        let inner = rest.strip_suffix(')')?;
        if name == "color-mix" {
            return mix(inner, current);
        }
        let inner = inner.replace(['/', ','], " ");
        let mut args: Vec<&str> = inner.split_ascii_whitespace().collect();
        let space = match name {
            "color" if !args.is_empty() => args.remove(0),
            _ => "",
        };
        if !(3..=4).contains(&args.len()) {
            return None;
        }
        let at = |i: usize, whole: f64| part(args[i], whole);
        let alpha = match args.get(3) {
            Some(a) => part(a, 1.0)?.clamp(0.0, 1.0),
            None => 1.0,
        };
        let [r, g, b] = match name {
            "rgb" | "rgba" => [
                at(0, 255.0)? / 255.0,
                at(1, 255.0)? / 255.0,
                at(2, 255.0)? / 255.0,
            ],
            "hsl" | "hsla" => from_hsl(hue(args[0])?, share(args[1])?, share(args[2])?),
            "oklch" => {
                let (l, c, h) = (at(0, 1.0)?, at(1, 0.4)?, hue(args[2])?.to_radians());
                from_oklab([l, c * h.cos(), c * h.sin()])
            }
            "oklab" => from_oklab([at(0, 1.0)?, at(1, 0.4)?, at(2, 0.4)?]),
            "lch" => {
                let (l, c, h) = (at(0, 100.0)?, at(1, 150.0)?, hue(args[2])?.to_radians());
                from_lab([l, c * h.cos(), c * h.sin()])
            }
            "lab" => from_lab([at(0, 100.0)?, at(1, 125.0)?, at(2, 125.0)?]),
            "color" if matches!(space, "srgb" | "display-p3") => {
                [at(0, 1.0)?, at(1, 1.0)?, at(2, 1.0)?]
            }
            _ => return None,
        };
        Some(Self([
            r.clamp(0.0, 1.0),
            g.clamp(0.0, 1.0),
            b.clamp(0.0, 1.0),
            alpha,
        ]))
    }

    pub fn alpha(self) -> f64 {
        self.0[3]
    }

    pub fn write(self) -> String {
        let [r, g, b, a] = self.0;
        let [r, g, b] = [r, g, b].map(|v| (v * 255.0).round() as u8);
        if a >= 0.9995 {
            return format!("#{r:02x}{g:02x}{b:02x}");
        }
        if a <= 0.0 {
            return "transparent".into();
        }
        let a = (a * 1000.0).round() / 1000.0;
        format!("rgba({r}, {g}, {b}, {a})")
    }
}

fn from_hex(hex: &str) -> Option<Color> {
    if !hex.is_ascii() || !matches!(hex.len(), 3 | 4 | 6 | 8) {
        return None;
    }
    let step = if hex.len() < 6 { 1 } else { 2 };
    let mut out = [1.0; 4];
    for (i, slot) in out.iter_mut().enumerate().take(hex.len() / step) {
        let digits = &hex[i * step..(i + 1) * step];
        let n = f64::from(u8::from_str_radix(digits, 16).ok()?);
        *slot = if step == 1 { n / 15.0 } else { n / 255.0 };
    }
    Some(Color(out))
}

/// A number, or a percentage of `whole`.
fn part(raw: &str, whole: f64) -> Option<f64> {
    let n = match raw.strip_suffix('%') {
        Some(n) => n.parse::<f64>().ok()? / 100.0 * whole,
        None if raw == "none" => 0.0,
        None => raw.parse().ok()?,
    };
    n.is_finite().then_some(n)
}

fn share(raw: &str) -> Option<f64> {
    let n = raw.trim_end_matches('%').parse::<f64>().ok()? / 100.0;
    n.is_finite().then_some(n.clamp(0.0, 1.0))
}

fn hue(raw: &str) -> Option<f64> {
    if raw == "none" {
        return Some(0.0);
    }
    let (n, turn) = match raw.strip_suffix("turn") {
        Some(n) => (n, 360.0),
        None => (raw.trim_end_matches("deg"), 1.0),
    };
    let n = n.parse::<f64>().ok()? * turn;
    n.is_finite().then_some(n)
}

fn from_hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

fn gamma(v: f64) -> f64 {
    match v {
        v if v <= 0.003_130_8 => 12.92 * v,
        v => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    }
}

fn linear(v: f64) -> f64 {
    match v {
        v if v <= 0.040_45 => v / 12.92,
        v => ((v + 0.055) / 1.055).powf(2.4),
    }
}

fn from_oklab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m_ = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s_ = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_,
        -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_700_9 * s_,
    ]
    .map(gamma)
}

fn to_oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(linear);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_993_7 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// CIE Lab with the white of print, as CSS has it.
fn from_lab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let f = (l + 16.0) / 116.0;
    let back = |t: f64| match t.powi(3) {
        cube if cube > 216.0 / 24389.0 => cube,
        _ => (116.0 * t - 16.0) * 27.0 / 24389.0,
    };
    let (x, y, z) = (
        0.964_22 * back(f + a / 500.0),
        back(f),
        0.825_21 * back(f - b / 200.0),
    );
    [
        3.133_856_1 * x - 1.616_866_7 * y - 0.490_614_6 * z,
        -0.978_768_4 * x + 1.916_141_5 * y + 0.033_454 * z,
        0.071_945_3 * x - 0.228_991_4 * y + 1.405_242_7 * z,
    ]
    .map(gamma)
}

/// `in oklab, <color> [n%], <color> [n%]`. Every space but `srgb` is mixed as
/// oklab, which is close enough to look the same.
fn mix(inner: &str, current: Option<Color>) -> Option<Color> {
    let parts = split(inner, ',');
    let [how, a, b] = parts.as_slice() else {
        return None;
    };
    let read = |raw: &str| {
        let raw = raw.trim();
        match raw.rsplit_once(' ') {
            Some((color, n)) if n.ends_with('%') => {
                Some((Color::read(color, current)?, Some(share(n)?)))
            }
            _ => Some((Color::read(raw, current)?, None)),
        }
    };
    let ((a, pa), (b, pb)) = (read(a)?, read(b)?);
    let (pa, pb) = match (pa, pb) {
        (None, None) => (0.5, 0.5),
        (Some(a), None) => (a, 1.0 - a),
        (None, Some(b)) => (1.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    let sum = pa + pb;
    if sum <= 0.0 {
        return None;
    }
    let (wa, wb) = (pa / sum, pb / sum);
    let alpha = a.0[3] * wa + b.0[3] * wb;
    if alpha <= 0.0 {
        return Some(Color::CLEAR);
    }
    let plain = how.trim() == "in srgb";
    let place = |c: Color| match plain {
        true => [c.0[0], c.0[1], c.0[2]],
        false => to_oklab([c.0[0], c.0[1], c.0[2]]),
    };
    let (ca, cb) = (place(a), place(b));
    let mut mixed = [0.0; 3];
    for i in 0..3 {
        mixed[i] = (ca[i] * a.0[3] * wa + cb[i] * b.0[3] * wb) / alpha;
    }
    let [r, g, b] = if plain { mixed } else { from_oklab(mixed) };
    let within = |v: f64| v.clamp(0.0, 1.0);
    let alpha = within(alpha * sum.min(1.0));
    Some(Color([within(r), within(g), within(b), alpha]))
}

/// Parts of a value between `by`, leaving brackets and quotes whole.
pub fn split(value: &str, by: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut start) = (0usize, None, 0);
    for (i, c) in value.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth = depth.saturating_sub(1),
            (None, c) if depth == 0 && (c == by || (by == ' ' && c.is_ascii_whitespace())) => {
                out.push(&value[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&value[start..]);
    if by == ' ' {
        out.retain(|part| !part.is_empty());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(raw: &str) -> String {
        Color::read(raw, Color::read("#102030", None)).map_or("none".into(), Color::write)
    }

    #[test]
    fn colors_of_today_become_colors_that_styles_can_have() {
        for (raw, want) in [
            ("#FFF", "#ffffff"),
            ("#0f08", "rgba(0, 255, 0, 0.533)"),
            ("rgb(225 29 72 / 1)", "#e11d48"),
            ("rgb(255 255 255/.3)", "rgba(255, 255, 255, 0.3)"),
            ("rgba(45, 27, 16, 0.12)", "rgba(45, 27, 16, 0.12)"),
            ("hsl(221 83% 53%)", "#2463eb"),
            ("hsl(222.2 84% 4.9% / 0.5)", "rgba(2, 8, 23, 0.5)"),
            ("oklch(1 0 0)", "#ffffff"),
            ("oklch(21.6% .006 56.043)", "#1c1917"),
            ("oklch(62.3% .214 259.815)", "#2b7fff"),
            ("lab(100% 0 0)", "#ffffff"),
            ("tomato", "#ff6347"),
            ("currentColor", "#102030"),
            ("transparent", "transparent"),
            ("color-mix(in srgb, #000 50%, #fff)", "#808080"),
            (
                "color-mix(in oklab, #ff0000 40%, transparent)",
                "rgba(255, 0, 0, 0.4)",
            ),
            ("url(x)", "none"),
            ("rgb(1 2)", "none"),
            ("f0f8ff", "none"),
        ] {
            assert_eq!(told(raw), want, "{raw}");
        }
    }
}
