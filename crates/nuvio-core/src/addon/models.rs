//! Serde models and parsers for Stremio addon protocol responses.
//!
//! All parsers tolerate unknown JSON fields and common addon schema variations.

use std::collections::{BTreeMap, HashSet};

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::addon::url::{canonical_subtitle_type, resolve_manifest_logo_url};
use crate::error::{CoreError, CoreResult};

pub const CATALOG_PAGE_SIZE: usize = 100;

fn trimmed_non_empty(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn string_list_from_value(value: Option<&Value>) -> Vec<String> {
    let Some(val) = value else {
        return Vec::new();
    };
    match val {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| trimmed_non_empty(Some(item)))
            .collect(),
        Value::String(csv) => csv
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_opt_u64_tolerant(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_i64().and_then(|v| u64::try_from(v).ok())),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_opt_i64_tolerant(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn parse_opt_i32_tolerant(value: Option<&Value>) -> Option<i32> {
    parse_opt_i64_tolerant(value).and_then(|v| i32::try_from(v).ok())
}

fn parse_opt_u32_tolerant(value: Option<&Value>) -> Option<u32> {
    parse_opt_u64_tolerant(value).and_then(|v| u32::try_from(v).ok())
}

fn parse_opt_f64_tolerant(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn deserialize_opt_u32_tolerant<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(parse_opt_u32_tolerant(val.as_ref()))
}

fn deserialize_opt_i32_tolerant<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(parse_opt_i32_tolerant(val.as_ref()))
}

fn deserialize_opt_u64_tolerant<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(parse_opt_u64_tolerant(val.as_ref()))
}

fn deserialize_opt_string_tolerant<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(trimmed_non_empty(val.as_ref()))
}

fn deserialize_string_null_default<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_bool_null_default<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Bool(b)) => b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        ),
        _ => false,
    })
}

fn deserialize_vec_null_default<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_map_null_default<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<BTreeMap<String, String>>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_struct_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

/// Addon capability hints declared in `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BehaviorHints {
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub configurable: bool,
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub configuration_required: bool,
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub adult: bool,
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub p2p: bool,
}

/// Catalog extra parameter declaration (`search`, `genre`, `skip`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogExtra {
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub name: String,
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub is_required: bool,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub options: Vec<String>,
    #[serde(deserialize_with = "deserialize_opt_u32_tolerant")]
    pub options_limit: Option<u32>,
}

/// Pre-computed home catalog descriptor sent to frontend views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeCatalogSummary {
    pub catalog_id: String,
    pub media_type: String,
    pub name: String,
    pub is_home_catalog: bool,
    pub supports_skip: bool,
}

/// Catalog entry advertised by an addon manifest.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestCatalog {
    #[serde(rename = "type", deserialize_with = "deserialize_string_null_default")]
    pub media_type: String,
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub id: String,
    #[serde(deserialize_with = "deserialize_opt_string_tolerant")]
    pub name: Option<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub extra: Vec<CatalogExtra>,
    #[serde(
        rename = "extraRequired",
        default,
        skip_serializing,
        deserialize_with = "deserialize_vec_null_default"
    )]
    pub extra_required: Vec<String>,
}

impl ManifestCatalog {
    /// Returns the display name, falling back to `id` when `name` is absent or blank.
    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.id)
    }

    /// Home screen only shows catalogs with no required extra arguments.
    pub fn is_home_catalog(&self) -> bool {
        let no_required_extra = self.extra.iter().all(|e| !e.is_required);
        let no_legacy_required = self
            .extra_required
            .iter()
            .all(|name| name.trim().is_empty());
        no_required_extra && no_legacy_required
    }

    /// Returns true if this catalog accepts the `skip` extra parameter.
    pub fn supports_skip(&self) -> bool {
        self.extra
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case("skip"))
    }

    /// Search catalogs declare a `search` extra and no other required extras.
    pub fn is_search_catalog(&self) -> bool {
        let has_search = self
            .extra
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case("search"))
            || self
                .extra_required
                .iter()
                .any(|name| name.trim().eq_ignore_ascii_case("search"));
        let other_required = self
            .extra
            .iter()
            .any(|e| !e.name.eq_ignore_ascii_case("search") && e.is_required)
            || self.extra_required.iter().any(|name| {
                let n = name.trim();
                !n.is_empty() && !n.eq_ignore_ascii_case("search")
            });
        has_search && !other_required
    }

    /// Discover catalogs do not require `search`, have no unknown required extras,
    /// and only allow required `genre` when `options` is non-empty.
    pub fn is_discover_catalog(&self) -> bool {
        for req_name in &self.extra_required {
            let trimmed = req_name.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("skip") {
                continue;
            }
            if trimmed.eq_ignore_ascii_case("search") {
                return false;
            }
            if trimmed.eq_ignore_ascii_case("genre") {
                let has_genre_opts = self
                    .extra
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case("genre") && !e.options.is_empty());
                if !has_genre_opts {
                    return false;
                }
                continue;
            }
            return false;
        }
        for extra in &self.extra {
            if !extra.is_required {
                continue;
            }
            if extra.name.eq_ignore_ascii_case("search") {
                return false;
            }
            if extra.name.eq_ignore_ascii_case("genre") {
                if extra.options.is_empty() {
                    return false;
                }
                continue;
            }
            if extra.name.eq_ignore_ascii_case("skip") {
                continue;
            }
            return false;
        }
        true
    }
}

