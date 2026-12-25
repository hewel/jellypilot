use jellypilot_media_server::{VideoLibraryItem, VideoLibraryKind};

#[must_use]
pub fn hero_headline(item: &VideoLibraryItem) -> String {
    if is_episode_item(item) {
        item.series_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| item.name.clone())
    } else {
        item.name.clone()
    }
}

#[must_use]
pub fn card_title(item: &VideoLibraryItem) -> &str {
    if is_episode_item(item) {
        item.series_name.as_deref().unwrap_or(&item.name)
    } else {
        &item.name
    }
}

/// Wide logos fit `ref_height` as-is (their width follows the aspect); logos
/// with a narrower aspect are boosted toward a shared visual-area target.
const WIDE_ASPECT: f32 = 1.6;
const AREA_FACTOR: f32 = 2.0;
const MAX_HEIGHT_FACTOR: f32 = 1.5;

/// Display size for a Title Logo of intrinsic `width` x `height` pixels.
/// Wide logos fit `ref_height` unchanged; narrower logos are scaled up toward
/// an area of `AREA_FACTOR` x `ref_height`^2 so small marks keep visual weight
/// next to wide ones, with height capped at `MAX_HEIGHT_FACTOR` x ref.
/// A zero dimension means "unknown" and yields `(0.0, ref_height)` so callers
/// can fall back to height-only fitting.
#[must_use]
pub fn logo_display_size(width: u32, height: u32, ref_height: f32) -> (f32, f32) {
    if width == 0 || height == 0 {
        return (0.0, ref_height);
    }
    let aspect = width as f32 / height as f32;
    if aspect >= WIDE_ASPECT {
        return (ref_height * aspect, ref_height);
    }
    let boost = (AREA_FACTOR / aspect).sqrt().min(MAX_HEIGHT_FACTOR);
    (ref_height * boost * aspect, ref_height * boost)
}

/// Stable episode code for cards; missing ordinary episode indexes yield no code.
#[must_use]
pub fn episode_card_code(item: &VideoLibraryItem) -> Option<String> {
    if !is_episode_item(item) {
        return None;
    }
    match (item.season_number, item.episode_number) {
        (Some(0), _) => Some("SP".to_owned()),
        (Some(season), Some(episode)) => Some(match item.index_number_end {
            Some(end) => format!("S{season}:E{episode}-{end}"),
            None => format!("S{season}:E{episode}"),
        }),
        _ => None,
    }
}

/// Stable compact episode identity for hero metadata.
#[must_use]
pub fn episode_hero_code(item: &VideoLibraryItem) -> Option<String> {
    if !is_episode_item(item) {
        return None;
    }
    Some(format!(
        "S{} E{}",
        item.season_number?, item.episode_number?
    ))
}

#[must_use]
pub fn library_kind(collection_type: &str) -> VideoLibraryKind {
    if collection_type.eq_ignore_ascii_case("tvshows") || collection_type.eq_ignore_ascii_case("tv")
    {
        VideoLibraryKind::TvShows
    } else if collection_type.eq_ignore_ascii_case("boxsets") {
        VideoLibraryKind::BoxSets
    } else if collection_type.eq_ignore_ascii_case("mixed")
        || collection_type.eq_ignore_ascii_case("unknown")
        || collection_type.trim().is_empty()
    {
        VideoLibraryKind::Mixed
    } else {
        VideoLibraryKind::Movies
    }
}

#[must_use]
pub fn is_episode_item(item: &VideoLibraryItem) -> bool {
    item.item_type.eq_ignore_ascii_case("Episode")
}

