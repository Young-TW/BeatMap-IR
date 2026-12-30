//! Strict BMIR v1 JSON decoding and deterministic canonical/pretty encoding.

use crate::{
    AssetRef, Chart, ChartObject, ExtensionKey, ExtensionMap, ExtensionValue, Features, FormatTag,
    FormatVersion, JsonNumberToken, KeyCount, Lane, Media, Metadata, ObjectId, ObjectKind,
    PositiveRational, Rational, ReadError, ReadErrorKind, ScrollMap, ScrollPoint, Time,
    TimingPoint, VersionError, WriteError,
    features_codec::{features_from_value, features_to_value},
    json::parse_json,
    validate_for_emit,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::num::{NonZeroU16, NonZeroU32};

pub(crate) type JsonObject = BTreeMap<String, ExtensionValue>;

/// Reads one strict UTF-8 `.bmir` JSON document from a reader.
///
/// Decoding and semantic validation are separate: syntax, types, unknown or
/// duplicate fields, numeric representations, format, and supported version
/// are checked here; call [`Chart::validate`] on the returned chart for full
/// chart-level invariants.
///
/// # Errors
///
/// Returns an error for an I/O failure, invalid UTF-8, or any strict JSON or
/// BMIR core decoding violation. Semantic validation remains a separate step.
pub fn read<R: Read>(mut reader: R) -> Result<Chart, ReadError> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|error| {
        ReadError::new(
            ReadErrorKind::Io,
            format!("failed to read BMIR input: {error}"),
        )
    })?;
    let input = String::from_utf8(bytes).map_err(|error| {
        ReadError::at_offset(
            ReadErrorKind::Utf8,
            error.utf8_error().valid_up_to(),
            "BMIR input is not valid UTF-8",
        )
    })?;
    read_str(&input)
}

/// Decodes a strict `.bmir` document from UTF-8 text.
///
/// # Errors
///
/// Returns [`ReadError`] for malformed JSON, duplicate or unknown fields,
/// invalid core types and numbers, wrong format identifiers, or unsupported
/// versions.
pub fn read_str(input: &str) -> Result<Chart, ReadError> {
    chart_from_value(parse_json(input)?)
}

/// Alias for [`read_str`] convenient in parser-oriented code.
///
/// # Errors
///
/// Returns the same decoding errors as [`read_str`].
pub fn from_str(input: &str) -> Result<Chart, ReadError> {
    read_str(input)
}

/// Validates and writes compact canonical JSON followed by exactly one LF.
///
/// The complete output is encoded before the first write, so validation
/// failures never emit a prefix of a document.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] for an invalid chart or
/// [`WriteError::Io`] if the writer fails.
pub fn write_canonical<W: Write>(chart: &Chart, mut writer: W) -> Result<(), WriteError> {
    let encoded = encode(chart, false)?;
    writer.write_all(encoded.as_bytes())?;
    Ok(())
}

/// Validates and writes deterministically ordered two-space-indented JSON
/// followed by exactly one LF.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] for an invalid chart or
/// [`WriteError::Io`] if the writer fails.
pub fn write_pretty<W: Write>(chart: &Chart, mut writer: W) -> Result<(), WriteError> {
    let encoded = encode(chart, true)?;
    writer.write_all(encoded.as_bytes())?;
    Ok(())
}

/// Returns compact canonical bytes with a final LF.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] if the chart is not valid for emission.
pub fn to_vec_canonical(chart: &Chart) -> Result<Vec<u8>, WriteError> {
    Ok(encode(chart, false)?.into_bytes())
}

/// Returns pretty UTF-8 bytes with a final LF.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] if the chart is not valid for emission.
pub fn to_vec_pretty(chart: &Chart) -> Result<Vec<u8>, WriteError> {
    Ok(encode(chart, true)?.into_bytes())
}

/// Returns compact canonical JSON with a final LF.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] if the chart is not valid for emission.
pub fn to_string_canonical(chart: &Chart) -> Result<String, WriteError> {
    encode(chart, false)
}

/// Returns deterministic pretty JSON with a final LF.
///
/// # Errors
///
/// Returns [`WriteError::Validation`] if the chart is not valid for emission.
pub fn to_string_pretty(chart: &Chart) -> Result<String, WriteError> {
    encode(chart, true)
}

fn encode(chart: &Chart, pretty: bool) -> Result<String, WriteError> {
    // Validate against the original chart before sorting cloned/referenced
    // arrays. Invalid input therefore cannot be made silently valid by output.
    validate_for_emit(chart)?;
    let value = chart_to_value(chart);
    let mut output = String::new();
    write_value(&value, &mut output, pretty, 0);
    output.push('\n');
    Ok(output)
}