/// Stremio manifest resource declaration (string shorthand or object with overrides).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestResource {
    pub name: String,
    pub types: Vec<String>,
    pub id_prefixes: Vec<String>,
}

impl<'de> Deserialize<'de> for ManifestResource {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        match value {
            Value::String(name) => Ok(Self {
                name: name.trim().to_string(),
                types: Vec::new(),
                id_prefixes: Vec::new(),
            }),
            Value::Object(map) => {
                let name = trimmed_non_empty(map.get("name")).unwrap_or_default();
                let types = string_list_from_value(map.get("types"));
                let id_prefixes = string_list_from_value(map.get("idPrefixes"));
                Ok(Self {
                    name,
                    types,
                    id_prefixes,
                })
            }
            _ => Ok(Self::default()),
        }
    }
}

/// Parsed Stremio addon manifest (`manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Manifest {
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub id: String,
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub name: String,
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub version: String,
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub description: String,
    #[serde(deserialize_with = "deserialize_opt_string_tolerant")]
    pub logo: Option<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub types: Vec<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub id_prefixes: Vec<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub resources: Vec<ManifestResource>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub catalogs: Vec<ManifestCatalog>,
    #[serde(deserialize_with = "deserialize_struct_null_default")]
    pub behavior_hints: BehaviorHints,
}

impl Manifest {
    /// Computes eligible home catalogs (`is_home_catalog()`) for UI rows.
    pub fn home_catalogs(&self) -> Vec<HomeCatalogSummary> {
        self.catalogs
            .iter()
            .filter(|cat| cat.is_home_catalog())
            .map(|cat| HomeCatalogSummary {
                catalog_id: cat.id.clone(),
                media_type: cat.media_type.clone(),
                name: cat.display_name().to_string(),
                is_home_catalog: true,
                supports_skip: cat.supports_skip(),
            })
            .collect()
    }
    /// Parses a manifest from raw JSON, validating required fields and normalizing
    /// logo URLs, catalog names, and blank resources/extras.
    pub fn from_json_value(value: &Value, manifest_url: Option<&str>) -> CoreResult<Self> {
        let mut parsed: Manifest = serde_json::from_value(value.clone())?;
        if parsed.id.trim().is_empty()
            || parsed.name.trim().is_empty()
            || parsed.version.trim().is_empty()
        {
            return Err(CoreError::Protocol(
                "manifest requires non-blank id, name, and version".into(),
            ));
        }
        parsed.id = parsed.id.trim().to_string();
        parsed.name = parsed.name.trim().to_string();
        parsed.version = parsed.version.trim().to_string();

        if let Some(url) = manifest_url {
            parsed.logo = resolve_manifest_logo_url(url, parsed.logo.as_deref());
        }

        parsed.resources.retain(|r| !r.name.trim().is_empty());
        parsed.catalogs.retain(|c| {
            !c.media_type.trim().is_empty() && !c.id.trim().is_empty()
        });
        for catalog in &mut parsed.catalogs {
            catalog.extra.retain(|e| !e.name.trim().is_empty());
            if catalog
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
            {
                catalog.name = Some(catalog.id.clone());
            }
        }

        Ok(parsed)
    }

