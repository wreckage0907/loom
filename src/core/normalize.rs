//! Pure color & length normalization.
//!
//! This is a direct port of the Node implementation in `src/normalize.js`, with
//! the v0.1 bugs fixed:
//!
//! * `khaki` is `#f0e68c` (not `#f0e686`).
//! * Lengths inside `url(...)` (and quoted strings) are ignored.
//!
//! Nothing in this module touches the filesystem or the clock.

use regex::Regex;

/// An 8-bit RGB color with a floating-point alpha channel in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: f64) -> Self {
        Self { r, g, b, a }
    }

    /// Stable identity key used to merge equal colors (`"99,91,255,1"`).
    pub fn rgba_key(&self) -> String {
        format!("{},{},{},{}", self.r, self.g, self.b, format_alpha(self.a))
    }

    /// `#rrggbb` (alpha is intentionally omitted, matching the Node version).
    pub fn hex_of(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// A CSS-ready value: hex when opaque, `rgba(...)` otherwise.
    pub fn css_string(&self) -> String {
        if self.a >= 1.0 {
            self.hex_of()
        } else {
            format!(
                "rgba({}, {}, {}, {})",
                self.r,
                self.g,
                self.b,
                format_alpha(self.a)
            )
        }
    }

    /// Perceptual luminance `0..=1`, used only for sorting neutrals.
    pub fn luminance(&self) -> f64 {
        (0.2126 * f64::from(self.r) + 0.7152 * f64::from(self.g) + 0.0722 * f64::from(self.b))
            / 255.0
    }

    /// Max-minus-min channel spread. Tiny values mean "neutral".
    pub fn chroma(&self) -> f64 {
        let max = self.r.max(self.g).max(self.b);
        let min = self.r.min(self.g).min(self.b);
        f64::from(max - min)
    }

    /// A fully transparent color.
    pub fn is_transparent(&self) -> bool {
        self.a <= 0.0
    }

    pub fn rgb_tuple(&self) -> (u8, u8, u8) {
        (self.r, self.g, self.b)
    }
}

