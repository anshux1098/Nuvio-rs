//! Zero-decision discovery helpers shared across Desktop and Android TV:
//! Top 10 ranked picks, Genius Browse-style mood shelves, reason labels, and Surprise Me.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::addon::MetaPreview;

/// A ranked item in the Top 10 Today shelf with an editorial reason badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedPick {
    pub rank: usize,
    pub reason_label: String,
    pub item: MetaPreview,
}

/// A curated mood shelf generated from available catalog items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoodShelf {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub items: Vec<MetaPreview>,
}

/// A single Surprise Me pick with an explanation badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurprisePick {
    pub reason_label: String,
    pub item: MetaPreview,
}

fn parse_rating(raw: Option<&str>) -> f64 {
    raw.and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn parse_year(raw: Option<&str>) -> i32 {
    let Some(text) = raw else {
        return 0;
    };
    text.chars()
        .collect::<Vec<_>>()
        .windows(4)
        .find_map(|w| {
            let s: String = w.iter().collect();
            let y = s.parse::<i32>().ok()?;
            (1900..=2100).contains(&y).then_some(y)
        })
        .unwrap_or(0)
}

fn parse_runtime_minutes(raw: Option<&str>) -> Option<u32> {
    let text = raw?.trim().to_ascii_lowercase();
    if text.is_empty() {
        return None;
    }
    if text.contains('h') {
        let mut total = 0u32;
        let mut num = String::new();
        for ch in text.chars() {
            if ch.is_ascii_digit() {
                num.push(ch);
            } else if ch == 'h' {
                total += num.parse::<u32>().unwrap_or(0) * 60;
                num.clear();
            } else if ch == 'm' {
                total += num.parse::<u32>().unwrap_or(0);
                num.clear();
            }
        }
        if total > 0 {
            return Some(total);
        }
    }
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|&m| m > 0)
}

/// Computes a short Apple TV / Netflix-style reason label for a catalog card.
pub fn compute_reason_label(item: &MetaPreview, rank: Option<usize>) -> String {
    if let Some(r) = rank {
        if r <= 3 {
            let kind = if item.media_type == "series" {
                "Series"
            } else {
                "Movies"
            };
            return format!("#{r} in {kind}");
        }
    }
    let rating = parse_rating(item.imdb_rating.as_deref());
    let year = parse_year(item.release_info.as_deref().or(item.released.as_deref()));
    if rating >= 8.3 {
        return format!("Acclaimed ★ {:.1}", rating);
    }
    if year >= 2025 {
        return "New Release".to_string();
    }
    if rating >= 7.6 {
        return format!("Top Rated ★ {:.1}", rating);
    }
    if let Some(first_genre) = item.genres.first() {
        return first_genre.clone();
    }
    if item.media_type == "series" {
        "Trending Series".to_string()
    } else {
        "Trending Movie".to_string()
    }
}