#[cfg(test)]
pub(crate) fn test_video_item(id: &str, name: &str, item_type: &str) -> VideoLibraryItem {
    VideoLibraryItem {
        community_rating: None,
        episode_count: None,
        last_played_date: None,
        premiere_date: None,
        id: id.to_owned(),
        name: name.to_owned(),
        item_type: item_type.to_owned(),
        production_year: None,
        runtime_seconds: None,
        played: false,
        favorite: false,
        artwork_image_id: None,
        backdrop_image_id: None,
        logo_image_id: None,
        series_poster_image_id: None,
        season_number: None,
        episode_thumb_image_id: None,
        series_thumb_image_id: None,
        series_backdrop_image_id: None,
        episode_number: None,
        series_id: None,
        series_name: None,
        resume_position_seconds: None,
        played_percentage: None,
        overview: None,
        index_number_end: None,
        season_poster_image_id: None,
        end_year: None,
        series_continuing: false,
        unplayed_item_count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_display_size_scales_narrow_logos_monotonically_within_bounds() {
        assert_eq!(logo_display_size(0, 100, 96.0), (0.0, 96.0));
        assert_eq!(logo_display_size(100, 0, 96.0), (0.0, 96.0));
        assert_eq!(logo_display_size(600, 150, 96.0), (384.0, 96.0));

        let (sq_w, sq_h) = logo_display_size(100, 100, 96.0);
        let (nar_w, nar_h) = logo_display_size(90, 100, 96.0);
        let (tall_w, tall_h) = logo_display_size(33, 100, 96.0);

        assert!(sq_h > 96.0 && nar_h > sq_h && nar_h < 144.0);
        assert_eq!(tall_h, 144.0);
        for (w, h, ratio) in [
            (sq_w, sq_h, 1.0_f32),
            (nar_w, nar_h, 0.9),
            (tall_w, tall_h, 0.33),
        ] {
            assert!((w / h - ratio).abs() < 1e-4);
        }
    }

    #[test]
    fn card_title_and_episode_codes_resolve_series_fallbacks_and_bounds() {
        #[allow(clippy::too_many_arguments)]
        fn check(
            kind: &str,
            name: &str,
            series: Option<&str>,
            season: Option<i32>,
            ep: Option<i32>,
            end: Option<u32>,
            title: &str,
            card: Option<&str>,
            hero: Option<&str>,
        ) {
            let mut item = test_video_item("item-1", name, kind);
            item.series_name = series.map(ToOwned::to_owned);
            item.season_number = season;
            item.episode_number = ep;
            item.index_number_end = end;
            assert_eq!(card_title(&item), title);
            assert_eq!(episode_card_code(&item).as_deref(), card);
            assert_eq!(episode_hero_code(&item).as_deref(), hero);
        }

        check(
            "Episode",
            "Pilot",
            Some("Series"),
            Some(1),
            Some(2),
            None,
            "Series",
            Some("S1:E2"),
            Some("S1 E2"),
        );
        check(
            "Episode",
            "Pilot",
            None,
            Some(0),
            None,
            None,
            "Pilot",
            Some("SP"),
            None,
        );
        check(
            "Episode",
            "Part",
            Some("Series"),
            Some(6),
            Some(1),
            Some(2),
            "Series",
            Some("S6:E1-2"),
            Some("S6 E1"),
        );
        check(
            "Episode",
            "NoS",
            None,
            None,
            Some(2),
            None,
            "NoS",
            None,
            None,
        );
        check(
            "Episode",
            "NoE",
            None,
            Some(1),
            None,
            None,
            "NoE",
            None,
            None,
        );
        check(
            "Episode", "None", None, None, None, None, "None", None, None,
        );
        check(
            "Movie",
            "Movie",
            Some("Unrelated"),
            Some(1),
            Some(1),
            None,
            "Movie",
            None,
            None,
        );
    }

    #[test]
    fn library_kind_maps_boxsets_and_other_collection_types() {
        assert_eq!(library_kind("boxsets"), VideoLibraryKind::BoxSets);
        assert_eq!(library_kind("BoxSets"), VideoLibraryKind::BoxSets);
        assert_eq!(library_kind("movies"), VideoLibraryKind::Movies);
        assert_eq!(library_kind("tvshows"), VideoLibraryKind::TvShows);
        assert_eq!(library_kind("mixed"), VideoLibraryKind::Mixed);
    }
}