fn format_alpha(a: f64) -> String {
    if !a.is_finite() {
        return "0".to_string();
    }
    let mut s = format!("{a:.4}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

/// The full CSS named-color table, stored without leading `#`.
pub static NAMED_COLORS: &[(&str, &str)] = &[
    ("aliceblue", "f0f8ff"),
    ("antiquewhite", "faebd7"),
    ("aqua", "00ffff"),
    ("aquamarine", "7fffd4"),
    ("azure", "f0ffff"),
    ("beige", "f5f5dc"),
    ("bisque", "ffe4c4"),
    ("black", "000000"),
    ("blanchedalmond", "ffebcd"),
    ("blue", "0000ff"),
    ("blueviolet", "8a2be2"),
    ("brown", "a52a2a"),
    ("burlywood", "deb887"),
    ("cadetblue", "5f9ea0"),
    ("chartreuse", "7fff00"),
    ("chocolate", "d2691e"),
    ("coral", "ff7f50"),
    ("cornflowerblue", "6495ed"),
    ("cornsilk", "fff8dc"),
    ("crimson", "dc143c"),
    ("cyan", "00ffff"),
    ("darkblue", "00008b"),
    ("darkcyan", "008b8b"),
    ("darkgoldenrod", "b8860b"),
    ("darkgray", "a9a9a9"),
    ("darkgreen", "006400"),
    ("darkgrey", "a9a9a9"),
    ("darkkhaki", "bdb76b"),
    ("darkmagenta", "8b008b"),
    ("darkolivegreen", "556b2f"),
    ("darkorange", "ff8c00"),
    ("darkorchid", "9932cc"),
    ("darkred", "8b0000"),
    ("darksalmon", "e9967a"),
    ("darkseagreen", "8fbc8f"),
    ("darkslateblue", "483d8b"),
    ("darkslategray", "2f4f4f"),
    ("darkslategrey", "2f4f4f"),
    ("darkturquoise", "00ced1"),
    ("darkviolet", "9400d3"),
    ("deeppink", "ff1493"),
    ("deepskyblue", "00bfff"),
    ("dimgray", "696969"),
    ("dimgrey", "696969"),
    ("dodgerblue", "1e90ff"),
    ("firebrick", "b22222"),
    ("floralwhite", "fffaf0"),
    ("forestgreen", "228b22"),
    ("fuchsia", "ff00ff"),
    ("gainsboro", "dcdcdc"),
    ("ghostwhite", "f8f8ff"),
    ("gold", "ffd700"),
    ("goldenrod", "daa520"),
    ("gray", "808080"),
    ("green", "008000"),
    ("greenyellow", "adff2f"),
    ("grey", "808080"),
    ("honeydew", "f0fff0"),
    ("hotpink", "ff69b4"),
    ("indianred", "cd5c5c"),
    ("indigo", "4b0082"),
    ("ivory", "fffff0"),
    ("khaki", "f0e68c"),
    ("lavender", "e6e6fa"),
    ("lavenderblush", "fff0f5"),
    ("lawngreen", "7cfc00"),
    ("lemonchiffon", "fffacd"),
    ("lightblue", "add8e6"),
    ("lightcoral", "f08080"),
    ("lightcyan", "e0ffff"),
    ("lightgoldenrodyellow", "fafad2"),
    ("lightgray", "d3d3d3"),
    ("lightgreen", "90ee90"),
    ("lightgrey", "d3d3d3"),
    ("lightpink", "ffb6c1"),
    ("lightsalmon", "ffa07a"),
    ("lightseagreen", "20b2aa"),
    ("lightskyblue", "87cefa"),
    ("lightslategray", "778899"),
    ("lightslategrey", "778899"),
    ("lightsteelblue", "b0c4de"),
    ("lightyellow", "ffffe0"),
    ("lime", "00ff00"),
    ("limegreen", "32cd32"),
    ("linen", "faf0e6"),
    ("magenta", "ff00ff"),
    ("maroon", "800000"),
    ("mediumaquamarine", "66cdaa"),
    ("mediumblue", "0000cd"),
    ("mediumorchid", "ba55d3"),
    ("mediumpurple", "9370db"),
    ("mediumseagreen", "3cb371"),
    ("mediumslateblue", "7b68ee"),
    ("mediumspringgreen", "00fa9a"),
    ("mediumturquoise", "48d1cc"),
    ("mediumvioletred", "c71585"),
    ("midnightblue", "191970"),
    ("mintcream", "f5fffa"),
    ("mistyrose", "ffe4e1"),
    ("moccasin", "ffe4b5"),
    ("navajowhite", "ffdead"),
    ("navy", "000080"),
    ("oldlace", "fdf5e6"),
    ("olive", "808000"),
    ("olivedrab", "6b8e23"),
    ("orange", "ffa500"),
    ("orangered", "ff4500"),
    ("orchid", "da70d6"),
    ("palegoldenrod", "eee8aa"),
    ("palegreen", "98fb98"),
    ("paleturquoise", "afeeee"),
    ("palevioletred", "db7093"),
    ("papayawhip", "ffefd5"),
    ("peachpuff", "ffdab9"),
    ("peru", "cd853f"),
    ("pink", "ffc0cb"),
    ("plum", "dda0dd"),
    ("powderblue", "b0e0e6"),
    ("purple", "800080"),
    ("rebeccapurple", "663399"),
    ("red", "ff0000"),
    ("rosybrown", "bc8f8f"),
    ("royalblue", "4169e1"),
    ("saddlebrown", "8b4513"),
    ("salmon", "fa8072"),
    ("sandybrown", "f4a460"),
    ("seagreen", "2e8b57"),
    ("seashell", "fff5ee"),
    ("sienna", "a0522d"),
    ("silver", "c0c0c0"),
    ("skyblue", "87ceeb"),
    ("slateblue", "6a5acd"),
    ("slategray", "708090"),
    ("slategrey", "708090"),
    ("snow", "fffafa"),
    ("springgreen", "00ff7f"),
    ("steelblue", "4682b4"),
    ("tan", "d2b48c"),
    ("teal", "008080"),
    ("thistle", "d8bfd8"),
    ("tomato", "ff6347"),
    ("turquoise", "40e0d0"),
    ("violet", "ee82ee"),
    ("wheat", "f5deb3"),
    ("white", "ffffff"),
    ("whitesmoke", "f5f5f5"),
    ("yellow", "ffff00"),
    ("yellowgreen", "9acd32"),
];

/// Look up a named color (case-insensitive).
pub fn named_color(name: &str) -> Option<Rgba> {
    NAMED_COLORS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .and_then(|(_, hex)| parse_hex(hex))
}

/// The documented root font size assumption: `1 rem == 1 em == 16px`.
pub const PX_PER_EM: f64 = 16.0;

fn hex_re() -> &'static Regex {
    static_regex!(r"#([0-9a-fA-F]{3,8})")
}

fn func_color_re() -> &'static Regex {
    static_regex!(r"(?i)\b(rgba?|hsla?|oklch|oklab)\(\s*([^)]*)\)")
}

