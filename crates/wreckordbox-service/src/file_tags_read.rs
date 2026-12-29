//! Pure audio tag reader using `lofty`: reads every raw frame/field and builds
//! an interpreted summary with frame provenance.
//!
//! Covered formats:
//! - `ID3v2` in MP3, AIFF, WAV, and FLAC (when present)
//! - RIFF INFO in WAV (when present)
//! - Vorbis comments in FLAC, Ogg Vorbis, and Ogg Opus
//! - MP4/M4A `ilst` atoms
//!
//! Strictly read-only: files are opened read-only and never modified.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType};
use lofty::id3::v2::{Frame, Id3v2Tag};
use lofty::iff::wav::RiffInfoList;
use lofty::mp4::{AtomData, AtomIdent, Ilst, Mp4File};
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisComments, VorbisFile};
use lofty::picture::Picture;
use lofty::tag::TagExt;
use serde::{Deserialize, Serialize};

/// One raw tag frame or field as found in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawFrame {
    /// Tag container, e.g. `"ID3v2"`, `"Vorbis"`, `"MP4"`, `"RIFF INFO"`.
    pub container: String,
    /// Frame or field identifier, e.g. `"TIT2"`, `"TXXX"`, `"UFID"`, `"ISRC"`, `"©nam"`.
    pub id: String,
    /// Description where the format defines one (e.g. TXXX/WXXX/COMM description,
    /// UFID owner, APIC type/description, MP4 freeform namespace).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Decoded text value, or a summary of binary data (never raw bytes dumped).
    pub value: String,
    /// True when `value` summarises binary data rather than decoded text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
}

/// One interpreted field together with the tag frame(s) it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldValue<T> {
    pub value: T,
    /// Tag frame or property this value came from, e.g. `"ID3v2 TIT2"`, `"Vorbis ISRC"`.
    pub from: String,
}

/// Summary of embedded artwork in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtworkSummary {
    pub present: bool,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// A shop identifier extracted from tags or the original file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShopIdentifier {
    /// Shop name, e.g. `"beatport"`, `"bandcamp"`.
    pub shop: String,
    /// Identifier kind, e.g. `"track_id"`, `"url"`.
    pub kind: String,
    pub value: String,
    /// Where it came from, e.g. `"ID3v2 UFID (http://www.beatport.com)"`, `"filename prefix"`.
    pub from: String,
}

/// Interpreted summary of track metadata read from the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagSummary {
    pub title: Option<FieldValue<String>>,
    pub artists: Option<FieldValue<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remixers: Option<FieldValue<Vec<String>>>,
    pub album: Option<FieldValue<String>>,
    pub label: Option<FieldValue<String>>,
    pub catalogue_number: Option<FieldValue<String>>,
    pub genre: Option<FieldValue<String>>,
    pub isrc: Option<FieldValue<String>>,
    pub release_date: Option<FieldValue<String>>,
    pub original_release_date: Option<FieldValue<String>>,
    pub key: Option<FieldValue<String>>,
    pub bpm: Option<FieldValue<String>>,
    pub comment: Option<FieldValue<String>>,
    pub duration_seconds: Option<FieldValue<f64>>,
    pub artwork: ArtworkSummary,
    pub shop_ids: Vec<ShopIdentifier>,
}

/// Result of reading one audio file's tags.
#[derive(Debug, Clone)]
pub struct ReadResult {
    pub format: String,
    pub tag_formats: Vec<String>,
    pub summary: TagSummary,
    pub raw: Vec<RawFrame>,
}

