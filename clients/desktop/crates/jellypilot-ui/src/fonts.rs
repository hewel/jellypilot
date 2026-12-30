//! Bundled typefaces used by the JellyPilot iced frontend.

use std::{borrow::Cow, io, sync::LazyLock};

use iced::{
    advanced::graphics::text::{self, cosmic_text},
    font::Weight,
    Font,
};
use unicode_script::Script;

use cosmic_text::{fontdb, Fallback, FontSystem, PlatformFallback};

/// Unmodified Manrope V5 variable font, including its original 200-weight default.
pub const MANROPE: &[u8] = include_bytes!("../../../../../assets/ui/fonts/ManropeV5VF.ttf");
/// Unmodified MiSans variable font, including its named Regular at weight 330.
pub const MISANS: &[u8] = include_bytes!("../../../../../assets/ui/fonts/MiSansVF.ttf");

/// Primary body typeface, rendered at weight 300 rather than the font's default 200.
pub const BODY_FONT: Font = Font {
    weight: Weight::Light,
    ..Font::new("Manrope V5")
};
/// Retains the application's pre-fork line spacing during the native-corner trial.
pub const DEFAULT_LINE_HEIGHT: iced::advanced::text::LineHeight =
    iced::advanced::text::LineHeight::Relative(1.3);
/// Display typeface for page-level and hero titles, rendered at weight 400:
/// lighter than small headings because the size already carries hierarchy.
pub const DISPLAY_FONT: Font = Font {
    weight: Weight::Normal,
    ..BODY_FONT
};
/// Primary heading typeface, rendered at weight 500.
pub const HEADING_FONT: Font = Font {
    weight: Weight::Medium,
    ..BODY_FONT
};

/// Monospace stack for path and parameter values, diagnostics, and other
/// technical content. Prefer [`resolved_mono_font`] or [`resolved_bold_mono_font`]
/// at runtime so mixed CJK/symbol text uses a concrete named primary family.
pub const MONO_FONT: Font = Font::MONOSPACE;

/// Resolves the primary system monospace family once for normal-weight copy.
///
/// Using a concrete family name avoids generic `Family::Monospace` fallback
/// ranking across non-ASCII symbols, CJK text, and localization isolation marks.
/// Call after [`initialize`].
#[must_use]
pub fn resolved_mono_font() -> Font {
    static RESOLVED: LazyLock<Option<(String, Weight)>> = LazyLock::new(|| {
        let mut system = text::font_system().write().ok()?;
        resolve_mono_in(system.raw(), Weight::Normal)
    });
    match RESOLVED.as_ref() {
        Some((family, weight)) => Font {
            weight: *weight,
            ..Font::new(family.as_str())
        },
        None => MONO_FONT,
    }
}

/// Resolves a concrete monospace font eligible at bold weight (`700`).
///
/// Verifies against `cosmic-text` that the selected monospace family actually
/// matches at weight 700 (via a static bold face or covering `wght` axis);
/// falls back to another bold-capable monospace family or the normal-weight
/// primary monospace family rather than losing monospace metrics to a CJK fallback.
/// Call after [`initialize`].
#[must_use]
pub fn resolved_bold_mono_font() -> Font {
    static RESOLVED: LazyLock<Option<(String, Weight)>> = LazyLock::new(|| {
        let mut system = text::font_system().write().ok()?;
        resolve_mono_in(system.raw(), Weight::Bold)
    });
    match RESOLVED.as_ref() {
        Some((family, weight)) => Font {
            weight: *weight,
            ..Font::new(family.as_str())
        },
        None => Font {
            weight: Weight::Bold,
            ..MONO_FONT
        },
    }
}