fn chart_from_value(value: ExtensionValue) -> Result<Chart, ReadError> {
    let path = "$".to_owned();
    let mut object = into_core_object(
        value,
        &path,
        &[
            "format",
            "version",
            "metadata",
            "key_count",
            "media",
            "timing",
            "scroll",
            "objects",
            "features",
            "extensions",
        ],
    )?;
    let format_path = "$.format";
    let format = expect_string(required(&mut object, "format", &path)?, format_path)?;
    if format != "bmir" {
        return Err(ReadError::at_path(
            ReadErrorKind::Format,
            format_path,
            format!("unknown BMIR format identifier {format:?}; expected 'bmir'"),
        ));
    }
    let version_path = "$.version";
    let version_text = expect_string(required(&mut object, "version", &path)?, version_path)?;
    let version = version_text
        .parse::<FormatVersion>()
        .map_err(|error: VersionError| {
            ReadError::at_path(ReadErrorKind::Numeric, version_path, error.to_string())
        })?;
    if version_text != version.to_string() {
        return Err(ReadError::at_path(
            ReadErrorKind::Numeric,
            version_path,
            format!("version {version_text:?} is not in canonical major.minor form"),
        ));
    }
    if !version.is_supported() {
        return Err(ReadError::at_path(
            ReadErrorKind::UnsupportedVersion,
            version_path,
            format!("UnsupportedVersion: {version}; this reader supports up to 1.1"),
        ));
    }
    let metadata = metadata_from_value(required(&mut object, "metadata", &path)?)?;
    let key_count = parse_key_count(required(&mut object, "key_count", &path)?, "$.key_count")?;
    let media = media_from_value(required(&mut object, "media", &path)?)?;
    let timing = timing_from_value(required(&mut object, "timing", &path)?)?;
    let scroll = object
        .remove("scroll")
        .map_or(Ok(None), |value| scroll_from_value(value, "$.scroll"))?;
    let objects = objects_from_value(required(&mut object, "objects", &path)?)?;
    let features = match object.remove("features") {
        Some(_) if version == FormatVersion::V1_0 => {
            return Err(unknown_field(&path, "features"));
        }
        None | Some(ExtensionValue::Null) => Features::default(),
        Some(value) => features_from_value(value, "$.features")?,
    };
    let extensions =
        extensions_from_value(required(&mut object, "extensions", &path)?, "$.extensions")?;
    debug_assert!(object.is_empty());
    Ok(Chart {
        format: FormatTag::Bmir,
        version,
        metadata,
        key_count,
        media,
        timing,
        scroll,
        objects,
        features,
        extensions,
    })
}

fn metadata_from_value(value: ExtensionValue) -> Result<Metadata, ReadError> {
    let path = "$.metadata".to_owned();
    let mut object = into_core_object(
        value,
        &path,
        &[
            "title",
            "artist",
            "creator",
            "difficulty",
            "title_unicode",
            "artist_unicode",
            "source",
            "tags",
        ],
    )?;
    let title = parse_text(required(&mut object, "title", &path)?, "$.metadata.title")?;
    let artist = parse_text(required(&mut object, "artist", &path)?, "$.metadata.artist")?;
    let creator = parse_text(
        required(&mut object, "creator", &path)?,
        "$.metadata.creator",
    )?;
    let difficulty = parse_text(
        required(&mut object, "difficulty", &path)?,
        "$.metadata.difficulty",
    )?;
    let title_unicode =
        optional_string(object.remove("title_unicode"), "$.metadata.title_unicode")?;
    let artist_unicode =
        optional_string(object.remove("artist_unicode"), "$.metadata.artist_unicode")?;
    let source = parse_text(required(&mut object, "source", &path)?, "$.metadata.source")?;
    let array = expect_array(required(&mut object, "tags", &path)?, "$.metadata.tags")?;
    let mut tags = BTreeSet::new();
    for (index, value) in array.into_iter().enumerate() {
        let path = format!("$.metadata.tags[{index}]");
        let tag = parse_text(value, &path)?;
        if !tags.insert(tag.clone()) {
            return Err(ReadError::at_path(
                ReadErrorKind::DuplicateTag,
                path,
                format!("duplicate metadata tag {tag:?}"),
            ));
        }
    }
    debug_assert!(object.is_empty());
    Ok(Metadata {
        title,
        artist,
        creator,
        difficulty,
        title_unicode,
        artist_unicode,
        source,
        tags,
    })
}

fn media_from_value(value: ExtensionValue) -> Result<Media, ReadError> {
    let path = "$.media".to_owned();
    let mut object = into_core_object(value, &path, &["audio", "background", "preview_time_us"])?;
    let audio = optional_asset(object.remove("audio"), "$.media.audio")?;
    let background = optional_asset(object.remove("background"), "$.media.background")?;
    let preview_time = match object.remove("preview_time_us") {
        None | Some(ExtensionValue::Null) => None,
        Some(value) => Some(parse_time(value, "$.media.preview_time_us")?),
    };
    debug_assert!(object.is_empty());
    Ok(Media {
        audio,
        background,
        preview_time,
    })
}