    /// Checks whether this manifest supports `resource` for `(media_type, id)`,
    /// honoring resource-level `types` / `idPrefixes` overrides with top-level fallbacks.
    pub fn supports_resource(&self, resource: &str, media_type: &str, id: &str) -> bool {
        let want_resource = resource.trim().to_lowercase();
        let is_subtitles = want_resource == "subtitles" || want_resource == "subtitle";
        let normalized_type = if is_subtitles {
            canonical_subtitle_type(media_type)
        } else {
            media_type.trim().to_lowercase()
        };

        self.resources.iter().any(|res| {
            let res_name = res.name.trim().to_lowercase();
            let name_matches = if is_subtitles {
                res_name == "subtitles" || res_name == "subtitle"
            } else {
                res_name == want_resource
            };
            if !name_matches {
                return false;
            }

            let effective_types = if res.types.is_empty() {
                &self.types
            } else {
                &res.types
            };
            let type_matches = if is_subtitles && effective_types.is_empty() {
                true
            } else {
                effective_types
                    .iter()
                    .any(|t| t.trim().eq_ignore_ascii_case(&normalized_type))
            };
            if !type_matches {
                return false;
            }

            let effective_prefixes = if res.id_prefixes.is_empty() {
                &self.id_prefixes
            } else {
                &res.id_prefixes
            };
            effective_prefixes.is_empty()
                || effective_prefixes.iter().any(|p| id.starts_with(p.as_str()))
        })
    }

    /// Returns true if the manifest declares Nuvio's `"player"` or `"library"` tracking resources.
    pub fn is_tracking_addon(&self) -> bool {
        self.resources.iter().any(|r| {
            r.name.eq_ignore_ascii_case("player") || r.name.eq_ignore_ascii_case("library")
        })
    }
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

/// Poster presentation aspect hint for catalog cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PosterShape {
    #[default]
    Poster,
    Square,
    Landscape,
}

impl PosterShape {
    fn from_raw(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_lowercase).as_deref() {
            Some("square") => Self::Square,
            Some("landscape") => Self::Landscape,
            _ => Self::Poster,
        }
    }
}

/// Catalog summary card item (`metas[]`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MetaPreview {
    pub id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub banner: Option<String>,
    pub background: Option<String>,
    pub landscape_poster: Option<String>,
    pub logo: Option<String>,
    pub poster_shape: PosterShape,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub released: Option<String>,
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub runtime: Option<String>,
    pub status: Option<String>,
}

/// Parsed Stremio catalog response with deduplicated items and pagination metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub metas: Vec<MetaPreview>,
    pub raw_item_count: usize,
    pub next_skip: Option<usize>,
}

impl CatalogResponse {
    /// Parses a catalog JSON payload, preserving `raw_item_count` before `type:id` deduplication.
    pub fn from_json_value(
        value: &Value,
        skip: Option<usize>,
        supports_skip: bool,
    ) -> CoreResult<Self> {
        let Some(raw_metas) = value.get("metas").and_then(Value::as_array) else {
            return Ok(Self::default());
        };

        let raw_item_count = raw_metas.len();
        let mut seen = HashSet::with_capacity(raw_item_count);
        let mut metas = Vec::with_capacity(raw_item_count);

        for item in raw_metas {
            let Some(id) = trimmed_non_empty(item.get("id")) else {
                continue;
            };
            let Some(media_type) = trimmed_non_empty(item.get("type")) else {
                continue;
            };
            let Some(name) = trimmed_non_empty(item.get("name")) else {
                continue;
            };

            let dedup_key = format!("{media_type}:{id}");
            if !seen.insert(dedup_key) {
                continue;
            }

            let background = trimmed_non_empty(item.get("background"));
            let landscape_poster = trimmed_non_empty(item.get("landscapePoster"));
            let banner = trimmed_non_empty(item.get("banner"))
                .or_else(|| background.clone())
                .or_else(|| landscape_poster.clone());

            metas.push(MetaPreview {
                id,
                media_type,
                name,
                poster: trimmed_non_empty(item.get("poster")),
                banner,
                background,
                landscape_poster,
                logo: trimmed_non_empty(item.get("logo")),
                poster_shape: PosterShape::from_raw(
                    trimmed_non_empty(item.get("posterShape")).as_deref(),
                ),
                description: trimmed_non_empty(item.get("description")),
                release_info: trimmed_non_empty(item.get("releaseInfo")),
                released: trimmed_non_empty(item.get("released")),
                imdb_rating: trimmed_non_empty(item.get("imdbRating")),
                genres: string_list_from_value(item.get("genres")),
                runtime: trimmed_non_empty(item.get("runtime")),
                status: trimmed_non_empty(item.get("status")),
            });
        }

        let next_skip = if raw_item_count > 0 && (supports_skip || raw_item_count >= CATALOG_PAGE_SIZE) {
            Some(skip.unwrap_or(0) + raw_item_count)
        } else {
            None
        };

        Ok(Self {
            metas,
            raw_item_count,
            next_skip,
        })
    }
}