fn resolve_mono_in(system: &mut FontSystem, weight: Weight) -> Option<(String, Weight)> {
    let target_weight = text::to_attributes(Font {
        weight,
        ..MONO_FONT
    })
    .weight;
    let mut candidates = Vec::new();
    let mut push_family = |family: &str| {
        if !candidates.iter().any(|existing| existing == family) {
            candidates.push(family.to_owned());
        }
    };
    {
        let db = system.db();
        for query_weight in [target_weight, fontdb::Weight::NORMAL] {
            if let Some(id) = db.query(&fontdb::Query {
                families: &[fontdb::Family::Monospace],
                weight: query_weight,
                ..fontdb::Query::default()
            }) {
                if let Some((family, _)) = db.face(id).and_then(|face| face.families.first()) {
                    push_family(family);
                }
            }
        }
        for face in db.faces().filter(|face| face.monospaced) {
            if let Some((family, _)) = face.families.first() {
                push_family(family);
            }
        }
    }
    if let Some(candidate) = candidates
        .iter()
        .find(|candidate| family_supports_weight(system, candidate, target_weight))
    {
        return Some((candidate.clone(), weight));
    }
    if weight != Weight::Normal {
        return candidates
            .iter()
            .find(|candidate| family_supports_weight(system, candidate, fontdb::Weight::NORMAL))
            .map(|candidate| (candidate.clone(), Weight::Normal));
    }
    None
}

fn family_supports_weight(system: &mut FontSystem, family: &str, weight: fontdb::Weight) -> bool {
    // Cover digits, timestamp delimiters, and ASCII letters without adjacent
    // pairs that coding fonts commonly combine into ligatures.
    const MONO_PROBE_TEXT: &str = "0123456789:a-A/0";

    let attrs = cosmic_text::Attrs::new()
        .family(cosmic_text::Family::Name(family))
        .weight(weight);
    let mut buffer = cosmic_text::Buffer::new(system, cosmic_text::Metrics::new(14.0, 20.0));
    buffer.set_text(
        MONO_PROBE_TEXT,
        &attrs,
        cosmic_text::Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(system, false);
    let mut saw_glyph = false;
    let mut verified_font_id = None;
    for glyph in buffer.layout_runs().flat_map(|run| run.glyphs.iter()) {
        saw_glyph = true;
        if glyph.glyph_id == 0 {
            return false;
        }
        if verified_font_id == Some(glyph.font_id) {
            continue;
        }
        let eligible = system.db().face(glyph.font_id).is_some_and(|face| {
            face.monospaced
                && face.families.iter().any(|(name, _)| name == family)
                && !face_is_color_font(system.db(), face)
                && face_matches_weight(system.db(), face, weight)
        });
        if !eligible {
            return false;
        }
        verified_font_id = Some(glyph.font_id);
    }
    saw_glyph
}

fn face_is_color_font(db: &fontdb::Database, face: &fontdb::FaceInfo) -> bool {
    use cosmic_text::skrifa;

    // Emoji fonts such as Noto Color Emoji set `post.isFixedPitch = 1` and map
    // ASCII digits for keycap sequences, so reject color tables explicitly.
    const COLOR_TABLES: [skrifa::Tag; 5] = [
        skrifa::Tag::new(b"CBDT"),
        skrifa::Tag::new(b"CBLC"),
        skrifa::Tag::new(b"COLR"),
        skrifa::Tag::new(b"sbix"),
        skrifa::Tag::new(b"SVG "),
    ];
    db.with_face_data(face.id, |font_data, face_index| {
        let font_ref = skrifa::FontRef::from_index(font_data, face_index).ok()?;
        Some(
            COLOR_TABLES
                .into_iter()
                .any(|tag| font_ref.table_data(tag).is_some()),
        )
    }) == Some(Some(true))
}

fn face_matches_weight(
    db: &fontdb::Database,
    face: &fontdb::FaceInfo,
    weight: fontdb::Weight,
) -> bool {
    use cosmic_text::skrifa::{self, MetadataProvider as _};

    face.weight == weight
        || db.with_face_data(face.id, |font_data, face_index| {
            let font_ref = skrifa::FontRef::from_index(font_data, face_index).ok()?;
            let axis = font_ref.axes().get_by_tag(skrifa::Tag::new(b"wght"))?;
            let target = f32::from(weight.0);
            Some(target >= axis.min_value() && target <= axis.max_value())
        }) == Some(Some(true))
}

/// Attribution retained in the application's font notices.
pub const FONT_ATTRIBUTIONS: &str = "\
Manrope V5 by Mikhail Sharanda. © 2025 Mikhail Sharanda. All Rights Reserved.\n\
This software uses MiSans fonts.\n\
Copyright © 2020-2025 Beijing Xiaomi Mobile Software Co.,Ltd. All Rights Reserved.";

/// Full original font agreements and copyright notices for the application's legal view.
pub const FONT_LICENSES: &str = concat!(
    include_str!("../../../../../assets/ui/fonts/MANROPE-LICENSE.txt"),
    "\n\n",
    include_str!("../../../../../assets/ui/fonts/MISANS-LICENSE.txt"),
);

/// Returns both bundled typefaces, independent of the interface language.
pub const fn fonts() -> [&'static [u8]; 2] {
    [MANROPE, MISANS]
}

/// Registers bundled fonts and deterministic Chinese fallback in iced's font system.
///
/// Call before constructing the application, before any paragraphs or renderer caches
/// exist. Subsequent calls are harmless. Loading the bytes alone does not configure
/// fallback or make variable weights eligible for cosmic-text's font matching.
pub fn initialize() -> Result<(), io::Error> {
    static INITIALIZED: LazyLock<Result<(), &'static str>> = LazyLock::new(|| {
        let mut system = text::font_system()
            .write()
            .map_err(|_| "iced font system lock is poisoned")?;
        for bytes in fonts() {
            system.load_font(Cow::Borrowed(bytes));
        }
        configure(system.raw())
    });
    (*INITIALIZED).map_err(io::Error::other)
}