fn optional_asset(
    value: Option<ExtensionValue>,
    path: &str,
) -> Result<Option<AssetRef>, ReadError> {
    match value {
        None | Some(ExtensionValue::Null) => Ok(None),
        Some(value) => asset_from_value(value, path).map(Some),
    }
}

pub(crate) fn asset_from_value(value: ExtensionValue, path: &str) -> Result<AssetRef, ReadError> {
    let mut object = into_core_object(value, path, &["path", "sha256"])?;
    let asset_path = parse_text(
        required(&mut object, "path", path)?,
        &format!("{path}.path"),
    )?;
    let sha256 = match object.remove("sha256") {
        None | Some(ExtensionValue::Null) => None,
        Some(value) => Some(parse_text(value, &format!("{path}.sha256"))?),
    };
    debug_assert!(object.is_empty());
    Ok(AssetRef {
        path: asset_path,
        sha256,
    })
}

fn timing_from_value(value: ExtensionValue) -> Result<Vec<TimingPoint>, ReadError> {
    let array = expect_array(value, "$.timing")?;
    array
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let path = format!("$.timing[{index}]");
            let mut object = into_core_object(value, &path, &["at_us", "beat_length_us", "meter"])?;
            let at = parse_time(
                required(&mut object, "at_us", &path)?,
                &format!("{path}.at_us"),
            )?;
            let beat_length = parse_positive_rational(
                required(&mut object, "beat_length_us", &path)?,
                &format!("{path}.beat_length_us"),
            )?;
            let meter = parse_nonzero_u16(
                required(&mut object, "meter", &path)?,
                &format!("{path}.meter"),
            )?;
            debug_assert!(object.is_empty());
            Ok(TimingPoint {
                at,
                beat_length,
                meter,
            })
        })
        .collect()
}

fn scroll_from_value(value: ExtensionValue, path: &str) -> Result<Option<ScrollMap>, ReadError> {
    if value == ExtensionValue::Null {
        return Ok(None);
    }
    let mut object = into_core_object(
        value,
        path,
        &["reference_beat_length_us", "initial_multiplier", "points"],
    )?;
    let reference_beat_length = parse_positive_rational(
        required(&mut object, "reference_beat_length_us", path)?,
        &format!("{path}.reference_beat_length_us"),
    )?;
    let initial_multiplier = parse_positive_rational(
        required(&mut object, "initial_multiplier", path)?,
        &format!("{path}.initial_multiplier"),
    )?;
    let array = expect_array(
        required(&mut object, "points", path)?,
        &format!("{path}.points"),
    )?;
    let mut points = Vec::with_capacity(array.len());
    for (index, value) in array.into_iter().enumerate() {
        let point_path = format!("{path}.points[{index}]");
        let mut point = into_core_object(value, &point_path, &["at_us", "multiplier"])?;
        let at = parse_time(
            required(&mut point, "at_us", &point_path)?,
            &format!("{point_path}.at_us"),
        )?;
        let multiplier = parse_positive_rational(
            required(&mut point, "multiplier", &point_path)?,
            &format!("{point_path}.multiplier"),
        )?;
        debug_assert!(point.is_empty());
        points.push(ScrollPoint { at, multiplier });
    }
    debug_assert!(object.is_empty());
    Ok(Some(ScrollMap {
        reference_beat_length,
        initial_multiplier,
        points,
    }))
}

fn objects_from_value(value: ExtensionValue) -> Result<Vec<ChartObject>, ReadError> {
    let array = expect_array(value, "$.objects")?;
    array
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let path = format!("$.objects[{index}]");
            let mut object = into_core_object(value, &path, &["id", "lane", "kind", "extensions"])?;
            let id = parse_object_id(required(&mut object, "id", &path)?, &format!("{path}.id"))?;
            let lane = parse_lane(
                required(&mut object, "lane", &path)?,
                &format!("{path}.lane"),
            )?;
            let kind = kind_from_value(
                required(&mut object, "kind", &path)?,
                &format!("{path}.kind"),
            )?;
            let extensions = extensions_from_value(
                required(&mut object, "extensions", &path)?,
                &format!("{path}.extensions"),
            )?;
            debug_assert!(object.is_empty());
            Ok(ChartObject {
                id,
                lane,
                kind,
                extensions,
            })
        })
        .collect()
}