/// Builds a deduplicated Top 10 Today ranked list preserving catalog prominence while rewarding quality.
pub fn build_top_ten_picks(catalog_items: &[MetaPreview]) -> Vec<RankedPick> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for item in catalog_items {
        let key = format!("{}:{}", item.media_type, item.id);
        if seen.insert(key) {
            unique.push(item.clone());
        }
    }
    unique
        .into_iter()
        .take(10)
        .enumerate()
        .map(|(idx, item)| {
            let rank = idx + 1;
            let reason_label = compute_reason_label(&item, Some(rank));
            RankedPick {
                rank,
                reason_label,
                item,
            }
        })
        .collect()
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Curates Apple TV "Genius Browse"-style mood rows from available catalog items.
pub fn build_mood_rows(catalog_items: &[MetaPreview]) -> Vec<MoodShelf> {
    let mut seen_global = HashSet::new();
    let deduped: Vec<MetaPreview> = catalog_items
        .iter()
        .filter(|item| seen_global.insert(format!("{}:{}", item.media_type, item.id)))
        .cloned()
        .collect();

    struct MoodRule {
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        genres: &'static [&'static str],
        keywords: &'static [&'static str],
        max_runtime_min: Option<u32>,
    }

    const RULES: &[MoodRule] = &[
        MoodRule {
            id: "tense-thrillers",
            title: "Tense Psychological Thrillers",
            subtitle: "Edge-of-your-seat suspense, mysteries, and dark twists",
            genres: &["thriller", "mystery", "horror"],
            keywords: &["killer", "detective", "conspiracy", "psychological", "secret", "murder"],
            max_runtime_min: None,
        },
        MoodRule {
            id: "mind-bending-scifi",
            title: "Mind-Bending Sci-Fi & Fantasy",
            subtitle: "High-concept worlds, future realities, and cosmic journeys",
            genres: &["sci-fi", "science fiction", "fantasy"],
            keywords: &["space", "future", "time", "alien", "ai", "planet", "multiverse"],
            max_runtime_min: None,
        },
        MoodRule {
            id: "acclaimed-crime-drama",
            title: "Acclaimed Crime & Prestige Drama",
            subtitle: "Critically praised character studies and gripping crime sagas",
            genres: &["crime", "drama", "biography", "history"],
            keywords: &["cartel", "heist", "mafia", "empire", "court", "family"],
            max_runtime_min: None,
        },
        MoodRule {
            id: "feel-good-comedies",
            title: "Feel-Good Weekend Comedies",
            subtitle: "Lighthearted laughs, adventure, and crowd-pleasers",
            genres: &["comedy", "family", "animation", "romance"],
            keywords: &["funny", "friendship", "wedding", "road trip", "laugh"],
            max_runtime_min: None,
        },
        MoodRule {
            id: "quick-watches",
            title: "Quick Watches Under 105 Min",
            subtitle: "Tight, punchy films you can finish tonight",
            genres: &[],
            keywords: &[],
            max_runtime_min: Some(105),
        },
    ];

    let mut shelves = Vec::new();
    for rule in RULES {
        let mut matched: Vec<MetaPreview> = deduped
            .iter()
            .filter(|item| {
                if let Some(max_min) = rule.max_runtime_min {
                    return item.media_type == "movie"
                        && parse_runtime_minutes(item.runtime.as_deref())
                            .map(|m| m <= max_min)
                            .unwrap_or(false);
                }
                let lower_genres: Vec<String> =
                    item.genres.iter().map(|g| g.to_ascii_lowercase()).collect();
                let genre_hit = rule
                    .genres
                    .iter()
                    .any(|g| lower_genres.iter().any(|ig| ig.contains(g)));
                if genre_hit {
                    return true;
                }
                let desc = item
                    .description
                    .as_deref()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                rule.keywords.iter().any(|kw| contains_word(&desc, kw))
            })
            .cloned()
            .collect();

        matched.sort_by(|a, b| {
            parse_rating(b.imdb_rating.as_deref())
                .partial_cmp(&parse_rating(a.imdb_rating.as_deref()))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        matched.truncate(18);
        if matched.len() >= 3 {
            shelves.push(MoodShelf {
                id: rule.id.to_string(),
                title: rule.title.to_string(),
                subtitle: rule.subtitle.to_string(),
                items: matched,
            });
        }
    }
    shelves
}

/// Picks a high-rated unwatched "Surprise Me" recommendation, rotating deterministically by `seed`.
pub fn pick_surprise_me(
    catalog_items: &[MetaPreview],
    watched_keys: &HashSet<String>,
    preferred_genres: &[String],
    seed: usize,
) -> Option<SurprisePick> {
    let pref_map: HashMap<String, usize> = preferred_genres
        .iter()
        .enumerate()
        .map(|(i, g)| (g.to_ascii_lowercase(), preferred_genres.len().saturating_sub(i)))
        .collect();

    let mut seen = HashSet::new();
    let mut candidates: Vec<(i32, MetaPreview)> = Vec::new();
    for item in catalog_items {
        let key = format!("{}:{}", item.media_type, item.id);
        if !seen.insert(key.clone()) {
            continue;
        }
        if watched_keys.contains(&key) || watched_keys.contains(&item.id) {
            continue;
        }
        let rating = parse_rating(item.imdb_rating.as_deref());
        let genre_bonus: i32 = item
            .genres
            .iter()
            .filter_map(|g| pref_map.get(&g.to_ascii_lowercase()))
            .map(|&w| (w as i32) * 15)
            .sum();
        let score = (rating * 100.0) as i32 + genre_bonus + if item.background.is_some() { 25 } else { 0 };
        candidates.push((score, item.clone()));
    }

    if candidates.is_empty() {
        return None;
    }

    candidates.sort_by_key(|b| std::cmp::Reverse(b.0));
    let pool_len = candidates.len().min(15);
    let (_, chosen) = candidates.remove(seed % pool_len);
    let reason = compute_reason_label(&chosen, None);
    Some(SurprisePick {
        reason_label: format!("Surprise Pick · {reason}"),
        item: chosen,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::PosterShape;

    fn sample_meta(id: &str, name: &str, rating: &str, genres: &[&str], runtime: Option<&str>) -> MetaPreview {
        MetaPreview {
            id: id.to_string(),
            media_type: "movie".to_string(),
            name: name.to_string(),
            poster: Some("https://img.test/p.jpg".to_string()),
            banner: None,
            background: Some("https://img.test/bg.jpg".to_string()),
            landscape_poster: None,
            logo: None,
            poster_shape: PosterShape::Poster,
            description: Some("A gripping psychological mystery".to_string()),
            release_info: Some("2025".to_string()),
            released: None,
            imdb_rating: Some(rating.to_string()),
            genres: genres.iter().map(|s| s.to_string()).collect(),
            runtime: runtime.map(|s| s.to_string()),
            status: None,
        }
    }

    #[test]
    fn builds_top_ten_and_mood_rows_and_excludes_watched_in_surprise() {
        let items = vec![
            sample_meta("tt1", "Alpha", "8.6", &["Thriller", "Mystery"], Some("95 min")),
            sample_meta("tt2", "Beta", "8.2", &["Thriller"], Some("100 min")),
            sample_meta("tt3", "Gamma", "7.9", &["Thriller", "Crime"], Some("88 min")),
            sample_meta("tt4", "Delta", "8.8", &["Sci-Fi"], Some("140 min")),
        ];

        let top = build_top_ten_picks(&items);
        assert_eq!(top.len(), 4);
        assert_eq!(top[0].rank, 1);
        assert_eq!(top[0].reason_label, "#1 in Movies");

        let moods = build_mood_rows(&items);
        assert!(moods.iter().any(|m| m.id == "tense-thrillers"));
        assert!(moods.iter().any(|m| m.id == "quick-watches"));

        let watched: HashSet<String> = ["movie:tt4".to_string()].into_iter().collect();
        let pick = pick_surprise_me(&items, &watched, &["Thriller".to_string()], 0)
            .expect("should pick unwatched item");
        assert_ne!(pick.item.id, "tt4");
    }
}