fn configure(system: &mut FontSystem) -> Result<(), &'static str> {
    // fontdb reads OS/2 weight, not the variable axis range. cosmic-text 0.15
    // only considers exact-weight faces for primary and configured fallback
    // families. Register runtime matching descriptors for our three semantic
    // weights; the shaper and rasterizer apply the real wght axis to the shared,
    // unchanged source. Keep the original face's weight and names intact.
    for family in ["Manrope V5", "MiSans VF"] {
        let db = system.db_mut();
        let original = db
            .faces()
            .filter(|face| face.families.iter().any(|(name, _)| name == family))
            .last()
            .cloned()
            .ok_or("bundled font could not be registered")?;
        // Prefer the just-loaded bundled source over installed copies with the
        // same family name, regardless of system enumeration order.
        let conflicting: Vec<_> = db
            .faces()
            .filter(|face| face.families.iter().any(|(name, _)| name == family))
            .map(|face| face.id)
            .collect();
        for id in conflicting {
            db.remove_face(id);
        }
        for font in [BODY_FONT, DISPLAY_FONT, HEADING_FONT] {
            let mut instance = original.clone();
            instance.id = fontdb::ID::dummy();
            instance.weight = text::to_attributes(font).weight;
            db.push_face_info(instance);
        }
        let mut original = original;
        original.id = fontdb::ID::dummy();
        db.push_face_info(original);
    }
    let locale = system.locale().to_owned();
    let fallback = BundledFallback::new(&locale);
    let db = std::mem::take(system.db_mut());
    *system = FontSystem::new_with_locale_and_db_and_fallback(locale, db, fallback);
    Ok(())
}

struct BundledFallback {
    common: Vec<&'static str>,
    han: Vec<&'static str>,
}

impl BundledFallback {
    fn new(locale: &str) -> Self {
        let mut common = vec!["MiSans VF"];
        common.extend_from_slice(PlatformFallback.common_fallback());
        let mut han = vec!["MiSans VF"];
        han.extend_from_slice(PlatformFallback.script_fallback(Script::Han, locale));
        Self { common, han }
    }
}