fn kind_from_value(value: ExtensionValue, path: &str) -> Result<ObjectKind, ReadError> {
    // First determine the variant, then enforce its exact field set. In
    // particular, Tap/Mine cannot smuggle in an end_us member.
    let ExtensionValue::Object(mut object) = value else {
        return Err(type_error(path, "object"));
    };
    if object.keys().any(|key| {
        key.as_str() != "type" && !matches!(key.as_str(), "at_us" | "start_us" | "end_us")
    }) {
        let unknown = object
            .keys()
            .find(|key| {
                key.as_str() != "type" && !matches!(key.as_str(), "at_us" | "start_us" | "end_us")
            })
            .expect("key exists")
            .clone();
        return Err(unknown_field(path, &unknown));
    }
    let kind = expect_string(
        required(&mut object, "type", path)?,
        &format!("{path}.type"),
    )?;
    match kind.as_str() {
        "tap" | "mine" => {
            reject_kind_unknown(&object, &["at_us"], path)?;
            let at = parse_time(
                required(&mut object, "at_us", path)?,
                &format!("{path}.at_us"),
            )?;
            debug_assert!(object.is_empty());
            if kind == "tap" {
                Ok(ObjectKind::Tap { at })
            } else {
                Ok(ObjectKind::Mine { at })
            }
        }
        "hold" | "mine_hold" => {
            reject_kind_unknown(&object, &["start_us", "end_us"], path)?;
            let start = parse_time(
                required(&mut object, "start_us", path)?,
                &format!("{path}.start_us"),
            )?;
            let end = parse_time(
                required(&mut object, "end_us", path)?,
                &format!("{path}.end_us"),
            )?;
            debug_assert!(object.is_empty());
            if kind == "hold" {
                Ok(ObjectKind::Hold { start, end })
            } else {
                Ok(ObjectKind::MineHold { start, end })
            }
        }
        _ => Err(ReadError::at_path(
            ReadErrorKind::Type,
            format!("{path}.type"),
            format!("unknown core object kind.type {kind:?}"),
        )),
    }
}

fn reject_kind_unknown(object: &JsonObject, allowed: &[&str], path: &str) -> Result<(), ReadError> {
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Err(unknown_field(path, unknown))
    } else {
        Ok(())
    }
}

fn extensions_from_value(value: ExtensionValue, path: &str) -> Result<ExtensionMap, ReadError> {
    let ExtensionValue::Object(object) = value else {
        return Err(type_error(path, "object"));
    };
    Ok(object
        .into_iter()
        .map(|(key, value)| (ExtensionKey::from_codec_raw(key), value))
        .collect())
}

fn parse_key_count(value: ExtensionValue, path: &str) -> Result<KeyCount, ReadError> {
    let value = parse_json_u32(value, path)?;
    NonZeroU32::new(value).map(KeyCount::from).ok_or_else(|| {
        ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            "KeyCount must be in 1..=u32::MAX",
        )
    })
}

fn parse_lane(value: ExtensionValue, path: &str) -> Result<Lane, ReadError> {
    parse_json_u32(value, path).map(Lane)
}

fn parse_nonzero_u16(value: ExtensionValue, path: &str) -> Result<NonZeroU16, ReadError> {
    let value = parse_json_unsigned(value, path, u64::from(u16::MAX))?;
    let value = u16::try_from(value).map_err(|_| {
        ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            "meter must be in 1..=u16::MAX",
        )
    })?;
    NonZeroU16::new(value).ok_or_else(|| {
        ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            "meter must be in 1..=u16::MAX",
        )
    })
}

pub(crate) fn parse_json_u32(value: ExtensionValue, path: &str) -> Result<u32, ReadError> {
    let value = parse_json_unsigned(value, path, u64::from(u32::MAX))?;
    u32::try_from(value)
        .map_err(|_| ReadError::at_path(ReadErrorKind::Numeric, path, "JSON integer exceeds u32"))
}

pub(crate) fn parse_json_unsigned(
    value: ExtensionValue,
    path: &str,
    maximum: u64,
) -> Result<u64, ReadError> {
    let ExtensionValue::Number(token) = value else {
        return Err(type_error(path, "JSON integer"));
    };
    if !crate::rational::valid_unsigned_decimal(token.as_str()) {
        return Err(ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            format!("expected a nonnegative JSON integer, got {token}"),
        ));
    }
    let value = token.as_str().parse::<u64>().map_err(|_| {
        ReadError::at_path(ReadErrorKind::Numeric, path, "JSON integer exceeds u64")
    })?;
    if value > maximum {
        return Err(ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            format!("JSON integer {value} exceeds maximum {maximum}"),
        ));
    }
    Ok(value)
}

pub(crate) fn parse_time(value: ExtensionValue, path: &str) -> Result<Time, ReadError> {
    let text = expect_string(value, path)?;
    if !crate::rational::valid_canonical_signed_decimal(&text) {
        return Err(number_string_error(
            path,
            &text,
            "canonical signed base-10 i64 microseconds without leading zeroes or negative zero",
        ));
    }
    text.parse::<i64>().map(Time).map_err(|_| {
        ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            format!("time {text:?} is outside the signed i64 range"),
        )
    })
}