fn word_re() -> &'static Regex {
    static_regex!(r"[a-zA-Z]{3,20}")
}

fn length_re() -> &'static Regex {
    static_regex!(r"(\d+(?:\.\d+)?|\.\d+)(px|rem|em)")
}

/// Parse a 3/4/6/8 digit hex string, with or without a leading `#`.
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let t = s.trim().trim_start_matches('#').to_ascii_lowercase();
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    match t.len() {
        3 => {
            let h = |i: usize| u8::from_str_radix(&t[i..i + 1], 16).ok();
            Some(Rgba::new(h(0)? * 17, h(1)? * 17, h(2)? * 17, 1.0))
        }
        4 => {
            let h = |i: usize| u8::from_str_radix(&t[i..i + 1], 16).ok();
            Some(Rgba::new(
                h(0)? * 17,
                h(1)? * 17,
                h(2)? * 17,
                f64::from(h(3)? * 17) / 255.0,
            ))
        }
        6 => Some(Rgba::new(byte(0)?, byte(2)?, byte(4)?, 1.0)),
        8 => Some(Rgba::new(
            byte(0)?,
            byte(2)?,
            byte(4)?,
            f64::from(byte(6)?) / 255.0,
        )),
        _ => None,
    }
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn component_number(part: &str) -> Option<f64> {
    let cleaned = part.trim().trim_end_matches('%').trim();
    if cleaned.is_empty() {
        return Some(0.0);
    }
    cleaned.parse::<f64>().ok()
}

fn split_color_args(inner: &str) -> Vec<String> {
    // Comma syntax takes precedence, exactly like the reference checker.
    if inner.contains(',') {
        inner
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        inner
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect()
    }
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = (s / 100.0).clamp(0.0, 1.0);
    let l = (l / 100.0).clamp(0.0, 1.0);

    let hue = |p: f64, q: f64, mut t: f64| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 1.0 / 2.0 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };

    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        (
            hue(p, q, h + 1.0 / 3.0),
            hue(p, q, h),
            hue(p, q, h - 1.0 / 3.0),
        )
    };

    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

/// OKLab (`L` 0–1, `a`, `b`) → gamma-encoded sRGB bytes, clamped to gamut.
/// Matrices from CSS Color 4 (Björn Ottosson's reference implementation).
fn oklab_to_rgb(l: f64, a: f64, b: f64) -> (u8, u8, u8) {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let lin = [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3,
    ];
    let encode = |c: f64| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let v = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (encode(lin[0]), encode(lin[1]), encode(lin[2]))
}

