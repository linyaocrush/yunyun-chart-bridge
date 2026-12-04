use crate::i18n::{Message, MessageContext};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(super) struct TimingPoint {
    pub(super) ms: f64,
    pub(super) beat_ms: f64,
    pub(super) meter: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Note {
    pub(super) ms: f64,
    pub(super) lane: u8,
    pub(super) end_ms: Option<f64>,
}

pub struct Chart {
    pub(super) name: String,
    pub id: String,
    pub version: String,
    pub has_version: bool,
    pub(super) version_is_song_title: bool,
    pub title: String,
    pub artist: String,
    pub(super) editor: String,
    pub audio: String,
    pub osu_stars: Option<f64>,
    pub overall_difficulty: f64,
    pub(super) cover: Option<String>,
    pub(super) timing: Vec<TimingPoint>,
    pub(super) notes: Vec<Note>,
}

impl Chart {
    pub fn bpm(&self) -> f64 {
        60_000.0 / self.timing[0].beat_ms
    }

    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    pub(super) fn song_title(&self) -> &str {
        if self.version_is_song_title {
            &self.version
        } else {
            &self.title
        }
    }

    pub fn suggested_rating(&self) -> (u8, u8) {
        // OD is a judgement setting. Use it only as a fallback if stars cannot be calculated.
        let stars = self.osu_stars.unwrap_or(self.overall_difficulty);
        let slot = match stars {
            x if x < 2.0 => 1,
            x if x < 4.0 => 3,
            x if x < 6.0 => 4,
            _ => 5,
        };
        (slot, stars.round().clamp(1.0, 20.0) as u8)
    }
}

fn field<'a>(fields: &[&'a str], index: usize) -> Result<&'a str> {
    fields.get(index).copied().message("error.missing_field")
}

fn line_preview(line: &str) -> String {
    match line.char_indices().nth(256) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

pub(super) fn parse_chart(name: String, bytes: &[u8]) -> Result<Option<Chart>> {
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    let mut sections: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header;
        } else {
            sections.entry(section).or_default().push(line);
        }
    }
    let lines = |name| sections.get(name).map_or(&[][..], Vec::as_slice);
    let values = |name| {
        lines(name)
            .iter()
            .filter_map(|line| line.split_once(':'))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect::<HashMap<_, _>>()
    };
    let general = values("General");
    let difficulty = values("Difficulty");
    if general.get("Mode") != Some(&"3")
        || difficulty
            .get("CircleSize")
            .and_then(|v| v.parse::<f64>().ok())
            != Some(4.0)
    {
        return Ok(None);
    }
    let audio = general
        .get("AudioFilename")
        .filter(|s| !s.is_empty())
        .message("error.missing_audio_filename")?;
    let metadata = values("Metadata");
    let meta = |key| metadata.get(key).copied().filter(|s| !s.is_empty());
    let id = match meta("BeatmapID")
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|id| *id > 0)
    {
        Some(id) => format!("osu-{id}"),
        None => {
            let digest = Sha256::digest(bytes);
            let prefix =
                u64::from_be_bytes(digest[..8].try_into().expect("SHA-256 digest has 32 bytes"));
            format!("osu-{prefix:016x}")
        }
    };
    let cover = lines("Events").iter().find_map(|line| {
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(line.as_bytes());
        let row = reader.records().next()?.ok()?;
        (row.get(0)?.trim() == "0")
            .then(|| row.get(2).map(str::to_owned))
            .flatten()
    });

    let mut timing = Vec::new();
    for line in lines("TimingPoints") {
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        if fields.get(6).is_some_and(|v| *v != "1") {
            continue;
        }
        let ms: f64 = field(&fields, 0)?.parse()?;
        let beat_ms: f64 = field(&fields, 1)?.parse()?;
        let meter: u32 = fields.get(2).unwrap_or(&"4").parse()?;
        ensure!(
            ms.is_finite()
                && beat_ms > 0.0
                && (60_000.0 / beat_ms).is_finite()
                && beat_ms.is_finite()
                && meter > 0,
            Message::new("error.invalid_tempo").arg("line", line_preview(line))
        );
        timing.push(TimingPoint { ms, beat_ms, meter });
    }
    timing.sort_by(|a, b| a.ms.total_cmp(&b.ms));
    timing.dedup_by(|later, earlier| {
        if later.ms == earlier.ms {
            *earlier = *later;
            true
        } else {
            false
        }
    });

    let mut notes = Vec::new();
    for line in lines("HitObjects") {
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        let x: i32 = field(&fields, 0)?.parse()?;
        let ms = f64::from(field(&fields, 2)?.parse::<i32>()?);
        let kind: u32 = field(&fields, 3)?.parse()?;
        let end_ms = if kind & 128 != 0 {
            let end = f64::from(
                field(&fields, 5)?
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .parse::<i32>()?,
            );
            ensure!(
                end > ms,
                Message::new("error.invalid_hold").arg("line", line_preview(line))
            );
            Some(end)
        } else {
            ensure!(
                kind & 1 != 0,
                Message::new("error.unsupported_object").arg("kind", kind)
            );
            None
        };
        notes.push(Note {
            ms,
            lane: (x.clamp(0, 511) / 128) as u8 + 2,
            end_ms,
        });
    }
    ensure!(
        !timing.is_empty() && !notes.is_empty(),
        Message::new("error.missing_timing_notes")
    );
    notes.sort_by(|a, b| a.ms.total_cmp(&b.ms).then(a.lane.cmp(&b.lane)));
    // Normalise legacy line endings before handing the original map to the osu! decoder.
    let osu_stars = rosu_pp::Beatmap::from_bytes(text.replace('\r', "").as_bytes())
        .ok()
        .and_then(|map| rosu_pp::Difficulty::new().checked_calculate(&map).ok())
        .map(|attributes| attributes.stars())
        .filter(|stars| stars.is_finite() && *stars >= 0.0);
    let overall_difficulty = difficulty
        .get("OverallDifficulty")
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(5.0)
        .clamp(0.0, 10.0);
    Ok(Some(Chart {
        id,
        version: meta("Version").unwrap_or("未命名谱面").to_owned(),
        has_version: meta("Version").is_some(),
        version_is_song_title: false,
        title: meta("Title")
            .or_else(|| meta("TitleUnicode"))
            .unwrap_or("Untitled")
            .to_owned(),
        artist: meta("Artist")
            .or_else(|| meta("ArtistUnicode"))
            .unwrap_or("Unknown")
            .to_owned(),
        editor: meta("Creator").unwrap_or("Unknown").to_owned(),
        audio: (*audio).to_owned(),
        osu_stars,
        overall_difficulty,
        cover,
        timing,
        notes,
        name,
    }))
}
