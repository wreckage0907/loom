//! Pure token aggregation: harvest JSON → provisional design-system tokens.
//!
//! Faithful to the original philosophy: count what the page actually uses,
//! don't idealize. Names are provisional placeholders; values are the law.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::normalize::{format_px, normalize_px, parse_color_string, Rgba};

/// Chroma at or below this value is treated as a neutral.
pub const NEUTRAL_CHROMA: f64 = 16.0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarvestMeta {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub viewport: String,
    #[serde(default)]
    pub color_scheme: String,
    #[serde(default)]
    pub elements: usize,
    #[serde(default)]
    pub tags: BTreeMap<String, usize>,
    #[serde(default)]
    pub harvested_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Harvest {
    #[serde(default)]
    pub meta: HarvestMeta,
    #[serde(default)]
    pub colors: Vec<(String, usize)>,
    #[serde(default)]
    pub fonts: Vec<(String, usize)>,
    #[serde(default)]
    pub font_sizes: Vec<(String, usize)>,
    #[serde(default)]
    pub font_weights: Vec<(String, usize)>,
    #[serde(default)]
    pub radii: Vec<(String, usize)>,
    #[serde(default)]
    pub spacing: Vec<(String, usize)>,
    #[serde(default)]
    pub shadows: Vec<(String, usize)>,
    #[serde(default)]
    pub motions: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenEntry {
    pub name: String,
    pub value: String,
    pub count: usize,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl TokenEntry {
    fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        count: usize,
        category: impl Into<String>,
        comment: Option<String>,
    ) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            count,
            category: category.into(),
            comment,
        }
    }

    fn uses(count: usize) -> Option<String> {
        (count > 0).then(|| format!("{count} uses"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AggregatedTokens {
    #[serde(default)]
    pub meta: HarvestMeta,
    /// Chromatic colors, sorted by usage count descending.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accents: Vec<TokenEntry>,
    /// Low-chroma colors, sorted light → dark.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub neutrals: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub font_sizes: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub font_weights: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spacing: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<TokenEntry>,
    /// Structural zeros mandated by the strict check: `--space-0` and
    /// `--color-transparent`. These are intentionally *not* part of the
    /// observed scales, so sorting/round-tripping the harvest stays clean.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structural: Vec<TokenEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Box<AggregatedTokens>>,
}

impl AggregatedTokens {
    /// All color tokens (accents first, then neutrals).
    pub fn colors(&self) -> impl Iterator<Item = &TokenEntry> {
        self.accents.iter().chain(self.neutrals.iter())
    }

    /// `true` when a dark override set is attached.
    pub fn has_dark(&self) -> bool {
        self.dark.is_some()
    }

    /// Map of token name → value for the light theme.
    pub fn light_map(&self) -> BTreeMap<String, String> {
        self.all_light_tokens()
            .map(|t| (t.name.clone(), t.value.clone()))
            .collect()
    }

    fn all_light_tokens(&self) -> impl Iterator<Item = &TokenEntry> {
        self.structural
            .iter()
            .chain(self.colors())
            .chain(self.fonts.iter())
            .chain(self.font_weights.iter())
            .chain(self.font_sizes.iter())
            .chain(self.spacing.iter())
            .chain(self.radii.iter())
            .chain(self.shadows.iter())
            .chain(self.motions.iter())
    }

    /// Map of token name → value for the dark theme, if present.
    pub fn dark_map(&self) -> BTreeMap<String, String> {
        self.dark
            .as_deref()
            .map(AggregatedTokens::light_map)
            .unwrap_or_default()
    }
}

fn px(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let mut end = 0;
    for (i, c) in trimmed.char_indices() {
        if c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+')) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    trimmed[..end].parse::<f64>().ok().map(normalize_px)
}

fn unique_sorted(values: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for v in values {
        if !out
            .iter()
            .any(|existing| (*existing - v).abs() < f64::EPSILON)
        {
            out.push(v);
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

fn color_entries(harvest: &Harvest) -> Vec<(Rgba, usize)> {
    let mut merged: Vec<(Rgba, usize)> = Vec::new();
    for (raw, count) in &harvest.colors {
        let Some(rgba) = parse_color_string(raw) else {
            continue;
        };
        if rgba.is_transparent() {
            continue;
        }
        let key = rgba.rgba_key();
        if let Some(entry) = merged.iter_mut().find(|(c, _)| c.rgba_key() == key) {
            entry.1 += *count;
        } else {
            merged.push((rgba, *count));
        }
    }
    merged
}

/// Aggregate a harvest into the provisional token set.
pub fn build_tokens(harvest: &Harvest) -> AggregatedTokens {
    let entries = color_entries(harvest);

    let mut neutral_entries: Vec<(Rgba, usize)> = entries
        .iter()
        .copied()
        .filter(|(c, _)| c.chroma() <= NEUTRAL_CHROMA)
        .collect();
    neutral_entries.sort_by(|a, b| b.0.luminance().total_cmp(&a.0.luminance()));

    let neutrals: Vec<TokenEntry> = neutral_entries
        .iter()
        .enumerate()
        .map(|(i, (rgba, count))| {
            TokenEntry::new(
                format!("--color-neutral-{i}"),
                rgba.hex_of(),
                *count,
                "color",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let mut accent_entries: Vec<(Rgba, usize)> = entries
        .iter()
        .copied()
        .filter(|(c, _)| c.chroma() > NEUTRAL_CHROMA)
        .collect();
    accent_entries.sort_by_key(|(_, count)| std::cmp::Reverse(*count));

    let accents: Vec<TokenEntry> = accent_entries
        .iter()
        .enumerate()
        .map(|(i, (rgba, count))| {
            TokenEntry::new(
                format!("--color-accent-{}", i + 1),
                rgba.hex_of(),
                *count,
                "color",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let fonts: Vec<TokenEntry> = harvest
        .fonts
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, (stack, count))| {
            TokenEntry::new(
                format!("--font-{}", i + 1),
                stack.clone(),
                *count,
                "font",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let font_sizes: Vec<TokenEntry> =
        unique_sorted(harvest.font_sizes.iter().filter_map(|(raw, _)| px(raw)))
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                TokenEntry::new(format!("--type-{}", i + 1), format_px(v), 0, "type", None)
            })
            .collect();

    let spacing_values: Vec<f64> =
        unique_sorted(harvest.spacing.iter().filter_map(|(raw, _)| px(raw)))
            .into_iter()
            .filter(|v| *v > 0.0)
            .take(16)
            .collect();
    let spacing: Vec<TokenEntry> = spacing_values
        .into_iter()
        .enumerate()
        .map(|(i, v)| TokenEntry::new(format!("--space-{}", i + 1), format_px(v), 0, "space", None))
        .collect();

    let radii: Vec<TokenEntry> = unique_sorted(harvest.radii.iter().filter_map(|(raw, _)| px(raw)))
        .into_iter()
        .take(12)
        .enumerate()
        .map(|(i, v)| {
            TokenEntry::new(
                format!("--radius-{}", i + 1),
                format_px(v),
                0,
                "radius",
                None,
            )
        })
        .collect();

    let shadows: Vec<TokenEntry> = harvest
        .shadows
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, (value, count))| {
            TokenEntry::new(
                format!("--elevation-{}", i + 1),
                value.clone(),
                *count,
                "elevation",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let motions: Vec<TokenEntry> = harvest
        .motions
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, (value, count))| {
            TokenEntry::new(
                format!("--motion-{}", i + 1),
                value.clone(),
                *count,
                "motion",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let font_weights: Vec<TokenEntry> = harvest
        .font_weights
        .iter()
        .enumerate()
        .map(|(i, (value, count))| {
            TokenEntry::new(
                format!("--font-weight-{}", i + 1),
                value.clone(),
                *count,
                "weight",
                TokenEntry::uses(*count),
            )
        })
        .collect();

    let structural = vec![
        TokenEntry::new(
            "--space-0",
            "0px",
            0,
            "space",
            Some("structural zero".into()),
        ),
        TokenEntry::new(
            "--color-transparent",
            "transparent",
            0,
            "color",
            Some("structural zero".into()),
        ),
    ];

    AggregatedTokens {
        meta: harvest.meta.clone(),
        accents,
        neutrals,
        fonts,
        font_sizes,
        font_weights,
        radii,
        spacing,
        shadows,
        motions,
        structural,
        dark: None,
    }
}

/// Turn a URL into a human-friendly slug: hostname, no `www.`, dots and other
/// separators become dashes. Returns an empty string when the URL is invalid.
pub fn slug_for_url(raw_url: &str) -> String {
    let Ok(url) = url::Url::parse(raw_url) else {
        return String::new();
    };
    let Some(host) = url.host_str() else {
        return String::new();
    };
    let host = host.strip_prefix("www.").unwrap_or(host);

    let mut out = String::with_capacity(host.len());
    let mut last_was_dash = false;
    for ch in host.chars() {
        let mapped = if ch.is_ascii_alphanumeric() || ch == '.' {
            ch.to_ascii_lowercase()
        } else {
            '-'
        };
        if mapped == '-' {
            if !last_was_dash {
                out.push('-');
                last_was_dash = true;
            }
        } else {
            out.push(mapped);
            last_was_dash = false;
        }
    }
    out.replace('.', "-").trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Harvest {
        serde_json::from_str(include_str!("../../tests/fixtures/harvest.sample.json"))
            .expect("fixture deserializes")
    }

    #[test]
    fn fixture_deserializes_with_camel_case_fields() {
        let h = sample();
        assert_eq!(h.meta.url, "https://wallet.example.com/dashboard");
        assert_eq!(h.meta.color_scheme, "normal");
        assert_eq!(h.meta.harvested_at, "2026-02-13T10:00:00.000Z");
        assert_eq!(h.meta.elements, 420);
        assert_eq!(h.meta.tags.get("button"), Some(&12));
        assert_eq!(h.font_sizes.len(), 5);
        assert_eq!(
            h.font_weights,
            vec![("400".into(), 260), ("600".into(), 40)]
        );
    }

    #[test]
    fn accents_by_usage_neutrals_by_luminance() {
        let t = build_tokens(&sample());
        // accent-1 = the brand blue (87 uses, chromatic); never a neutral
        assert_eq!(t.accents[0].name, "--color-accent-1");
        assert_eq!(t.accents[0].value, "#635bff");
        // neutrals: white is neutral-0 (lightest), black last (darkest)
        assert_eq!(t.neutrals[0].value, "#ffffff");
        assert_eq!(t.neutrals.last().unwrap().value, "#000000");
        // transparent was dropped from the observed palette
        assert!(t.colors().all(|c| c.value != "transparent"));
        assert!(!t
            .colors()
            .any(|c| c.value.starts_with("rgba(") && c.value.ends_with(", 0)")));
        // colors() chains accents then neutrals
        assert_eq!(t.colors().next().unwrap().name, "--color-accent-1");
    }

    #[test]
    fn scales_are_observed_and_sorted_ascending() {
        let t = build_tokens(&sample());
        assert_eq!(
            t.font_sizes
                .iter()
                .map(|s| s.value.as_str())
                .collect::<Vec<_>>(),
            vec!["12px", "14px", "16px", "20px", "28px"]
        );
        assert_eq!(
            t.spacing
                .iter()
                .map(|s| s.value.as_str())
                .collect::<Vec<_>>(),
            vec!["4px", "8px", "16px", "24px", "32px"]
        );
        assert_eq!(
            t.radii.iter().map(|r| r.value.as_str()).collect::<Vec<_>>(),
            vec!["8px", "16px"]
        );
        assert_eq!(t.fonts[0].value, "Inter, system-ui");
    }

    #[test]
    fn negative_spacing_is_dropped() {
        let mut h = sample();
        h.spacing = vec![
            ("-44px".into(), 3),
            ("16px".into(), 90),
            ("144.25px".into(), 1),
        ];
        let t = build_tokens(&h);
        assert_eq!(
            t.spacing
                .iter()
                .map(|s| s.value.as_str())
                .collect::<Vec<_>>(),
            vec!["16px", "144.25px"]
        );
    }

    #[test]
    fn font_weights_are_preserved() {
        let t = build_tokens(&sample());
        assert_eq!(t.font_weights.len(), 2);
        assert_eq!(t.font_weights[0].name, "--font-weight-1");
        assert_eq!(t.font_weights[0].value, "400");
        assert_eq!(t.font_weights[0].count, 260);
        assert_eq!(t.font_weights[1].value, "600");
    }

    #[test]
    fn structural_zeros_are_present() {
        let t = build_tokens(&sample());
        let map: BTreeMap<_, _> = t
            .structural
            .iter()
            .map(|t| (t.name.as_str(), t.value.as_str()))
            .collect();
        assert_eq!(map.get("--space-0"), Some(&"0px"));
        assert_eq!(map.get("--color-transparent"), Some(&"transparent"));
        // structural tokens do not pollute the observed scales
        assert!(t.spacing.iter().all(|s| s.name != "--space-0"));
    }

    #[test]
    fn maps_expose_light_tokens() {
        let t = build_tokens(&sample());
        let map = t.light_map();
        assert_eq!(
            map.get("--color-accent-1").map(String::as_str),
            Some("#635bff")
        );
        assert_eq!(map.get("--space-0").map(String::as_str), Some("0px"));
        assert!(t.dark_map().is_empty());
        assert!(!t.has_dark());
    }

    #[test]
    fn slug_for_url_rules() {
        assert_eq!(
            slug_for_url("https://wallet.example.com/dashboard"),
            "wallet-example-com"
        );
        assert_eq!(slug_for_url("https://www.stripe.com"), "stripe-com");
        assert_eq!(slug_for_url("https://Stripe.COM./"), "stripe-com");
        assert_eq!(slug_for_url("not a url"), "");
    }
}