// ---------------------------------------------------------------------------
// Stream
// ---------------------------------------------------------------------------

/// Custom HTTP request/response headers attached via `behaviorHints.proxyHeaders`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyHeaders {
    #[serde(deserialize_with = "deserialize_map_null_default")]
    pub request: BTreeMap<String, String>,
    #[serde(deserialize_with = "deserialize_map_null_default")]
    pub response: BTreeMap<String, String>,
}

/// Playback behavior hints carried on a Stremio stream item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StreamBehaviorHints {
    pub binge_group: Option<String>,
    #[serde(deserialize_with = "deserialize_bool_null_default")]
    pub not_web_ready: bool,
    pub video_hash: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_u64_tolerant")]
    pub video_size: Option<u64>,
    pub filename: Option<String>,
    pub proxy_headers: Option<ProxyHeaders>,
}

/// Client-side debrid resolution payload attached to addon streams.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClientResolve {
    #[serde(rename = "type")]
    pub resolve_type: Option<String>,
    pub info_hash: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_u32_tolerant")]
    pub file_idx: Option<u32>,
    pub magnet_uri: Option<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub sources: Vec<String>,
    pub torrent_name: Option<String>,
    pub filename: Option<String>,
    pub media_type: Option<String>,
    pub media_id: Option<String>,
    pub media_only_id: Option<String>,
    pub title: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_i32_tolerant")]
    pub season: Option<i32>,
    #[serde(deserialize_with = "deserialize_opt_i32_tolerant")]
    pub episode: Option<i32>,
    pub service: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_i32_tolerant")]
    pub service_index: Option<i32>,
    pub service_extension: Option<String>,
    pub is_cached: Option<bool>,
    pub stream: Option<Value>,
}

/// Playable stream descriptor returned by stream addons or embedded in `meta.videos[].streams`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StreamItem {
    pub name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub info_hash: Option<String>,
    #[serde(deserialize_with = "deserialize_opt_u32_tolerant")]
    pub file_idx: Option<u32>,
    pub external_url: Option<String>,
    pub yt_id: Option<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub sources: Vec<String>,
    #[serde(rename = "type")]
    pub stream_type: Option<String>,
    pub nzb_url: Option<String>,
    #[serde(deserialize_with = "deserialize_vec_null_default")]
    pub servers: Vec<String>,
    pub file_must_include: Option<String>,
    pub behavior_hints: Option<StreamBehaviorHints>,
    pub client_resolve: Option<ClientResolve>,
}

impl StreamItem {
    /// Returns true if the stream contains at least one resolvable source target.
    pub fn is_viable(&self) -> bool {
        self.url.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.info_hash.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.external_url.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.yt_id.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.nzb_url.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.client_resolve.is_some()
    }

    fn normalize(mut self) -> Option<Self> {
        self.url = self.url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.info_hash = self.info_hash.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.external_url = self.external_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.yt_id = self.yt_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.nzb_url = self.nzb_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.stream_type = self
            .stream_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        if self.description.as_deref().map(str::trim).filter(|s| !s.is_empty()).is_none() {
            self.description = self.title.clone();
        }

        if let Some(ref mut hints) = self.behavior_hints {
            if let Some(ref proxy) = hints.proxy_headers {
                if proxy.request.is_empty() && proxy.response.is_empty() {
                    hints.proxy_headers = None;
                } else {
                    hints.not_web_ready = true;
                }
            }
        }

        if self.is_viable() {
            Some(self)
        } else {
            None
        }
    }
}

/// Parsed Stremio stream response (`{ streams: [...] }`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StreamResponse {
    pub streams: Vec<StreamItem>,
}