pub(crate) fn parse_object_id(value: ExtensionValue, path: &str) -> Result<ObjectId, ReadError> {
    let text = expect_string(value, path)?;
    if !crate::rational::valid_canonical_unsigned_decimal(&text) {
        return Err(number_string_error(
            path,
            &text,
            "canonical unsigned base-10 u64 ObjectId without leading zeroes",
        ));
    }
    text.parse::<u64>().map(ObjectId).map_err(|_| {
        ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            format!("ObjectId {text:?} is outside the unsigned u64 range"),
        )
    })
}

pub(crate) fn parse_positive_rational(
    value: ExtensionValue,
    path: &str,
) -> Result<PositiveRational, ReadError> {
    let rational = parse_rational(value, path)?;
    PositiveRational::new(rational)
        .map_err(|error| ReadError::at_path(ReadErrorKind::Numeric, path, error.to_string()))
}

pub(crate) fn parse_rational(value: ExtensionValue, path: &str) -> Result<Rational, ReadError> {
    let text = expect_string(value, path)?;
    let rational = text
        .parse::<Rational>()
        .map_err(|error| ReadError::at_path(ReadErrorKind::Numeric, path, error.to_string()))?;
    // Constructors are forgiving and reduce their input; interchange v1 is
    // intentionally stricter and stores only the one canonical spelling.
    if rational.to_string() != text {
        return Err(ReadError::at_path(
            ReadErrorKind::Numeric,
            path,
            format!("rational {text:?} is not in canonical <reduced-i128>/<positive-i128> form"),
        ));
    }
    Ok(rational)
}

fn number_string_error(path: &str, value: &str, expected: &str) -> ReadError {
    ReadError::at_path(
        ReadErrorKind::Numeric,
        path,
        format!("invalid numeric string {value:?}; expected {expected}"),
    )
}

fn optional_string(value: Option<ExtensionValue>, path: &str) -> Result<Option<String>, ReadError> {
    match value {
        None | Some(ExtensionValue::Null) => Ok(None),
        Some(value) => parse_text(value, path).map(Some),
    }
}

fn parse_text(value: ExtensionValue, path: &str) -> Result<String, ReadError> {
    expect_string(value, path)
}

pub(crate) fn expect_string(value: ExtensionValue, path: &str) -> Result<String, ReadError> {
    match value {
        ExtensionValue::String(value) => Ok(value),
        _ => Err(type_error(path, "string")),
    }
}

pub(crate) fn expect_array(
    value: ExtensionValue,
    path: &str,
) -> Result<Vec<ExtensionValue>, ReadError> {
    match value {
        ExtensionValue::Array(value) => Ok(value),
        _ => Err(type_error(path, "array")),
    }
}

fn into_core_object(
    value: ExtensionValue,
    path: &str,
    allowed: &[&str],
) -> Result<JsonObject, ReadError> {
    let ExtensionValue::Object(object) = value else {
        return Err(type_error(path, "object"));
    };
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(unknown_field(path, unknown));
    }
    Ok(object)
}

fn required(object: &mut JsonObject, key: &str, path: &str) -> Result<ExtensionValue, ReadError> {
    object.remove(key).ok_or_else(|| {
        ReadError::at_path(
            ReadErrorKind::MissingField,
            format!("{path}.{key}"),
            format!("missing required core field {key:?}"),
        )
    })
}

pub(crate) fn unknown_field(path: &str, key: &str) -> ReadError {
    ReadError::at_path(
        ReadErrorKind::UnknownField,
        format!("{path}.{key}"),
        format!("unknown core field {key:?}"),
    )
}

pub(crate) fn type_error(path: &str, expected: &str) -> ReadError {
    ReadError::at_path(
        ReadErrorKind::Type,
        path,
        format!("expected JSON {expected}"),
    )
}

fn chart_to_value(chart: &Chart) -> ExtensionValue {
    let mut root = JsonObject::new();
    root.insert("format".to_owned(), string(chart.format.as_str()));
    root.insert("version".to_owned(), string(chart.version.to_string()));
    root.insert("metadata".to_owned(), metadata_to_value(&chart.metadata));
    root.insert(
        "key_count".to_owned(),
        number(chart.key_count.get().to_string()),
    );
    root.insert("media".to_owned(), media_to_value(&chart.media));
    root.insert(
        "timing".to_owned(),
        ExtensionValue::Array(
            chart
                .canonical_timing()
                .into_iter()
                .map(timing_to_value)
                .collect(),
        ),
    );
    root.insert(
        "scroll".to_owned(),
        chart
            .scroll
            .as_ref()
            .map_or(ExtensionValue::Null, scroll_to_value),
    );
    root.insert(
        "objects".to_owned(),
        ExtensionValue::Array(
            chart
                .canonical_objects()
                .into_iter()
                .map(object_to_value)
                .collect(),
        ),
    );
    if !chart.features.is_empty() {
        root.insert("features".to_owned(), features_to_value(&chart.features));
    }
    root.insert(
        "extensions".to_owned(),
        extensions_to_value(&chart.extensions),
    );
    ExtensionValue::Object(root)
}