/// `oklch()` / `oklab()` channels. `none` reads as 0, `%` scales per CSS
/// Color 4 (L: 100% = 1; C and a/b: 100% = 0.4), hue accepts a `deg` suffix.
fn parse_ok_color(fn_name: &str, parts: &[String]) -> Option<Rgba> {
    if parts.len() < 3 {
        return None;
    }
    let num = |raw: &str, pct_scale: f64| -> Option<f64> {
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("none") {
            return Some(0.0);
        }
        if let Some(p) = raw.strip_suffix('%') {
            return p.trim().parse::<f64>().ok().map(|v| v / 100.0 * pct_scale);
        }
        raw.trim_end_matches("deg").parse::<f64>().ok()
    };
    let l = num(&parts[0], 1.0)?;
    let (a, b) = if fn_name == "oklch" {
        let c = num(&parts[1], 0.4)?;
        let h = num(&parts[2], 1.0)?.to_radians();
        (c * h.cos(), c * h.sin())
    } else {
        (num(&parts[1], 0.4)?, num(&parts[2], 0.4)?)
    };
    let alpha = match parts.get(3) {
        Some(raw) => num(raw, 1.0)?,
        None => 1.0,
    };
    let (r, g, bl) = oklab_to_rgb(l, a, b);
    Some(Rgba::new(r, g, bl, clamp01(alpha)))
}

/// Parse a functional color given its name (`rgb`, `rgba`, `hsl`, `hsla`,
/// `oklch`, `oklab`) and the text between the parentheses.
pub fn parse_func_color(fn_name: &str, inner: &str) -> Option<Rgba> {
    let fn_name = fn_name.trim().to_ascii_lowercase();
    let parts = split_color_args(inner);
    if parts.is_empty() {
        return None;
    }
    if fn_name == "oklch" || fn_name == "oklab" {
        return parse_ok_color(&fn_name, &parts);
    }
    let vals: Vec<f64> = parts
        .iter()
        .map(|p| component_number(p))
        .collect::<Option<Vec<_>>>()?;

    if fn_name.starts_with("hsl") {
        let h = vals.first().copied().unwrap_or(0.0);
        let s = vals.get(1).copied().unwrap_or(0.0);
        let l = vals.get(2).copied().unwrap_or(0.0);
        let a = match parts.get(3) {
            Some(raw) if raw.trim_end().ends_with('%') => vals[3] / 100.0,
            Some(_) => vals[3],
            None => 1.0,
        };
        let (r, g, b) = hsl_to_rgb(h, s, l);
        return Some(Rgba::new(r, g, b, clamp01(a)));
    }

    // rgb() / rgba()
    if vals.len() < 3 {
        return None;
    }
    let channel = |i: usize| -> u8 {
        let raw = &parts[i];
        let v = vals[i];
        let out = if raw.trim_end().ends_with('%') {
            (v * 255.0 / 100.0).round()
        } else {
            v.round()
        };
        out.clamp(0.0, 255.0) as u8
    };
    let a = match parts.get(3) {
        Some(raw) if raw.trim_end().ends_with('%') => vals[3] / 100.0,
        Some(_) => vals[3],
        None => 1.0,
    };
    Some(Rgba::new(channel(0), channel(1), channel(2), clamp01(a)))
}

/// Parse `rgb(...)` / `rgba(...)`.
pub fn parse_rgb(s: &str) -> Option<Rgba> {
    parse_function_string(s, "rgb")
}

/// Parse `hsl(...)` / `hsla(...)`.
pub fn parse_hsl(s: &str) -> Option<Rgba> {
    parse_function_string(s, "hsl")
}

fn parse_function_string(s: &str, expected: &str) -> Option<Rgba> {
    let trimmed = s.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with(expected) || !trimmed.ends_with(')') {
        return None;
    }
    let open = trimmed.find('(')?;
    let name = trimmed[..open].trim();
    if !name.eq_ignore_ascii_case(expected) && !name.eq_ignore_ascii_case(&format!("{expected}a")) {
        return None;
    }
    parse_func_color(name, &trimmed[open + 1..trimmed.len() - 1])
}