impl StreamResponse {
    /// Parses a stream response JSON payload, keeping only viable stream items.
    pub fn from_json_value(value: &Value) -> CoreResult<Self> {
        let Some(raw_streams) = value.get("streams").and_then(Value::as_array) else {
            return Ok(Self::default());
        };
        let mut streams = Vec::with_capacity(raw_streams.len());
        for raw in raw_streams {
            if let Ok(item) = serde_json::from_value::<StreamItem>(raw.clone()) {
                if let Some(normalized) = item.normalize() {
                    streams.push(normalized);
                }
            }
        }
        Ok(Self { streams })
    }
}

// ---------------------------------------------------------------------------
// Meta
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MetaBehaviorHints {
    pub has_scheduled_videos: bool,
    pub default_video_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MetaLink {
    pub name: String,
    pub category: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MetaCastMember {
    pub name: String,
    pub role: Option<String>,
    pub photo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MetaTrailer {
    pub id: String,
    pub key: String,
    pub name: String,
    pub site: String,
    pub size: Option<u32>,
    #[serde(rename = "type")]
    pub trailer_type: String,
    pub official: bool,
    pub published_at: Option<String>,
    pub season_number: Option<i32>,
}

/// Episode or video item inside `meta.videos[]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub released: Option<String>,
    pub available: bool,
    pub thumbnail: Option<String>,
    pub season_poster: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub overview: Option<String>,
    pub runtime_minutes: Option<u32>,
    pub rating: Option<f64>,
    pub imdb_id: Option<String>,
    pub imdb_season: Option<i32>,
    pub imdb_episode: Option<i32>,
    pub streams: Vec<StreamItem>,
}

/// Detailed metadata object for a movie or series.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MetaDetail {
    pub id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub imdb_id: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub last_air_date: Option<String>,
    pub status: Option<String>,
    pub imdb_rating: Option<String>,
    pub runtime: Option<String>,
    pub genres: Vec<String>,
    pub country: Option<String>,
    pub awards: Option<String>,
    pub language: Option<String>,
    pub website: Option<String>,
    pub age_rating: Option<String>,
    pub behavior_hints: MetaBehaviorHints,
    pub links: Vec<MetaLink>,
    pub director: Vec<String>,
    pub writer: Vec<String>,
    pub cast: Vec<MetaCastMember>,
    pub season_posters: BTreeMap<i32, String>,
    pub trailers: Vec<MetaTrailer>,
    pub videos: Vec<VideoItem>,
}

/// Wrapper returned by `fetch_meta`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MetaResponse {
    pub meta: MetaDetail,
}

impl MetaResponse {
    /// Extracts the `meta` object from `root.meta`, `root.data.meta`, `root.data`, or `root`.
    pub fn from_json_value(value: &Value) -> CoreResult<Self> {
        let meta_obj = extract_meta_object(value).ok_or_else(|| {
            CoreError::Protocol("meta response missing required id, type, or name".into())
        })?;

        let id = trimmed_non_empty(meta_obj.get("id"))
            .ok_or_else(|| CoreError::Protocol("meta missing id".into()))?;
        let media_type = trimmed_non_empty(meta_obj.get("type"))
            .ok_or_else(|| CoreError::Protocol("meta missing type".into()))?;
        let name = trimmed_non_empty(meta_obj.get("name"))
            .ok_or_else(|| CoreError::Protocol("meta missing name".into()))?;

        let app_extras = meta_obj.get("app_extras");
        let background = trimmed_non_empty(meta_obj.get("background"))
            .or_else(|| trimmed_non_empty(meta_obj.get("landscapePoster")));
        let age_rating = trimmed_non_empty(meta_obj.get("ageRating"))
            .or_else(|| app_extras.and_then(|e| trimmed_non_empty(e.get("certificationLocal"))))
            .or_else(|| app_extras.and_then(|e| trimmed_non_empty(e.get("certification"))));

        let behavior_hints = meta_obj
            .get("behaviorHints")
            .and_then(|v| serde_json::from_value::<MetaBehaviorHints>(v.clone()).ok())
            .unwrap_or_default();

        let links = parse_meta_links(meta_obj.get("links"));
        let director = merge_people_names(
            meta_obj.get("director"),
            app_extras.and_then(|e| e.get("directors")),
            &links,
            &["director", "directors"],
        );
        let writer = merge_people_names(
            meta_obj.get("writer"),
            app_extras.and_then(|e| e.get("writers")),
            &links,
            &["writer", "writers", "screenplay"],
        );
        let cast = parse_cast_members(meta_obj.get("cast"), app_extras, &links);
        let trailers = parse_all_trailers(meta_obj.get("trailers"), meta_obj.get("trailerStreams"));
        let videos = parse_videos(meta_obj.get("videos"));
        let season_posters = parse_season_posters(app_extras, &videos);

        Ok(Self {
            meta: MetaDetail {
                id,
                media_type,
                name,
                imdb_id: trimmed_non_empty(meta_obj.get("imdb_id"))
                    .or_else(|| trimmed_non_empty(meta_obj.get("imdbId"))),
                poster: trimmed_non_empty(meta_obj.get("poster")),
                background,
                logo: trimmed_non_empty(meta_obj.get("logo")),
                description: trimmed_non_empty(meta_obj.get("description")),
                release_info: trimmed_non_empty(meta_obj.get("releaseInfo")),
                last_air_date: trimmed_non_empty(meta_obj.get("lastAirDate")),
                status: trimmed_non_empty(meta_obj.get("status")),
                imdb_rating: trimmed_non_empty(meta_obj.get("imdbRating")),
                runtime: trimmed_non_empty(meta_obj.get("runtime")),
                genres: string_list_from_value(meta_obj.get("genres")),
                country: trimmed_non_empty(meta_obj.get("country")),
                awards: trimmed_non_empty(meta_obj.get("awards")),
                language: trimmed_non_empty(meta_obj.get("language")),
                website: trimmed_non_empty(meta_obj.get("website")),
                age_rating,
                behavior_hints,
                links,
                director,
                writer,
                cast,
                season_posters,
                trailers,
                videos,
            },
        })
    }
}