fn metadata_to_value(metadata: &Metadata) -> ExtensionValue {
    let mut object = JsonObject::new();
    object.insert("title".to_owned(), string(&metadata.title));
    object.insert("artist".to_owned(), string(&metadata.artist));
    object.insert("creator".to_owned(), string(&metadata.creator));
    object.insert("difficulty".to_owned(), string(&metadata.difficulty));
    object.insert(
        "title_unicode".to_owned(),
        optional_text(metadata.title_unicode.as_deref()),
    );
    object.insert(
        "artist_unicode".to_owned(),
        optional_text(metadata.artist_unicode.as_deref()),
    );
    object.insert("source".to_owned(), string(&metadata.source));
    object.insert(
        "tags".to_owned(),
        ExtensionValue::Array(metadata.tags.iter().map(string).collect()),
    );
    ExtensionValue::Object(object)
}

fn media_to_value(media: &Media) -> ExtensionValue {
    let mut object = JsonObject::new();
    object.insert(
        "audio".to_owned(),
        media
            .audio
            .as_ref()
            .map_or(ExtensionValue::Null, asset_to_value),
    );
    object.insert(
        "background".to_owned(),
        media
            .background
            .as_ref()
            .map_or(ExtensionValue::Null, asset_to_value),
    );
    object.insert(
        "preview_time_us".to_owned(),
        media
            .preview_time
            .map_or(ExtensionValue::Null, |time| string(time.to_string())),
    );
    ExtensionValue::Object(object)
}

pub(crate) fn asset_to_value(asset: &AssetRef) -> ExtensionValue {
    let mut object = JsonObject::new();
    object.insert("path".to_owned(), string(&asset.path));
    object.insert("sha256".to_owned(), optional_text(asset.sha256.as_deref()));
    ExtensionValue::Object(object)
}

fn timing_to_value(point: &TimingPoint) -> ExtensionValue {
    let mut object = JsonObject::new();
    object.insert("at_us".to_owned(), string(point.at.to_string()));
    object.insert(
        "beat_length_us".to_owned(),
        string(point.beat_length.to_string()),
    );
    object.insert("meter".to_owned(), number(point.meter.get().to_string()));
    ExtensionValue::Object(object)
}

fn scroll_to_value(scroll: &ScrollMap) -> ExtensionValue {
    let mut object = JsonObject::new();
    object.insert(
        "reference_beat_length_us".to_owned(),
        string(scroll.reference_beat_length.to_string()),
    );
    object.insert(
        "initial_multiplier".to_owned(),
        string(scroll.initial_multiplier.to_string()),
    );
    object.insert(
        "points".to_owned(),
        ExtensionValue::Array(
            Chart::canonical_scroll_points(scroll)
                .into_iter()
                .map(|point| {
                    let mut object = JsonObject::new();
                    object.insert("at_us".to_owned(), string(point.at.to_string()));
                    object.insert(
                        "multiplier".to_owned(),
                        string(point.multiplier.to_string()),
                    );
                    ExtensionValue::Object(object)
                })
                .collect(),
        ),
    );
    ExtensionValue::Object(object)
}

fn object_to_value(object: &ChartObject) -> ExtensionValue {
    let mut output = JsonObject::new();
    output.insert("id".to_owned(), string(object.id.to_string()));
    output.insert("lane".to_owned(), number(object.lane.get().to_string()));
    let mut kind = JsonObject::new();
    match object.kind {
        ObjectKind::Tap { at } => {
            kind.insert("type".to_owned(), string("tap"));
            kind.insert("at_us".to_owned(), string(at.to_string()));
        }
        ObjectKind::Hold { start, end } | ObjectKind::MineHold { start, end } => {
            let name = if object.kind.is_hold() {
                "hold"
            } else {
                "mine_hold"
            };
            kind.insert("type".to_owned(), string(name));
            kind.insert("start_us".to_owned(), string(start.to_string()));
            kind.insert("end_us".to_owned(), string(end.to_string()));
        }
        ObjectKind::Mine { at } => {
            kind.insert("type".to_owned(), string("mine"));
            kind.insert("at_us".to_owned(), string(at.to_string()));
        }
    }
    output.insert("kind".to_owned(), ExtensionValue::Object(kind));
    output.insert(
        "extensions".to_owned(),
        extensions_to_value(&object.extensions),
    );
    ExtensionValue::Object(output)
}

fn extensions_to_value(extensions: &ExtensionMap) -> ExtensionValue {
    ExtensionValue::Object(
        extensions
            .iter()
            .map(|(key, value)| (key.as_str().to_owned(), value.clone()))
            .collect(),
    )
}