/// Parse any single CSS color string: hex, `rgb()/rgba()`, `hsl()/hsla()`,
/// a named color, or `transparent`.
pub fn parse_color_string(s: &str) -> Option<Rgba> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("transparent") {
        return Some(Rgba::new(0, 0, 0, 0.0));
    }

    let lower = trimmed.to_ascii_lowercase();
    let looks_hex = trimmed.starts_with('#')
        // bare hex is accepted too, but only plausible lengths, and never an
        // all-digit string: `800` is a font weight, not `#880000`.
        || (matches!(trimmed.len(), 3 | 4 | 6 | 8)
            && trimmed.chars().all(|c| c.is_ascii_hexdigit())
            && !trimmed.chars().all(|c| c.is_ascii_digit()));
    if looks_hex {
        if let Some(c) = parse_hex(trimmed) {
            return Some(c);
        }
    }

    if (lower.starts_with("rgb(") || lower.starts_with("rgba(")) && trimmed.ends_with(')') {
        return parse_rgb(trimmed);
    }
    if (lower.starts_with("hsl(") || lower.starts_with("hsla(")) && trimmed.ends_with(')') {
        return parse_hsl(trimmed);
    }
    for name in ["oklch", "oklab"] {
        if lower.starts_with(&format!("{name}(")) && trimmed.ends_with(')') {
            return parse_func_color(name, &trimmed[name.len() + 1..trimmed.len() - 1]);
        }
    }

    named_color(trimmed)
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn is_url_start(chars: &[char], i: usize) -> bool {
    if i + 4 > chars.len() {
        return false;
    }
    let candidate: String = chars[i..i + 4].iter().collect();
    if !candidate.eq_ignore_ascii_case("url(") {
        return false;
    }
    // Require a function boundary (`curl(` is not a URL token).
    if i > 0 && is_ident_char(chars[i - 1]) {
        return false;
    }
    true
}

fn find_closing_quote(chars: &[char], start: usize) -> Option<usize> {
    let quote = chars[start];
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == quote {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Remove `url(...)` tokens and quoted strings so their contents can never be
/// mistaken for colors or lengths.
pub fn strip_url_and_quotes(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];

        if c == '\'' || c == '"' {
            if let Some(close) = find_closing_quote(&chars, i) {
                out.push(' ');
                i = close + 1;
            } else {
                out.push(c);
                i += 1;
            }
            continue;
        }

        if is_url_start(&chars, i) {
            let mut depth = 1usize;
            i += 4;
            while i < chars.len() {
                match chars[i] {
                    '\'' | '"' => {
                        if let Some(close) = find_closing_quote(&chars, i) {
                            i = close + 1;
                        } else {
                            i += 1;
                        }
                    }
                    '(' => {
                        depth += 1;
                        i += 1;
                    }
                    ')' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    '\\' => i += 2,
                    _ => i += 1,
                }
            }
            out.push(' ');
            continue;
        }

        out.push(c);
        i += 1;
    }

    out
}

/// All colors in a CSS value string, as `(raw_token, rgba)` pairs.
///
/// `include_named = false` skips bare words (used for gap-manifest comments,
/// where prose like "the gold accent" must not whitelist a color).
pub fn extract_colors(value: &str, include_named: bool) -> Vec<(String, Rgba)> {
    let stripped = strip_url_and_quotes(value);
    let mut found = Vec::new();

    // Hex colors. Skip HTML entities (`&#39;`) and hex fragments such as
    // `url(#id)` (already removed above).
    for cap in hex_re().captures_iter(&stripped) {
        let Some(whole) = cap.get(0) else {
            continue;
        };
        let before = whole
            .start()
            .checked_sub(1)
            .and_then(|i| stripped.as_bytes().get(i));
        if before == Some(&b'&') {
            continue;
        }
        let end_byte = stripped.as_bytes().get(whole.end());
        if matches!(end_byte, Some(b) if b.is_ascii_hexdigit()) {
            continue;
        }
        if let Some(c) = parse_hex(&cap[1]) {
            found.push((whole.as_str().to_string(), c));
        }
    }

    // Functional colors.
    for cap in func_color_re().captures_iter(&stripped) {
        if let (Some(whole), Some(c)) = (cap.get(0), parse_func_color(&cap[1], &cap[2])) {
            found.push((whole.as_str().to_string(), c));
        }
    }

    // Named colors and `transparent`, word-bounded and case-insensitive.
    if include_named {
        for m in word_re().find_iter(&stripped) {
            let start = m.start();
            let end = m.end();
            let prev = start
                .checked_sub(1)
                .and_then(|i| stripped.as_bytes().get(i));
            let next = stripped.as_bytes().get(end);
            if matches!(prev, Some(b) if is_ident_char(*b as char)) {
                continue;
            }
            if matches!(next, Some(b) if is_ident_char(*b as char)) {
                continue;
            }
            let word = m.as_str();
            if word.eq_ignore_ascii_case("transparent") {
                found.push((word.to_string(), Rgba::new(0, 0, 0, 0.0)));
            } else if let Some(c) = named_color(word) {
                found.push((word.to_string(), c));
            }
        }
    }

    found
}