fn has_meta_identity(value: &Value) -> bool {
    trimmed_non_empty(value.get("id")).is_some()
        && trimmed_non_empty(value.get("type")).is_some()
        && trimmed_non_empty(value.get("name")).is_some()
}

fn extract_meta_object(root: &Value) -> Option<&Value> {
    if let Some(meta) = root.get("meta").filter(|v| v.is_object() && has_meta_identity(v)) {
        return Some(meta);
    }
    if let Some(data) = root.get("data") {
        if let Some(meta) = data.get("meta").filter(|v| v.is_object() && has_meta_identity(v)) {
            return Some(meta);
        }
        if data.is_object() && has_meta_identity(data) {
            return Some(data);
        }
    }
    if root.is_object() && has_meta_identity(root) {
        return Some(root);
    }
    None
}

fn parse_meta_links(value: Option<&Value>) -> Vec<MetaLink> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = trimmed_non_empty(item.get("name"))?;
            let category = trimmed_non_empty(item.get("category"))?;
            let url = trimmed_non_empty(item.get("url"))?;
            Some(MetaLink {
                name,
                category,
                url,
            })
        })
        .collect()
}

fn names_from_extras(value: Option<&Value>) -> Vec<String> {
    let Some(val) = value else {
        return Vec::new();
    };
    match val {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| {
                trimmed_non_empty(Some(item))
                    .or_else(|| trimmed_non_empty(item.get("name")))
            })
            .collect(),
        _ => string_list_from_value(Some(val)),
    }
}

fn merge_people_names(
    primary: Option<&Value>,
    extras: Option<&Value>,
    links: &[MetaLink],
    link_categories: &[&str],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut push_name = |name: String| {
        let key = name.to_lowercase();
        if seen.insert(key) {
            result.push(name);
        }
    };

    for name in string_list_from_value(primary) {
        push_name(name);
    }
    for name in names_from_extras(extras) {
        push_name(name);
    }
    for link in links {
        if link_categories
            .iter()
            .any(|cat| link.category.eq_ignore_ascii_case(cat))
        {
            push_name(link.name.clone());
        }
    }
    result
}