fn optional_text(value: Option<&str>) -> ExtensionValue {
    value.map_or(ExtensionValue::Null, string)
}

pub(crate) fn string(value: impl AsRef<str>) -> ExtensionValue {
    ExtensionValue::String(value.as_ref().to_owned())
}

pub(crate) fn number(value: String) -> ExtensionValue {
    ExtensionValue::Number(
        JsonNumberToken::new(value).expect("core integer formatting always follows JSON grammar"),
    )
}

fn write_value(value: &ExtensionValue, output: &mut String, pretty: bool, depth: usize) {
    match value {
        ExtensionValue::Null => output.push_str("null"),
        ExtensionValue::Bool(false) => output.push_str("false"),
        ExtensionValue::Bool(true) => output.push_str("true"),
        ExtensionValue::Number(number) => output.push_str(number.as_str()),
        ExtensionValue::String(value) => output.push_str(&crate::validation::json_string(value)),
        ExtensionValue::Array(values) => {
            output.push('[');
            if !values.is_empty() {
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        output.push(',');
                    }
                    if pretty {
                        output.push('\n');
                        indent(output, depth + 1);
                    }
                    write_value(value, output, pretty, depth + 1);
                }
                if pretty {
                    output.push('\n');
                    indent(output, depth);
                }
            }
            output.push(']');
        }
        ExtensionValue::Object(values) => {
            output.push('{');
            if !values.is_empty() {
                for (index, (key, value)) in values.iter().enumerate() {
                    if index != 0 {
                        output.push(',');
                    }
                    if pretty {
                        output.push('\n');
                        indent(output, depth + 1);
                    }
                    output.push_str(&crate::validation::json_string(key));
                    output.push(':');
                    if pretty {
                        output.push(' ');
                    }
                    write_value(value, output, pretty, depth + 1);
                }
                if pretty {
                    output.push('\n');
                    indent(output, depth);
                }
            }
            output.push('}');
        }
    }
}