/// All `px` / `rem` / `em` lengths in a value string, normalized to pixels.
///
/// `%`, `vw`, `vh`, `fr`, and anything inside `url(...)` or quotes are ignored.
pub fn extract_lengths(value: &str, root_em_px: f64) -> Vec<(String, f64)> {
    let stripped = strip_url_and_quotes(value);
    let mut out = Vec::new();

    for cap in length_re().captures_iter(&stripped) {
        let Some(whole) = cap.get(0) else {
            continue;
        };
        let next = stripped.as_bytes().get(whole.end());
        if matches!(next, Some(b) if is_ident_char(*b as char)) {
            continue;
        }
        let Ok(n) = cap[1].parse::<f64>() else {
            continue;
        };
        let unit = &cap[2];
        let px = if unit == "px" { n } else { n * root_em_px };
        out.push((whole.as_str().to_string(), normalize_px(px)));
    }

    out
}

/// 2^52: every integer below this is exact in an f64 and fits an i64.
const EXACT_INT_LIMIT: f64 = 4_503_599_627_370_496.0;

/// Round to two decimal places, normalizing `-0.0` to `0.0`.
pub fn normalize_px(px: f64) -> f64 {
    if !px.is_finite() {
        return 0.0;
    }
    let scaled = px * 100.0;
    // Past 2^52 an f64 has no hundredths left to round, and `* 100.0` can
    // overflow to infinity, so the value is already as normal as it gets.
    if !scaled.is_finite() || scaled.abs() >= EXACT_INT_LIMIT {
        return px;
    }
    let rounded = scaled.round() / 100.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// Alias for [`normalize_px`], kept for callers that think in terms of
/// rounding rather than normalization.
pub fn round_px(v: f64) -> f64 {
    normalize_px(v)
}

/// Render a pixel value the way the Node implementation does (`16px`,
/// `1.5px`, `144.25px`).
pub fn format_px(v: f64) -> String {
    let n = normalize_px(v);
    if (n - n.round()).abs() < 1e-9 && n.abs() < EXACT_INT_LIMIT {
        format!("{}px", n.round() as i64)
    } else {
        format!("{n}px")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_lengths_stay_finite_and_exact() {
        assert_eq!(normalize_px(-2.7e306), -2.7e306);
        assert_eq!(normalize_px(normalize_px(1e300)), 1e300);
        assert!(format_px(1e20).starts_with("100000000000000000000"));
        assert_eq!(format_px(-0.001), "0px");
        assert_eq!(format_px(1.234), "1.23px");
    }

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "expected {b}, got {a}");
    }

    #[test]
    fn named_color_table_is_complete() {
        assert_eq!(NAMED_COLORS.len(), 148);
        assert_eq!(named_color("khaki").unwrap().hex_of(), "#f0e68c");
    }

    #[test]
    fn khaki_is_fixed() {
        let khaki = parse_color_string("khaki").expect("khaki");
        assert_eq!(khaki.hex_of(), "#f0e68c");
        assert_eq!(khaki.rgb_tuple(), (240, 230, 140));
    }

    #[test]
    fn hex_parsing_3_4_6_8_digit() {
        assert_eq!(parse_hex("fff"), Some(Rgba::new(255, 255, 255, 1.0)));
        let c = parse_hex("abcd").unwrap();
        assert_eq!(c.rgb_tuple(), (170, 187, 204));
        approx(c.a, 221.0 / 255.0);
        assert_eq!(parse_hex("635bff"), Some(Rgba::new(99, 91, 255, 1.0)));
        let c = parse_hex("635bff80").unwrap();
        assert_eq!(c.rgb_tuple(), (99, 91, 255));
        approx(c.a, 128.0 / 255.0);
        assert_eq!(parse_hex("ffffffffff"), None);
        assert_eq!(parse_hex("#635bff"), Some(Rgba::new(99, 91, 255, 1.0)));
    }

    #[test]
    fn rgb_numbers_percents_alpha_slash() {
        assert_eq!(
            parse_func_color("rgb", "99, 91, 255"),
            Some(Rgba::new(99, 91, 255, 1.0))
        );
        let c = parse_func_color("rgba", "0, 0, 0, 0.08").unwrap();
        assert_eq!(c.rgb_tuple(), (0, 0, 0));
        approx(c.a, 0.08);
        assert_eq!(
            parse_func_color("rgb", "100%, 50%, 0%"),
            Some(Rgba::new(255, 128, 0, 1.0))
        );
        let c = parse_func_color("rgb", "99 91 255 / .5").unwrap();
        assert_eq!(c.rgb_tuple(), (99, 91, 255));
        approx(c.a, 0.5);
    }

    #[test]
    fn hsl_including_out_of_range_hue() {
        let c = parse_func_color("hsl", "0, 100%, 50%").unwrap();
        assert_eq!(c.rgb_tuple(), (255, 0, 0));
        let c = parse_func_color("hsla", "240, 100%, 50%, 0.5").unwrap();
        assert_eq!(c.rgb_tuple(), (0, 0, 255));
        approx(c.a, 0.5);
        let c = parse_func_color("hsl", "360, 100%, 50%").unwrap();
        assert_eq!(c, Rgba::new(255, 0, 0, 1.0));
        let c = parse_func_color("hsl", "-120, 100%, 50%").unwrap();
        assert_eq!(c.rgb_tuple(), (0, 0, 255));
    }

    #[test]
    fn oklch_and_oklab() {
        // CSS Color 4 reference: sRGB red.
        let red = parse_func_color("oklch", "0.627955 0.257683 29.2339").unwrap();
        assert_eq!(red.rgb_tuple(), (255, 0, 0));
        assert_eq!(
            parse_color_string("oklch(1 0 0)"),
            Some(Rgba::new(255, 255, 255, 1.0))
        );
        assert_eq!(
            parse_color_string("oklch(0 0 0)"),
            Some(Rgba::new(0, 0, 0, 1.0))
        );
        // frappe-ui gray-900 ≈ #171717; percent and `none` forms.
        assert_eq!(
            parse_color_string("oklch(0.205 0 0)").unwrap().rgb_tuple(),
            (23, 23, 23)
        );
        assert_eq!(
            parse_color_string("OKLCH(20.5% 0% none)")
                .unwrap()
                .rgb_tuple(),
            (23, 23, 23)
        );
        let c = parse_func_color("oklch", "0.627955 0.257683 29.2339deg / 0.5").unwrap();
        assert_eq!(c.rgb_tuple(), (255, 0, 0));
        approx(c.a, 0.5);
        let c = parse_color_string("oklab(0.627955 0.224863 0.125846)").unwrap();
        assert_eq!(c.rgb_tuple(), (255, 0, 0));
        // Found inside a longer value.
        let found = extract_colors("1px solid oklch(0.205 0 0 / 50%)", false);
        assert_eq!(found.len(), 1);
        approx(found[0].1.a, 0.5);
    }

    #[test]
    fn bare_digits_are_not_hex() {
        assert_eq!(parse_color_string("800"), None);
        assert_eq!(parse_color_string("420"), None);
        assert_eq!(
            parse_color_string("fff").map(|c| c.rgb_tuple()),
            Some((255, 255, 255))
        );
    }

    #[test]
    fn parse_color_string_variants() {
        assert_eq!(
            parse_color_string("#635bff"),
            Some(Rgba::new(99, 91, 255, 1.0))
        );
        assert_eq!(
            parse_color_string("rebeccapurple"),
            Some(Rgba::new(102, 51, 153, 1.0))
        );
        assert_eq!(
            parse_color_string("transparent"),
            Some(Rgba::new(0, 0, 0, 0.0))
        );
        assert_eq!(parse_color_string("inherit"), None);
        assert_eq!(parse_color_string("17px"), None);
    }

    #[test]
    fn extract_colors_mixed_and_url_skipped() {
        let found = extract_colors(
            "background: #fff url(img.png) no-repeat, rgb(99,91,255)",
            true,
        );
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].1, Rgba::new(255, 255, 255, 1.0));
        assert_eq!(found[1].1, Rgba::new(99, 91, 255, 1.0));

        let prose = extract_colors("gold accent for the primary", false);
        assert!(prose.is_empty());
    }

    #[test]
    fn extract_colors_skips_html_entities_and_url_fragments() {
        assert!(extract_colors("&#39;", true).is_empty());
        assert!(extract_colors("url(#gradient) #fff", true)
            .iter()
            .any(|(_, c)| *c == Rgba::new(255, 255, 255, 1.0)));
        assert_eq!(extract_colors("url(#123456)", true).len(), 0);
    }

    #[test]
    fn extract_lengths_units_and_url() {
        assert_eq!(
            extract_lengths("16px 1.5rem", PX_PER_EM),
            vec![("16px".to_string(), 16.0), ("1.5rem".to_string(), 24.0)]
        );
        assert_eq!(
            extract_lengths("0.5em", PX_PER_EM),
            vec![("0.5em".to_string(), 8.0)]
        );
        assert!(extract_lengths("50% 100vw 1fr", PX_PER_EM).is_empty());
        // reference checker is case-sensitive on units; computed styles are lowercase
        assert!(extract_lengths("12PX", PX_PER_EM).is_empty());
        // v0.1 bug: `px` inside url() was counted
        let found = extract_lengths("url(icon-24px.svg) 16px", PX_PER_EM);
        assert_eq!(found, vec![("16px".to_string(), 16.0)]);
        assert!(extract_lengths(r#"content: "12px" 8px"#, PX_PER_EM)
            .iter()
            .all(|(src, _)| !src.contains("12px")));
    }

    #[test]
    fn rgba_helpers() {
        assert_eq!(Rgba::new(1, 2, 3, 1.0).rgba_key(), "1,2,3,1");
        assert_eq!(Rgba::new(99, 91, 255, 1.0).hex_of(), "#635bff");
        assert_eq!(Rgba::new(0, 0, 0, 0.5).css_string(), "rgba(0, 0, 0, 0.5)");
        assert!(Rgba::new(255, 255, 255, 1.0).luminance() > Rgba::new(0, 0, 0, 1.0).luminance());
        assert_eq!(Rgba::new(99, 91, 255, 1.0).chroma(), 164.0);
        assert_eq!(Rgba::new(128, 128, 128, 1.0).chroma(), 0.0);
        assert!(Rgba::new(0, 0, 0, 0.0).is_transparent());
        assert_eq!(Rgba::new(1, 2, 3, 1.0).rgb_tuple(), (1, 2, 3));
    }

    #[test]
    fn rounding_helpers() {
        assert_eq!(normalize_px(16.0), 16.0);
        assert_eq!(normalize_px(144.254), 144.25);
        assert_eq!(normalize_px(-0.0), 0.0);
        assert_eq!(format_px(16.0), "16px");
        assert_eq!(format_px(1.5), "1.5px");
        assert_eq!(format_px(144.25), "144.25px");
        assert_eq!(round_px(8.0), 8.0);
    }
}