fn parse_cast_members(
    primary: Option<&Value>,
    app_extras: Option<&Value>,
    links: &[MetaLink],
) -> Vec<MetaCastMember> {
    let mut index_by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut cast: Vec<MetaCastMember> = Vec::new();

    let mut upsert = |name: String, role: Option<String>, photo: Option<String>| {
        let key = name.to_lowercase();
        if let Some(&idx) = index_by_name.get(&key) {
            if cast[idx].role.is_none() {
                cast[idx].role = role;
            }
            if cast[idx].photo.is_none() {
                cast[idx].photo = photo;
            }
        } else {
            index_by_name.insert(key, cast.len());
            cast.push(MetaCastMember { name, role, photo });
        }
    };

    if let Some(Value::Array(items)) = app_extras.and_then(|e| e.get("cast")) {
        for item in items {
            if let Some(name) = trimmed_non_empty(item.get("name"))
                .or_else(|| trimmed_non_empty(Some(item)))
            {
                let role = trimmed_non_empty(item.get("character"))
                    .or_else(|| trimmed_non_empty(item.get("role")));
                let photo = trimmed_non_empty(item.get("photo"));
                upsert(name, role, photo);
            }
        }
    }
    for name in string_list_from_value(primary) {
        upsert(name, None, None);
    }
    for link in links {
        if matches!(
            link.category.to_lowercase().as_str(),
            "cast" | "actor" | "actors"
        ) {
            upsert(link.name.clone(), None, None);
        }
    }

    cast
}

fn parse_trailers(value: Option<&Value>) -> Vec<MetaTrailer> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let key = trimmed_non_empty(item.get("key"))
                .or_else(|| trimmed_non_empty(item.get("source")))
                .or_else(|| trimmed_non_empty(item.get("ytId")))
                .or_else(|| trimmed_non_empty(item.get("ytid")))
                .or_else(|| trimmed_non_empty(item.get("url")))?;
            let id = trimmed_non_empty(item.get("id")).unwrap_or_else(|| key.clone());
            let name = trimmed_non_empty(item.get("name"))
                .or_else(|| trimmed_non_empty(item.get("displayName")))
                .or_else(|| trimmed_non_empty(item.get("title")))
                .unwrap_or_else(|| "Trailer".to_string());
            let site = trimmed_non_empty(item.get("site")).unwrap_or_else(|| "YouTube".to_string());
            let trailer_type =
                trimmed_non_empty(item.get("type")).unwrap_or_else(|| "Trailer".to_string());
            Some(MetaTrailer {
                id,
                key,
                name,
                site,
                size: parse_opt_u32_tolerant(item.get("size")),
                trailer_type,
                official: item
                    .get("official")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                published_at: trimmed_non_empty(item.get("published_at"))
                    .or_else(|| trimmed_non_empty(item.get("publishedAt"))),
                season_number: parse_opt_i32_tolerant(item.get("seasonNumber"))
                    .or_else(|| parse_opt_i32_tolerant(item.get("season_number"))),
            })
        })
        .collect()
}

fn parse_all_trailers(
    trailers: Option<&Value>,
    trailer_streams: Option<&Value>,
) -> Vec<MetaTrailer> {
    let mut merged = Vec::new();
    let mut seen_keys = HashSet::new();
    for t in parse_trailers(trailers).into_iter().chain(parse_trailers(trailer_streams)) {
        let dedup_key = t.key.trim().to_ascii_lowercase();
        if !dedup_key.is_empty() && seen_keys.insert(dedup_key) {
            merged.push(t);
        }
    }
    merged
}

fn parse_runtime_minutes(value: Option<&Value>) -> Option<u32> {
    if let Some(n) = parse_opt_u32_tolerant(value) {
        return Some(n);
    }
    let text = trimmed_non_empty(value)?;
    let lower = text.to_lowercase();
    if let Some((h, m)) = lower.split_once(':') {
        if let (Ok(hours), Ok(mins)) = (h.trim().parse::<u32>(), m.trim().parse::<u32>()) {
            return Some(hours * 60 + mins);
        }
    }
    let mut total = 0u32;
    let mut matched = false;
    for token in lower.split_whitespace() {
        if let Some(h) = token.strip_suffix('h') {
            if let Ok(val) = h.parse::<u32>() {
                total += val * 60;
                matched = true;
            }
        } else if let Some(m) = token.strip_suffix("min").or_else(|| token.strip_suffix('m')) {
            if let Ok(val) = m.parse::<u32>() {
                total += val;
                matched = true;
            }
        }
    }
    if matched {
        Some(total)
    } else {
        lower
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .ok()
    }
}

fn parse_imdb_id_string(value: Option<&Value>) -> Option<String> {
    let s = value.and_then(Value::as_str).map(str::trim)?;
    if s.starts_with("tt") && s.len() > 2 && s[2..].chars().all(|c| c.is_ascii_digit()) {
        Some(s.to_string())
    } else {
        None
    }
}