/// Reads all tags and audio duration from `readable_path`, using `original_name_path`
/// (which may differ only when reading from an offline copy, though offline copies keep
/// the same file name) for filename-based shop identifier extraction.
pub fn read_file(readable_path: &Path, original_name_path: &Path) -> Result<ReadResult, String> {
    let open = || {
        File::open(readable_path)
            .map_err(|e| format!("cannot open {}: {e}", readable_path.display()))
    };
    let failed = |e: lofty::error::LoftyError| {
        format!("cannot read tags of {}: {e}", readable_path.display())
    };
    let options = ParseOptions::new()
        .parsing_mode(ParsingMode::Relaxed)
        .read_properties(true);

    let probed = lofty::probe::Probe::new(BufReader::new(open()?))
        .guess_file_type()
        .map_err(|e| failed(e.into()))?;
    let kind = probed.file_type();

    let mut raw = Vec::new();
    let mut tag_formats = Vec::new();
    let mut artwork_items = Vec::new();
    let mut artwork_from: Option<String> = None;

    let (format, duration_secs) = match kind {
        Some(FileType::Mpeg) => {
            let file = lofty::mpeg::MpegFile::read_from(&mut open()?, options).map_err(failed)?;
            if let Some(tag) = file.id3v2() {
                tag_formats.push(id3v2_version_label(tag));
                collect_id3v2(tag, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            (
                "mp3".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Aiff) => {
            let file =
                lofty::iff::aiff::AiffFile::read_from(&mut open()?, options).map_err(failed)?;
            if let Some(tag) = file.id3v2() {
                tag_formats.push(id3v2_version_label(tag));
                collect_id3v2(tag, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            (
                "aiff".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Wav) => {
            let file =
                lofty::iff::wav::WavFile::read_from(&mut open()?, options).map_err(failed)?;
            if let Some(tag) = file.id3v2() {
                tag_formats.push(id3v2_version_label(tag));
                collect_id3v2(tag, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            if let Some(riff) = file.riff_info() {
                if !riff.is_empty() {
                    tag_formats.push("RIFF INFO".to_owned());
                    collect_riff_info(riff, &mut raw);
                }
            }
            (
                "wav".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Flac) => {
            let file = lofty::flac::FlacFile::read_from(&mut open()?, options).map_err(failed)?;
            if let Some(comments) = file.vorbis_comments() {
                if comments.items().next().is_some() || !comments.pictures().is_empty() {
                    tag_formats.push("VorbisComments".to_owned());
                    collect_vorbis(comments, &mut raw, &mut artwork_items, &mut artwork_from);
                }
            }
            for (pic, _) in file.pictures() {
                record_picture(
                    "FLAC",
                    "METADATA_BLOCK_PICTURE",
                    pic,
                    &mut raw,
                    &mut artwork_items,
                    &mut artwork_from,
                );
            }
            if let Some(tag) = file.id3v2() {
                tag_formats.push(id3v2_version_label(tag));
                collect_id3v2(tag, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            (
                "flac".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Vorbis) => {
            let file = VorbisFile::read_from(&mut open()?, options).map_err(failed)?;
            let comments = file.vorbis_comments();
            if comments.items().next().is_some() || !comments.pictures().is_empty() {
                tag_formats.push("VorbisComments".to_owned());
                collect_vorbis(comments, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            (
                "ogg_vorbis".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Opus) => {
            let file = OpusFile::read_from(&mut open()?, options).map_err(failed)?;
            let comments = file.vorbis_comments();
            if comments.items().next().is_some() || !comments.pictures().is_empty() {
                tag_formats.push("VorbisComments".to_owned());
                collect_vorbis(comments, &mut raw, &mut artwork_items, &mut artwork_from);
            }
            (
                "ogg_opus".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(FileType::Mp4) => {
            let file = Mp4File::read_from(&mut open()?, options).map_err(failed)?;
            if let Some(ilst) = file.ilst() {
                if !ilst.is_empty() {
                    tag_formats.push("MP4".to_owned());
                    collect_mp4(ilst, &mut raw, &mut artwork_items, &mut artwork_from);
                }
            }
            (
                "mp4".to_owned(),
                duration_or_none(file.properties().duration()),
            )
        }
        Some(other) => {
            return Err(format!("unsupported audio format: {other:?}"));
        }
        None => {
            return Err(format!(
                "unrecognised audio format: {}",
                readable_path.display()
            ));
        }
    };

    let artwork = ArtworkSummary {
        present: !artwork_items.is_empty(),
        count: artwork_items.len(),
        from: artwork_from,
        items: artwork_items,
    };

    let summary = build_summary(&raw, duration_secs, artwork, original_name_path);

    Ok(ReadResult {
        format,
        tag_formats,
        summary,
        raw,
    })
}

fn duration_or_none(d: std::time::Duration) -> Option<f64> {
    let secs = d.as_secs_f64();
    if secs > 0.0 {
        Some((secs * 100.0).round() / 100.0)
    } else {
        None
    }
}

fn id3v2_version_label(tag: &Id3v2Tag) -> String {
    match tag.original_version() {
        lofty::id3::v2::Id3v2Version::V2 => "ID3v2.2".to_owned(),
        lofty::id3::v2::Id3v2Version::V3 => "ID3v2.3".to_owned(),
        lofty::id3::v2::Id3v2Version::V4 => "ID3v2.4".to_owned(),
    }
}

fn non_empty(s: &str) -> Option<String> {
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn picture_mime(pic: &Picture) -> String {
    pic.mime_type().map_or_else(
        || "application/octet-stream".to_owned(),
        ToString::to_string,
    )
}

fn record_picture(
    container: &str,
    id: &str,
    pic: &Picture,
    raw: &mut Vec<RawFrame>,
    artwork_items: &mut Vec<String>,
    artwork_from: &mut Option<String>,
) {
    let mime = picture_mime(pic);
    let size = pic.data().len();
    let pic_type = format!("{:?}", pic.pic_type());
    let desc = match pic.description().and_then(non_empty) {
        Some(d) => format!("{pic_type}: {d}"),
        None => pic_type,
    };
    raw.push(RawFrame {
        container: container.to_owned(),
        id: id.to_owned(),
        description: Some(desc),
        value: format!("[binary: {mime}, {size} bytes]"),
        binary: true,
    });
    artwork_items.push(format!("{mime} ({size} bytes)"));
    if artwork_from.is_none() {
        *artwork_from = Some(format!("{container} {id}"));
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per ID3v2 frame variant")]
fn collect_id3v2(
    tag: &Id3v2Tag,
    raw: &mut Vec<RawFrame>,
    artwork_items: &mut Vec<String>,
    artwork_from: &mut Option<String>,
) {
    for frame in tag {
        let id = frame.id().as_str().to_owned();
        match frame {
            Frame::Text(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: f.value.clone(),
                    binary: false,
                });
            }
            Frame::UserText(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: non_empty(&f.description),
                    value: f.content.clone(),
                    binary: false,
                });
            }
            Frame::Url(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: f.url().to_owned(),
                    binary: false,
                });
            }
            Frame::UserUrl(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: non_empty(&f.description),
                    value: f.content.clone(),
                    binary: false,
                });
            }
            Frame::Comment(f) => {
                let lang = String::from_utf8_lossy(&f.language).into_owned();
                let desc = match non_empty(&f.description) {
                    Some(d) => Some(format!("{lang}: {d}")),
                    None => non_empty(&lang),
                };
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: desc,
                    value: f.content.clone(),
                    binary: false,
                });
            }
            Frame::UnsynchronizedText(f) => {
                let lang = String::from_utf8_lossy(&f.language).into_owned();
                let desc = match non_empty(&f.description) {
                    Some(d) => Some(format!("{lang}: {d}")),
                    None => non_empty(&lang),
                };
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: desc,
                    value: f.content.clone(),
                    binary: false,
                });
            }
            Frame::UniqueFileIdentifier(f) => {
                let (value, binary) = match std::str::from_utf8(&f.identifier) {
                    Ok(s) if !s.is_empty() && s.chars().all(|c| !c.is_control()) => {
                        (s.to_owned(), false)
                    }
                    _ => (format!("[binary: {} bytes]", f.identifier.len()), true),
                };
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: non_empty(&f.owner),
                    value,
                    binary,
                });
            }
            Frame::Picture(f) => {
                record_picture("ID3v2", &id, &f.picture, raw, artwork_items, artwork_from);
            }
            Frame::Private(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: non_empty(&f.owner),
                    value: format!("[binary: {} bytes]", f.private_data.len()),
                    binary: true,
                });
            }
            Frame::Popularimeter(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: non_empty(&f.email),
                    value: format!("rating={}, counter={}", f.rating, f.counter),
                    binary: false,
                });
            }
            Frame::KeyValue(f) => {
                let pairs: Vec<String> = f
                    .key_value_pairs
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect();
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: pairs.join("; "),
                    binary: false,
                });
            }
            Frame::Binary(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: format!("[binary: {} bytes]", f.data.len()),
                    binary: true,
                });
            }
            Frame::Timestamp(f) => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: f.timestamp.to_string(),
                    binary: false,
                });
            }
            _ => {
                raw.push(RawFrame {
                    container: "ID3v2".to_owned(),
                    id,
                    description: None,
                    value: "[binary: structured frame]".to_owned(),
                    binary: true,
                });
            }
        }
    }
}