fn indent(output: &mut String, depth: usize) {
    for _ in 0..depth {
        output.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExtensionValue, sample_chart};

    #[test]
    fn canonical_roundtrip_sorting_and_idempotence() {
        let mut chart = sample_chart();
        chart.objects.reverse();
        chart.timing.reverse();
        let before = chart.clone();
        let first = to_string_canonical(&chart).unwrap();
        assert_eq!(chart, before, "writing must not mutate input arrays");
        let decoded = read_str(&first).unwrap();
        assert_eq!(decoded, decoded_fixture_equivalent(&chart));
        let second = to_string_canonical(&decoded).unwrap();
        assert_eq!(first, second);
        assert!(first.ends_with('\n'));
        assert!(!first.ends_with("\n\n"));
    }

    fn decoded_fixture_equivalent(chart: &Chart) -> Chart {
        // Reading naturally stores canonical array order; tags and maps are
        // already sets/maps in the in-memory model.
        let mut chart = chart.clone();
        chart.objects = chart.canonical_objects().into_iter().cloned().collect();
        chart.timing = chart.canonical_timing().into_iter().cloned().collect();
        if let Some(scroll) = &mut chart.scroll {
            scroll.points = Chart::canonical_scroll_points(scroll)
                .into_iter()
                .cloned()
                .collect();
        }
        chart
    }

    #[test]
    fn extension_ast_preserves_exponents_huge_numbers_and_negative_zero() {
        let mut chart = Chart::default();
        chart.extensions.insert(
            ExtensionKey::new("test:raw").unwrap(),
            ExtensionValue::Array(vec![
                JsonNumberToken::new("18446744073709551617").unwrap().into(),
                JsonNumberToken::new("1e0").unwrap().into(),
                JsonNumberToken::new("1E+999999999999999999999")
                    .unwrap()
                    .into(),
                JsonNumberToken::new("-0").unwrap().into(),
            ]),
        );
        let encoded = to_string_canonical(&chart).unwrap();
        assert!(encoded.contains("18446744073709551617"));
        assert!(encoded.contains("1e0"));
        assert!(encoded.contains("1E+999999999999999999999"));
        assert!(encoded.contains("-0"));
        assert_eq!(read_str(&encoded).unwrap(), chart);
    }

    #[test]
    fn duplicate_and_unknown_fields_fail_at_nested_levels() {
        let valid = to_string_canonical(&Chart::default()).unwrap();
        let duplicate = valid.replacen(
            "\"format\":\"bmir\"",
            "\"format\":\"bmir\",\"format\":\"bmir\"",
            1,
        );
        assert_eq!(
            read_str(&duplicate).unwrap_err().kind,
            ReadErrorKind::DuplicateKey
        );
        let unknown = valid.replacen(
            "\"format\":\"bmir\"",
            "\"format\":\"bmir\",\"mystery\":null",
            1,
        );
        assert_eq!(
            read_str(&unknown).unwrap_err().kind,
            ReadErrorKind::UnknownField
        );
        let nested = valid.replacen(
            "\"extensions\":{},\"format\"",
            "\"extensions\":{\"test:x\":{\"a\":1,\"a\":2}},\"format\"",
            1,
        );
        assert_eq!(
            read_str(&nested).unwrap_err().kind,
            ReadErrorKind::DuplicateKey
        );
    }

    #[test]
    fn duplicate_metadata_tags_fail_at_the_later_array_entry() {
        let canonical = to_string_canonical(&Chart::default()).unwrap();
        for (tags, expected_path) in [
            (r#"["same","same"]"#, "$.metadata.tags[1]"),
            (r#"["same","other","same"]"#, "$.metadata.tags[2]"),
        ] {
            let duplicate = canonical.replacen("\"tags\":[]", &format!("\"tags\":{tags}"), 1);
            let error = read_str(&duplicate).unwrap_err();
            assert_eq!(error.kind, ReadErrorKind::DuplicateTag);
            assert_eq!(error.code(), crate::codes::E_BMIR_TAG);
            assert_eq!(error.path.as_deref(), Some(expected_path));
            let diagnostic = error.diagnostic();
            assert_eq!(diagnostic.source, crate::DiagnosticSource::Codec);
            assert_eq!(diagnostic.code, crate::codes::E_BMIR_TAG);
            assert_eq!(
                diagnostic
                    .location
                    .and_then(|location| location.json_path)
                    .as_deref(),
                Some(expected_path)
            );
        }

        let distinct = canonical.replacen("\"tags\":[]", "\"tags\":[\"other\",\"same\"]", 1);
        assert_eq!(read_str(&distinct).unwrap().metadata.tags.len(), 2);
    }

    #[test]
    fn strict_integer_strings_and_noncanonical_rationals() {
        let canonical = to_string_canonical(&Chart::default()).unwrap();
        let numeric_time = canonical.replace("\"at_us\":\"0\"", "\"at_us\":0");
        assert!(read_str(&numeric_time).is_err());
        let exponent = canonical.replace("\"at_us\":\"0\"", "\"at_us\":\"0e0\"");
        assert!(read_str(&exponent).is_err());
        let reducible = canonical.replace("\"500000/1\"", "\"1000000/2\"");
        assert!(read_str(&reducible).is_err());
        let negative_denominator = canonical.replace("\"500000/1\"", "\"-500000/-1\"");
        assert!(read_str(&negative_denominator).is_err());
    }

    #[test]
    fn version_and_trailing_input_are_checked() {
        let canonical = to_string_canonical(&Chart::default()).unwrap();
        let future = canonical.replace("\"version\":\"1.0\"", "\"version\":\"1.2\"");
        assert_eq!(
            read_str(&future).unwrap_err().kind,
            ReadErrorKind::UnsupportedVersion
        );
        let old_major = canonical.replace("\"version\":\"1.0\"", "\"version\":\"0.9\"");
        assert_eq!(
            read_str(&old_major).unwrap_err().kind,
            ReadErrorKind::UnsupportedVersion
        );
        for noncanonical in ["\"version\":\"01.0\"", "\"version\":\"1.00\""] {
            let modified = canonical.replace("\"version\":\"1.0\"", noncanonical);
            assert_eq!(
                read_str(&modified).unwrap_err().kind,
                ReadErrorKind::Numeric
            );
        }
        assert_eq!(
            read_str(&(canonical + "{}")).unwrap_err().kind,
            ReadErrorKind::TrailingData
        );
    }

    #[test]
    fn kind_fields_are_exact() {
        let canonical = to_string_canonical(&Chart::default()).unwrap();
        let mut chart = Chart::default();
        chart
            .objects
            .push(ChartObject::tap(ObjectId(1), Lane(0), Time(0)));
        let tap = to_string_canonical(&chart).unwrap();
        let with_end = tap.replace(
            "\"kind\":{\"at_us\":\"0\",\"type\":\"tap\"}",
            "\"kind\":{\"at_us\":\"0\",\"end_us\":\"1\",\"type\":\"tap\"}",
        );
        assert_eq!(
            read_str(&with_end).unwrap_err().kind,
            ReadErrorKind::UnknownField
        );
        let unknown = tap.replace("\"type\":\"tap\"", "\"type\":\"slide\"");
        assert!(read_str(&unknown).is_err());
        drop(canonical);
    }

    #[test]
    fn pretty_output_has_same_semantics() {
        let chart = sample_chart();
        let pretty = to_string_pretty(&chart).unwrap();
        assert!(pretty.contains("\n  \""));
        assert_eq!(
            read_str(&pretty).unwrap(),
            decoded_fixture_equivalent(&chart)
        );
    }
}
