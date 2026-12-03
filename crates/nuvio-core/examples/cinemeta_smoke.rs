//! Live smoke test fetching Cinemeta manifest, 1 catalog page, and 1 meta detail.

use nuvio_core::AddonClient;

const CINEMETA_MANIFEST_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = AddonClient::new();

    println!("Fetching manifest: {CINEMETA_MANIFEST_URL}");
    let manifest = client.fetch_manifest(CINEMETA_MANIFEST_URL, false).await?;
    println!(
        "Manifest: {} ({}) v{} | catalogs={} | resources={}",
        manifest.name,
        manifest.id,
        manifest.version,
        manifest.catalogs.len(),
        manifest.resources.len()
    );

    let first_catalog = manifest
        .catalogs
        .iter()
        .find(|c| c.is_home_catalog())
        .or_else(|| manifest.catalogs.first())
        .ok_or("Cinemeta manifest returned no catalogs")?;

    let supports_skip = first_catalog
        .extra
        .iter()
        .any(|e| e.name.eq_ignore_ascii_case("skip"));

    let catalog = client
        .fetch_catalog(
            CINEMETA_MANIFEST_URL,
            &first_catalog.media_type,
            &first_catalog.id,
            None,
            None,
            None,
            supports_skip,
            false,
        )
        .await?;

    println!(
        "Catalog [{}:{}] '{}': raw_count={} dedup_count={} next_skip={:?}",
        first_catalog.media_type,
        first_catalog.id,
        first_catalog.display_name(),
        catalog.raw_item_count,
        catalog.metas.len(),
        catalog.next_skip
    );

    let first_item = catalog
        .metas
        .first()
        .ok_or("Catalog page returned zero items")?;

    let meta_res = client
        .fetch_meta(
            CINEMETA_MANIFEST_URL,
            &first_item.media_type,
            &first_item.id,
            false,
        )
        .await?;
    let meta = meta_res.meta;
    println!(
        "Meta [{}:{}] '{}': release={:?} rating={:?} genres={:?} videos={}",
        meta.media_type,
        meta.id,
        meta.name,
        meta.release_info,
        meta.imdb_rating,
        meta.genres,
        meta.videos.len()
    );

    Ok(())
}