fn collect_riff_info(riff: &RiffInfoList, raw: &mut Vec<RawFrame>) {
    for (key, val) in riff {
        raw.push(RawFrame {
            container: "RIFF INFO".to_owned(),
            id: key.to_owned(),
            description: None,
            value: val.to_owned(),
            binary: false,
        });
    }
}

fn collect_vorbis(
    comments: &VorbisComments,
    raw: &mut Vec<RawFrame>,
    artwork_items: &mut Vec<String>,
    artwork_from: &mut Option<String>,
) {
    for (key, val) in comments.items() {
        raw.push(RawFrame {
            container: "Vorbis".to_owned(),
            id: key.to_owned(),
            description: None,
            value: val.to_owned(),
            binary: false,
        });
    }
    for (pic, _) in comments.pictures() {
        record_picture(
            "Vorbis",
            "METADATA_BLOCK_PICTURE",
            pic,
            raw,
            artwork_items,
            artwork_from,
        );
    }
}

fn format_fourcc(bytes: [u8; 4]) -> String {
    bytes
        .into_iter()
        .map(|b| {
            if b == 0xa9 {
                '©'
            } else if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect()
}

fn collect_mp4(
    ilst: &Ilst,
    raw: &mut Vec<RawFrame>,
    artwork_items: &mut Vec<String>,
    artwork_from: &mut Option<String>,
) {
    for atom in ilst {
        let (id, description) = match atom.ident() {
            AtomIdent::Fourcc(fourcc) => (format_fourcc(*fourcc), None),
            AtomIdent::Freeform { mean, name } => (format!("----:{mean}:{name}"), non_empty(mean)),
        };
        for data in atom.data() {
            match data {
                AtomData::UTF8(s) | AtomData::UTF16(s) => {
                    raw.push(RawFrame {
                        container: "MP4".to_owned(),
                        id: id.clone(),
                        description: description.clone(),
                        value: s.clone(),
                        binary: false,
                    });
                }
                AtomData::SignedInteger(n) => {
                    raw.push(RawFrame {
                        container: "MP4".to_owned(),
                        id: id.clone(),
                        description: description.clone(),
                        value: n.to_string(),
                        binary: false,
                    });
                }
                AtomData::UnsignedInteger(n) => {
                    raw.push(RawFrame {
                        container: "MP4".to_owned(),
                        id: id.clone(),
                        description: description.clone(),
                        value: n.to_string(),
                        binary: false,
                    });
                }
                AtomData::Bool(b) => {
                    raw.push(RawFrame {
                        container: "MP4".to_owned(),
                        id: id.clone(),
                        description: description.clone(),
                        value: b.to_string(),
                        binary: false,
                    });
                }
                AtomData::Picture(pic) => {
                    record_picture("MP4", &id, pic, raw, artwork_items, artwork_from);
                }
                AtomData::Unknown { code, data } => {
                    raw.push(RawFrame {
                        container: "MP4".to_owned(),
                        id: id.clone(),
                        description: description.clone(),
                        value: format!("[binary: type {code:?}, {} bytes]", data.len()),
                        binary: true,
                    });
                }
            }
        }
    }
}

fn frame_label(f: &RawFrame) -> String {
    match &f.description {
        Some(desc) if f.id == "TXXX" || f.id == "WXXX" || f.id == "UFID" => {
            format!("{} {} ({desc})", f.container, f.id)
        }
        _ => format!("{} {}", f.container, f.id),
    }
}

fn find_text<'a>(
    raw: &'a [RawFrame],
    predicates: &[fn(&RawFrame) -> bool],
) -> Option<FieldValue<String>> {
    for pred in predicates {
        for frame in raw {
            if !frame.binary && pred(frame) {
                if let Some(val) = non_empty(&frame.value) {
                    return Some(FieldValue {
                        value: val,
                        from: frame_label(frame),
                    });
                }
            }
        }
    }
    None
}

fn find_all_texts(
    raw: &[RawFrame],
    predicates: &[fn(&RawFrame) -> bool],
) -> Option<FieldValue<Vec<String>>> {
    for pred in predicates {
        let mut values = Vec::new();
        let mut from = None;
        for frame in raw {
            if !frame.binary && pred(frame) {
                if let Some(val) = non_empty(&frame.value) {
                    if from.is_none() {
                        from = Some(frame_label(frame));
                    }
                    values.push(val);
                }
            }
        }
        if !values.is_empty() {
            return Some(FieldValue {
                value: values,
                from: from.unwrap_or_default(),
            });
        }
    }
    None
}

fn is_id3(f: &RawFrame, id: &str) -> bool {
    f.container == "ID3v2" && f.id == id
}

fn is_txxx(f: &RawFrame, names: &[&str]) -> bool {
    f.container == "ID3v2"
        && f.id == "TXXX"
        && f.description
            .as_deref()
            .is_some_and(|d| names.iter().any(|n| d.eq_ignore_ascii_case(n)))
}

fn is_vorbis(f: &RawFrame, names: &[&str]) -> bool {
    f.container == "Vorbis" && names.iter().any(|n| f.id.eq_ignore_ascii_case(n))
}

fn is_mp4(f: &RawFrame, id: &str) -> bool {
    f.container == "MP4" && f.id == id
}

fn is_mp4_freeform(f: &RawFrame, names: &[&str]) -> bool {
    if f.container != "MP4" {
        return false;
    }
    let Some(suffix) = f.id.rsplit(':').next() else {
        return false;
    };
    f.id.starts_with("----:") && names.iter().any(|n| suffix.eq_ignore_ascii_case(n))
}

fn is_riff(f: &RawFrame, id: &str) -> bool {
    f.container == "RIFF INFO" && f.id == id
}

fn build_summary(
    raw: &[RawFrame],
    duration_secs: Option<f64>,
    artwork: ArtworkSummary,
    original_name_path: &Path,
) -> TagSummary {
    let title = find_text(
        raw,
        &[
            |f| is_id3(f, "TIT2"),
            |f| is_vorbis(f, &["TITLE"]),
            |f| is_mp4(f, "©nam"),
            |f| is_riff(f, "INAM"),
        ],
    );

    let artists = find_all_texts(
        raw,
        &[
            |f| is_id3(f, "TPE1"),
            |f| is_vorbis(f, &["ARTIST"]),
            |f| is_mp4(f, "©ART"),
            |f| is_riff(f, "IART"),
            |f| is_id3(f, "TPE2"),
            |f| is_vorbis(f, &["ALBUMARTIST"]),
            |f| is_mp4(f, "aART"),
        ],
    );

    let remixers = find_all_texts(
        raw,
        &[
            |f| is_id3(f, "TPE4"),
            |f| is_vorbis(f, &["REMIXER"]),
            |f| is_mp4_freeform(f, &["REMIXER"]),
        ],
    );

    let album = find_text(
        raw,
        &[
            |f| is_id3(f, "TALB"),
            |f| is_vorbis(f, &["ALBUM"]),
            |f| is_mp4(f, "©alb"),
            |f| is_riff(f, "IPRD"),
        ],
    );

    let label = find_text(
        raw,
        &[
            |f| is_id3(f, "TPUB"),
            |f| is_txxx(f, &["LABEL", "PUBLISHER", "ORGANIZATION"]),
            |f| is_vorbis(f, &["LABEL", "PUBLISHER", "ORGANIZATION"]),
            |f| is_mp4_freeform(f, &["LABEL", "PUBLISHER"]),
        ],
    );

    let catalogue_number = find_text(
        raw,
        &[
            |f| is_txxx(f, &["CATALOGNUMBER", "CATALOG", "CATALOGID", "CATNO"]),
            |f| is_vorbis(f, &["CATALOGNUMBER", "CATALOG", "CATALOGID", "CATNO"]),
            |f| is_mp4_freeform(f, &["CATALOGNUMBER", "CATALOG", "CATALOGID", "CATNO"]),
        ],
    );

    let genre = find_text(
        raw,
        &[
            |f| is_id3(f, "TCON"),
            |f| is_vorbis(f, &["GENRE"]),
            |f| is_mp4(f, "©gen") || is_mp4(f, "gnre"),
            |f| is_riff(f, "IGNR"),
        ],
    );

    let isrc = find_text(
        raw,
        &[
            |f| is_id3(f, "TSRC"),
            |f| is_txxx(f, &["ISRC"]),
            |f| is_vorbis(f, &["ISRC"]),
            |f| is_mp4_freeform(f, &["ISRC"]),
        ],
    );

    let original_release_date = find_text(
        raw,
        &[
            |f| is_id3(f, "TDOR"),
            |f| is_id3(f, "TORY"),
            |f| is_txxx(f, &["ORIGINALDATE", "ORIGINALYEAR", "ORIGINALRELEASEDATE"]),
            |f| is_vorbis(f, &["ORIGINALDATE", "ORIGINALYEAR", "ORIGINALRELEASEDATE"]),
            |f| is_mp4_freeform(f, &["ORIGINALDATE", "ORIGINALYEAR", "ORIGINALRELEASEDATE"]),
        ],
    );

    let release_date = build_release_date(raw);

    let key = find_text(
        raw,
        &[
            |f| is_id3(f, "TKEY"),
            |f| is_txxx(f, &["INITIALKEY", "KEY"]),
            |f| is_vorbis(f, &["INITIALKEY", "KEY"]),
            |f| is_mp4_freeform(f, &["INITIALKEY", "KEY"]),
        ],
    );

    let bpm = find_text(
        raw,
        &[
            |f| is_id3(f, "TBPM"),
            |f| is_txxx(f, &["BPM", "FBPM"]),
            |f| is_vorbis(f, &["BPM", "TBPM"]),
            |f| is_mp4(f, "tmpo"),
            |f| is_mp4_freeform(f, &["BPM"]),
        ],
    );

    let comment = find_text(
        raw,
        &[
            |f| is_id3(f, "COMM"),
            |f| is_vorbis(f, &["COMMENT", "DESCRIPTION"]),
            |f| is_mp4(f, "©cmt"),
            |f| is_riff(f, "ICMT"),
        ],
    );

    let duration_seconds = duration_secs.map(|value| FieldValue {
        value,
        from: "file properties".to_owned(),
    });

    let shop_ids = extract_shop_ids(raw, original_name_path);

    TagSummary {
        title,
        artists,
        remixers,
        album,
        label,
        catalogue_number,
        genre,
        isrc,
        release_date,
        original_release_date,
        key,
        bpm,
        comment,
        duration_seconds,
        artwork,
        shop_ids,
    }
}

/// Release date, combining ID3v2.3 `TYER` + `TDAT` when both are present.
fn build_release_date(raw: &[RawFrame]) -> Option<FieldValue<String>> {
    if let Some(found) = find_text(raw, &[|f| is_id3(f, "TDRL"), |f| is_id3(f, "TDRC")]) {
        return Some(found);
    }
    if let Some(tyer) = find_text(raw, &[|f| is_id3(f, "TYER")]) {
        if let Some(tdat) = find_text(raw, &[|f| is_id3(f, "TDAT")]) {
            // ID3v2.3 TDAT is DDMM.
            if tdat.value.len() == 4 && tdat.value.chars().all(|c| c.is_ascii_digit()) {
                let day = &tdat.value[0..2];
                let month = &tdat.value[2..4];
                return Some(FieldValue {
                    value: format!("{}-{month}-{day}", tyer.value),
                    from: "ID3v2 TYER+TDAT".to_owned(),
                });
            }
        }
        return Some(tyer);
    }
    find_text(
        raw,
        &[
            |f| is_txxx(f, &["RELEASEDATE", "DATE"]),
            |f| is_vorbis(f, &["RELEASEDATE", "DATE", "YEAR"]),
            |f| is_mp4(f, "©day"),
            |f| is_mp4_freeform(f, &["RELEASEDATE"]),
            |f| is_riff(f, "ICRD"),
        ],
    )
}

fn extract_shop_ids(raw: &[RawFrame], original_name_path: &Path) -> Vec<ShopIdentifier> {
    let mut found = Vec::new();

    for frame in raw {
        if frame.binary {
            continue;
        }
        // 1. Beatport UFID
        if frame.container == "ID3v2"
            && frame.id == "UFID"
            && frame
                .description
                .as_deref()
                .is_some_and(|d| d.to_ascii_lowercase().contains("beatport"))
        {
            if let Some(val) = non_empty(&frame.value) {
                push_unique(
                    &mut found,
                    ShopIdentifier {
                        shop: "beatport".to_owned(),
                        kind: "track_id".to_owned(),
                        value: val,
                        from: frame_label(frame),
                    },
                );
            }
        }

        // 2. Explicit Beatport track id tag (TXXX / Vorbis / MP4 freeform)
        if is_txxx(frame, &["BEATPORT_TRACK_ID", "BEATPORT_ID", "BEATPORT"])
            || is_vorbis(frame, &["BEATPORT_TRACK_ID", "BEATPORT_ID"])
            || is_mp4_freeform(frame, &["BEATPORT_TRACK_ID", "BEATPORT_ID"])
        {
            if let Some(val) = non_empty(&frame.value) {
                push_unique(
                    &mut found,
                    ShopIdentifier {
                        shop: "beatport".to_owned(),
                        kind: "track_id".to_owned(),
                        value: val,
                        from: frame_label(frame),
                    },
                );
            }
        }

        // 3. Beatport URL in WOAF / WXXX / URL / COMM / Vorbis / MP4
        if let Some(id) = beatport_id_from_url(&frame.value) {
            push_unique(
                &mut found,
                ShopIdentifier {
                    shop: "beatport".to_owned(),
                    kind: "track_id".to_owned(),
                    value: id,
                    from: frame_label(frame),
                },
            );
        }

        // 4. Bandcamp URL in COMM / WXXX / WOAF / COMMENT / ©cmt
        if let Some(url) = bandcamp_url_from_text(&frame.value) {
            push_unique(
                &mut found,
                ShopIdentifier {
                    shop: "bandcamp".to_owned(),
                    kind: "url".to_owned(),
                    value: url,
                    from: frame_label(frame),
                },
            );
        }
    }

    // 5. Numeric Beatport filename prefix: e.g. `12345678_Track_Name_Original_Mix.aiff`
    if let Some(stem) = original_name_path.file_stem().and_then(|s| s.to_str()) {
        if let Some((prefix, rest)) = stem.split_once('_') {
            if !rest.is_empty()
                && (5..=12).contains(&prefix.len())
                && prefix.bytes().all(|b| b.is_ascii_digit())
            {
                push_unique(
                    &mut found,
                    ShopIdentifier {
                        shop: "beatport".to_owned(),
                        kind: "track_id".to_owned(),
                        value: prefix.to_owned(),
                        from: "filename prefix".to_owned(),
                    },
                );
            }
        }
    }

    found
}

fn push_unique(list: &mut Vec<ShopIdentifier>, item: ShopIdentifier) {
    if !list.contains(&item) {
        list.push(item);
    }
}

/// Extracts a Beatport numeric track id from a URL such as
/// `https://www.beatport.com/track/some-slug/12345678` or
/// `http://www.beatport.com/track/12345678`.
fn beatport_id_from_url(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let idx = lower.find("beatport.com/track/")?;
    let after = &text[idx + "beatport.com/track/".len()..];
    // Trim query/fragment/whitespace
    let path = after
        .split(['?', '#', ' ', '\t', '\r', '\n', ')', ']', '"', '\''])
        .next()?;
    let last_segment = path.trim_end_matches('/').rsplit('/').next()?;
    if !last_segment.is_empty() && last_segment.bytes().all(|b| b.is_ascii_digit()) {
        Some(last_segment.to_owned())
    } else {
        None
    }
}

/// Extracts a `https://...bandcamp.com...` URL from text such as a comment tag.
fn bandcamp_url_from_text(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';'
            )
        });
        let lower = cleaned.to_ascii_lowercase();
        if (lower.starts_with("https://") || lower.starts_with("http://"))
            && lower.contains("bandcamp.com")
        {
            return Some(cleaned.trim_end_matches('.').to_owned());
        }
    }
    None
}