impl Fallback for BundledFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &self.common
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        if script == Script::Han {
            &self.han
        } else {
            PlatformFallback.script_fallback(script, locale)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use cosmic_text::{Buffer, Metrics, SwashCache};

    #[test]
    fn mixed_text_uses_bundled_families_and_real_semantic_weight_variations() {
        let mut db = fontdb::Database::new();
        // Include real installed competitors, but also work on fontless CI hosts.
        db.load_system_fonts();
        for bytes in fonts() {
            db.load_font_source(fontdb::Source::Binary(Arc::new(bytes)));
        }
        let mut system = FontSystem::new_with_locale_and_db("en-US".to_owned(), db);
        configure(&mut system).expect("bundled font setup");
        let sample = "Hello中文，";
        let mut cache = SwashCache::new();
        for font in [BODY_FONT, DISPLAY_FONT, HEADING_FONT] {
            let attrs = text::to_attributes(font);
            let mut buffer = Buffer::new(&mut system, Metrics::new(32.0, 40.0));
            buffer.set_text(
                sample,
                &attrs,
                text::to_shaping(iced::advanced::text::Shaping::default(), sample),
                None,
            );
            buffer.shape_until_scroll(&mut system, false);
            let glyphs: Vec<_> = buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter().cloned())
                .collect();
            for (cluster, family, default_weight) in
                [("H", "Manrope V5", 200), ("中", "MiSans VF", 330)]
            {
                let glyph = glyphs
                    .iter()
                    .find(|glyph| &sample[glyph.start..glyph.end] == cluster)
                    .expect("requested character has a shaped glyph");
                let face = system.db().face(glyph.font_id).expect("selected face");
                assert!(
                    face.families.iter().any(|(name, _)| name == family),
                    "{cluster} selected {:?}, expected {family}",
                    face.families
                );
                assert_eq!(glyph.font_weight, attrs.weight);
                assert_ne!(glyph.glyph_id, 0, "missing glyph for {cluster}");
                let key = glyph.physical((0.0, 0.0), 1.0).cache_key;
                let image = cache
                    .get_image_uncached(&mut system, key)
                    .expect("semantic-weight glyph rasterizes");
                let default_image = cache
                    .get_image_uncached(
                        &mut system,
                        cosmic_text::CacheKey {
                            font_weight: fontdb::Weight(default_weight),
                            ..key
                        },
                    )
                    .expect("default-weight glyph rasterizes");
                assert_ne!(
                    image.data, default_image.data,
                    "{family} must render the requested weight, not its axis default"
                );
            }
            // Basic ASCII layout uses default variable coordinates while rasterizing
            // at the requested weight. Default widget layout must use matching metrics.
            let mut measure_ascii = |shaping| {
                let mut paragraph = Buffer::new(&mut system, Metrics::new(32.0, 40.0));
                paragraph.set_text("HiW", &attrs, text::to_shaping(shaping, "HiW"), None);
                paragraph.shape_until_scroll(&mut system, false);
                paragraph.layout_runs().map(|run| run.line_w).sum::<f32>()
            };
            let default_width = measure_ascii(iced::advanced::text::Shaping::default());
            let shaped_width = measure_ascii(iced::advanced::text::Shaping::Advanced);
            assert!(
                (default_width - shaped_width).abs() < 0.001,
                "ASCII layout and glyph rendering must use the same variable-font coordinates"
            );
        }
    }

    #[test]
    fn mono_resolver_returns_none_without_monospaced_faces_and_verifies_bold_eligibility() {
        let mut empty =
            FontSystem::new_with_locale_and_db("en-US".to_owned(), fontdb::Database::new());
        assert_eq!(resolve_mono_in(&mut empty, Weight::Normal), None);
        assert_eq!(resolve_mono_in(&mut empty, Weight::Bold), None);

        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(MANROPE)));
        let mut variable_face = db.faces().next().expect("loaded face").clone();
        variable_face.id = fontdb::ID::dummy();
        variable_face.families = vec![(
            "SyntheticVariableMono".to_owned(),
            fontdb::Language::English_UnitedStates,
        )];
        variable_face.monospaced = true;
        variable_face.weight = fontdb::Weight::NORMAL;
        let mut variable_db = fontdb::Database::new();
        variable_db.push_face_info(variable_face);
        let mut variable_system =
            FontSystem::new_with_locale_and_db("en-US".to_owned(), variable_db);
        assert_eq!(
            resolve_mono_in(&mut variable_system, Weight::Normal),
            Some(("SyntheticVariableMono".to_owned(), Weight::Normal))
        );
        // Manrope V5's wght axis covers 700, so cosmic-text 0.19 accepts Bold directly.
        assert_eq!(
            resolve_mono_in(&mut variable_system, Weight::Bold),
            Some(("SyntheticVariableMono".to_owned(), Weight::Bold))
        );

        // Strip the SFNT `fvar` table tag to synthesize a genuinely static weight-400 face
        // containing ASCII digits; Bold must degrade to Normal rather than falling back to a
        // proportional font or falsely accepting a last-resort weight mismatch.
        let mut static_bytes = MANROPE.to_vec();
        let num_tables = u16::from_be_bytes([static_bytes[4], static_bytes[5]]) as usize;
        for record in static_bytes[12..12 + num_tables * 16]
            .as_chunks_mut::<16>()
            .0
        {
            if &record[..4] == b"fvar" {
                record[..4].copy_from_slice(b"xxxx");
            }
        }
        let mut static_raw = fontdb::Database::new();
        static_raw.load_font_source(fontdb::Source::Binary(Arc::new(static_bytes)));
        let mut static_face = static_raw.faces().next().expect("static face").clone();
        static_face.id = fontdb::ID::dummy();
        static_face.families = vec![(
            "SyntheticStaticMono".to_owned(),
            fontdb::Language::English_UnitedStates,
        )];
        static_face.monospaced = true;
        static_face.weight = fontdb::Weight::NORMAL;
        let mut static_db = fontdb::Database::new();
        static_db.push_face_info(static_face);
        let mut static_system = FontSystem::new_with_locale_and_db("en-US".to_owned(), static_db);
        assert_eq!(
            resolve_mono_in(&mut static_system, Weight::Bold),
            Some(("SyntheticStaticMono".to_owned(), Weight::Normal))
        );
    }

    fn rebuild_sfnt(source: &[u8], mutate: impl FnOnce(&mut Vec<([u8; 4], Vec<u8>)>)) -> Vec<u8> {
        let num_tables = usize::from(u16::from_be_bytes([source[4], source[5]]));
        let mut tables = Vec::with_capacity(num_tables + 1);
        for record in source[12..12 + num_tables * 16].as_chunks::<16>().0 {
            let tag = [record[0], record[1], record[2], record[3]];
            let offset =
                u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize;
            let len = u32::from_be_bytes([record[12], record[13], record[14], record[15]]) as usize;
            tables.push((tag, source[offset..offset + len].to_vec()));
        }
        mutate(&mut tables);
        tables.sort_by_key(|(tag, _)| *tag);

        let count = u16::try_from(tables.len()).expect("sfnt table count");
        let entry_selector = count.ilog2() as u16;
        let search_range = (1u16 << entry_selector) * 16;
        let range_shift = count * 16 - search_range;

        let mut out = Vec::with_capacity(source.len() + 64);
        out.extend_from_slice(&source[0..4]);
        out.extend_from_slice(&count.to_be_bytes());
        out.extend_from_slice(&search_range.to_be_bytes());
        out.extend_from_slice(&entry_selector.to_be_bytes());
        out.extend_from_slice(&range_shift.to_be_bytes());

        let mut data_offset = 12 + usize::from(count) * 16;
        for (tag, data) in &tables {
            let len = u32::try_from(data.len()).expect("sfnt table length");
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(
                &u32::try_from(data_offset)
                    .expect("sfnt offset")
                    .to_be_bytes(),
            );
            out.extend_from_slice(&len.to_be_bytes());
            data_offset += (data.len() + 3) & !3;
        }
        for (_, data) in &tables {
            out.extend_from_slice(data);
            out.resize((out.len() + 3) & !3, 0);
        }
        out
    }

    fn digit_zero_only_cmap() -> Vec<u8> {
        let mut cmap = Vec::with_capacity(44);
        // cmap header: version 0, 1 subtable (Windows Unicode BMP) at offset 12.
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&3u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&12u32.to_be_bytes());
        // Format 4 subtable covering only '0' (U+0030 -> glyph 1) plus 0xFFFF sentinel.
        let delta_zero = (1i16 - 0x0030i16) as u16;
        for word in [
            4u16, 32, 0, 4, 4, 1, 0, 0x0030, 0xFFFF, 0, 0x0030, 0xFFFF, delta_zero, 1, 0, 0,
        ] {
            cmap.extend_from_slice(&word.to_be_bytes());
        }
        cmap
    }

    fn synthetic_mono_face(bytes: Vec<u8>, family: &str) -> fontdb::FaceInfo {
        let mut raw = fontdb::Database::new();
        raw.load_font_source(fontdb::Source::Binary(Arc::new(bytes)));
        let mut face = raw.faces().next().expect("synthetic face").clone();
        face.id = fontdb::ID::dummy();
        face.families = vec![(family.to_owned(), fontdb::Language::English_UnitedStates)];
        face.monospaced = true;
        face.weight = fontdb::Weight::NORMAL;
        face
    }

    #[test]
    fn mono_resolver_skips_color_emoji_and_incomplete_symbol_faces() {
        let color_bytes = rebuild_sfnt(MANROPE, |tables| {
            tables.push((*b"CBDT", vec![0; 4]));
        });
        let color_face = synthetic_mono_face(color_bytes, "SyntheticColorEmoji");
        let mut color_db = fontdb::Database::new();
        color_db.push_face_info(color_face.clone());
        let mut color_system = FontSystem::new_with_locale_and_db("en-US".to_owned(), color_db);
        assert_eq!(resolve_mono_in(&mut color_system, Weight::Normal), None);
        assert_eq!(resolve_mono_in(&mut color_system, Weight::Bold), None);

        let digit_only_bytes = rebuild_sfnt(MANROPE, |tables| {
            tables.retain(|(tag, _)| tag != b"cmap");
            tables.push((*b"cmap", digit_zero_only_cmap()));
        });
        let digit_only_face = synthetic_mono_face(digit_only_bytes, "SyntheticDigitOnlyEmoji");
        let mut digit_only_db = fontdb::Database::new();
        digit_only_db.push_face_info(digit_only_face.clone());
        let mut digit_only_system =
            FontSystem::new_with_locale_and_db("en-US".to_owned(), digit_only_db);
        assert_eq!(
            resolve_mono_in(&mut digit_only_system, Weight::Normal),
            None
        );
        assert_eq!(resolve_mono_in(&mut digit_only_system, Weight::Bold), None);

        let static_bytes = rebuild_sfnt(MANROPE, |tables| {
            tables.retain(|(tag, _)| tag != b"fvar");
        });
        let static_face = synthetic_mono_face(static_bytes, "SyntheticStaticMono");
        let mut mixed_db = fontdb::Database::new();
        mixed_db.push_face_info(color_face);
        mixed_db.push_face_info(digit_only_face);
        mixed_db.push_face_info(static_face);
        let mut mixed_system = FontSystem::new_with_locale_and_db("en-US".to_owned(), mixed_db);
        assert_eq!(
            resolve_mono_in(&mut mixed_system, Weight::Normal),
            Some(("SyntheticStaticMono".to_owned(), Weight::Normal))
        );
        assert_eq!(
            resolve_mono_in(&mut mixed_system, Weight::Bold),
            Some(("SyntheticStaticMono".to_owned(), Weight::Normal))
        );
    }
}