fn parse_videos(value: Option<&Value>) -> Vec<VideoItem> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = trimmed_non_empty(item.get("id"))?;
            let title = trimmed_non_empty(item.get("title"))
                .or_else(|| trimmed_non_empty(item.get("name")))?;
            let streams = item
                .get("streams")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| serde_json::from_value::<StreamItem>(s.clone()).ok())
                        .filter_map(StreamItem::normalize)
                        .collect()
                })
                .unwrap_or_default();

            Some(VideoItem {
                id,
                title,
                released: trimmed_non_empty(item.get("released")),
                available: item
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                thumbnail: trimmed_non_empty(item.get("thumbnail")),
                season_poster: trimmed_non_empty(item.get("seasonPoster"))
                    .or_else(|| trimmed_non_empty(item.get("season_poster_path"))),
                season: parse_opt_i32_tolerant(item.get("season")),
                episode: parse_opt_i32_tolerant(item.get("episode")),
                overview: trimmed_non_empty(item.get("overview"))
                    .or_else(|| trimmed_non_empty(item.get("description"))),
                runtime_minutes: parse_runtime_minutes(item.get("runtime")),
                rating: parse_opt_f64_tolerant(item.get("rating")).filter(|&r| r > 0.0),
                imdb_id: parse_imdb_id_string(item.get("imdb_id")),
                imdb_season: parse_opt_i32_tolerant(item.get("imdbSeason")).filter(|&v| v >= 0),
                imdb_episode: parse_opt_i32_tolerant(item.get("imdbEpisode")).filter(|&v| v >= 0),
                streams,
            })
        })
        .collect()
}

fn parse_season_posters(app_extras: Option<&Value>, videos: &[VideoItem]) -> BTreeMap<i32, String> {
    let mut map = BTreeMap::new();
    let Some(raw) = app_extras.and_then(|e| {
        e.get("seasonPosters")
            .or_else(|| e.get("seasonPosterByNumber"))
    }) else {
        return map;
    };

    match raw {
        Value::Object(obj) => {
            for (k, v) in obj {
                if let (Ok(season), Some(url)) = (k.trim().parse::<i32>(), trimmed_non_empty(Some(v))) {
                    map.insert(season, url);
                }
            }
        }
        Value::Array(arr) => {
            let mut seasons: Vec<i32> = videos.iter().filter_map(|v| v.season).collect();
            seasons.sort_unstable();
            seasons.dedup();
            for (season, url_val) in seasons.into_iter().zip(arr.iter()) {
                if let Some(url) = trimmed_non_empty(Some(url_val)) {
                    map.insert(season, url);
                }
            }
        }
        _ => {}
    }

    map
}

// ---------------------------------------------------------------------------
// Subtitles
// ---------------------------------------------------------------------------

/// External subtitle entry returned by Stremio subtitle addons.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleItem {
    pub id: String,
    pub url: String,
    pub lang: String,
    pub label: Option<String>,
}

/// Parsed Stremio subtitles response (`{ subtitles: [...] }`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SubtitleResponse {
    pub subtitles: Vec<SubtitleItem>,
}

impl SubtitleResponse {
    /// Parses a subtitles JSON payload, skipping items without a valid URL and
    /// applying Nuvio's language/id fallbacks.
    pub fn from_json_value(value: &Value, addon_id: Option<&str>) -> CoreResult<Self> {
        let Some(raw_subs) = value.get("subtitles").and_then(Value::as_array) else {
            return Ok(Self::default());
        };
        let prefix = addon_id.unwrap_or("sub");
        let mut subtitles = Vec::with_capacity(raw_subs.len());

        for (index, item) in raw_subs.iter().enumerate() {
            let Some(url) = trimmed_non_empty(item.get("url")) else {
                continue;
            };
            let label = trimmed_non_empty(item.get("label"));
            let lang = trimmed_non_empty(item.get("lang"))
                .or_else(|| trimmed_non_empty(item.get("language")))
                .or_else(|| trimmed_non_empty(item.get("languageCode")))
                .or_else(|| trimmed_non_empty(item.get("locale")))
                .or_else(|| label.clone())
                .unwrap_or_else(|| "unknown".to_string())
                .to_lowercase();
            let id = trimmed_non_empty(item.get("id"))
                .unwrap_or_else(|| format!("{prefix}_{index}"));

            subtitles.push(SubtitleItem {
                id,
                url,
                lang,
                label,
            });
        }

        Ok(Self { subtitles })
    }
}
