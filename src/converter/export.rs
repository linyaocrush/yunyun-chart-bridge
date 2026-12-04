use super::{
    DIFFICULTIES, LEVELS, Options,
    audio::AudioCache,
    chart::Chart,
    extension,
    project::Source,
    resource::{MAX_AUDIO_BYTES, MAX_COVER_BYTES, MAX_MANIFEST_BYTES, read_limited},
    schema::{
        AUDIO_FILENAME, BpmEvent, HoldNote, Level, MUSIC_PATH, SingleNote, SongLevel, SongManifest,
        TimeSignature,
    },
};
use crate::i18n::{Message, MessageContext};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    path::{Component, Path, PathBuf},
};

const TICKS_PER_BEAT: f64 = 480.0;

pub(super) fn workspace_output(path: &Path, workspace: &Path) -> Result<PathBuf> {
    ensure!(
        !path.components().any(|part| part == Component::ParentDir),
        Message::new("error.parent_output")
    );
    let workspace = workspace.canonicalize()?;
    let output = workspace.join(path);
    for ancestor in output.ancestors() {
        match ancestor.canonicalize() {
            Ok(existing) => {
                ensure!(
                    existing.starts_with(&workspace),
                    Message::new("error.outside_workspace")
                );
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // A dangling link is not a missing directory: create_dir_all could follow
                // it and create directories outside the workspace before the final check.
                match ancestor.symlink_metadata() {
                    Ok(_) => return Err(Message::new("error.invalid_output").into()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                ensure!(
                    ancestor.file_name().is_some(),
                    Message::new("error.invalid_output")
                );
            }
            Err(err) => return Err(err.into()),
        }
    }
    fs::create_dir_all(&output)?;
    let output = output.canonicalize()?;
    ensure!(
        output.starts_with(&workspace),
        Message::new("error.outside_workspace")
    );
    Ok(output)
}

pub(super) fn make_level<'a>(chart: &'a Chart, options: &Options) -> Result<Level<'a>> {
    let first = chart.timing[0];
    let start = chart.notes[0].ms;
    let origin = if start < first.ms {
        first.ms - ((first.ms - start) / first.beat_ms).ceil() * first.beat_ms
    } else {
        first.ms
    };
    let tick_delta = |ms: f64, beat_ms: f64| -> Result<i64> {
        let tick = (ms * TICKS_PER_BEAT / beat_ms).round_ties_even();
        ensure!(
            tick.is_finite() && tick.abs() <= f64::from(i32::MAX),
            Message::new("error.tick_range")
        );
        Ok(tick as i64)
    };
    let mut segments = vec![(0, origin, first.beat_ms)];
    let mut tempos = BTreeMap::from([(0, 60_000.0 / first.beat_ms)]);
    let mut signatures = BTreeMap::from([(0, first.meter)]);
    let mut meter = first.meter;
    for &point in &chart.timing[1..] {
        let (tick, ms, beat) = segments[segments.len() - 1];
        let event_tick = tick + tick_delta(point.ms - ms, beat)?.max(0);
        ensure!(
            event_tick <= i64::from(i32::MAX),
            Message::new("error.tempo_range")
        );
        if point.meter != meter {
            signatures.insert(event_tick, point.meter);
            meter = point.meter;
        }
        if point.beat_ms != beat {
            // Start the next segment at the time represented by its rounded tick.
            let next = (
                event_tick,
                ms + (event_tick - tick) as f64 * beat / TICKS_PER_BEAT,
                point.beat_ms,
            );
            if event_tick == tick {
                *segments.last_mut().unwrap() = next;
            } else {
                segments.push(next);
            }
            tempos.insert(event_tick, 60_000.0 / point.beat_ms);
        }
    }
    let to_tick = |ms: f64| -> Result<i64> {
        let index = segments
            .partition_point(|&(_, time, _)| time <= ms)
            .saturating_sub(1);
        let (tick, time, beat) = segments[index];
        let tick = tick + tick_delta(ms - time, beat)?;
        ensure!(
            (0..=i64::from(i32::MAX)).contains(&tick),
            Message::new("error.note_range")
        );
        Ok(tick)
    };
    let mut singles = Vec::new();
    let mut holds = Vec::new();
    for note in &chart.notes {
        let tick = to_tick(note.ms)?;
        if let Some(end) = note.end_ms {
            let duration = (to_tick(end)? - tick).max(1);
            ensure!(
                tick + duration <= i64::from(i32::MAX),
                Message::new("error.note_range")
            );
            holds.push(HoldNote {
                tick,
                lane: note.lane,
                kind: 0,
                duration,
            });
        } else {
            singles.push(SingleNote {
                tick,
                lane: note.lane,
                kind: 0,
            });
        }
    }
    let signature = |tick, numerator| TimeSignature {
        tick,
        numerator,
        denominator: 4,
    };
    let score_offset = (origin + options.offset_ms) / 1000.0;
    ensure!(
        score_offset.is_finite(),
        Message::new("error.invalid_offset")
    );
    Ok(Level {
        version: 1,
        music_info_name: &chart.id,
        level: options.level.unwrap_or_else(|| chart.suggested_rating().0),
        music_path: MUSIC_PATH,
        score_offset,
        init_bpm: BpmEvent {
            tick: 0,
            bpm: tempos[&0],
        },
        init_time_signature: signature(0, signatures[&0]),
        bpm_change_events: tempos
            .iter()
            .skip(1)
            .map(|(&tick, &bpm)| BpmEvent { tick, bpm })
            .collect(),
        time_signature: signatures
            .iter()
            .skip(1)
            .map(|(&tick, &meter)| signature(tick, meter))
            .collect(),
        phase_change_events: [],
        single_notes: singles,
        hold_notes: holds,
        shift_notes: [],
        rush_notes: [],
    })
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut writer = BufWriter::new(fs::File::create(path)?);
    serde_json::to_writer_pretty(&mut writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

pub(super) fn folder_component(name: &str) -> String {
    let mut cleaned = String::new();
    let mut units = 0;
    for ch in name.trim().chars() {
        let ch = if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
            '_'
        } else {
            ch
        };
        units += ch.len_utf16();
        if units > 105 {
            break;
        }
        cleaned.push(ch);
    }
    let cleaned = cleaned.trim_end_matches([' ', '.']);
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        matches!(
            stem.strip_prefix(prefix),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
    });
    if cleaned.is_empty() {
        "Untitled".to_owned()
    } else if reserved {
        format!("_{cleaned}")
    } else {
        cleaned.to_owned()
    }
}

pub(super) fn song_destination(output: &Path, chart: &Chart) -> Result<PathBuf> {
    let title = folder_component(chart.song_title());
    let candidates = [
        Some(output.join(&title)),
        (!chart.version_is_song_title)
            .then(|| output.join(format!("{title} [{}]", folder_component(&chart.version)))),
        Some(output.join(format!("{title} [{}]", chart.id))),
    ];
    let mut available = None;
    for path in candidates.into_iter().flatten() {
        match path.symlink_metadata() {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                available.get_or_insert(path);
            }
            Err(err) => return Err(err.into()),
            Ok(metadata) if metadata.is_dir() => {
                let manifest = path.join("song.json");
                let owns_folder = (!metadata.file_type().is_symlink())
                    .then(|| {
                        let metadata = manifest.symlink_metadata().ok()?;
                        if !metadata.is_file() || metadata.file_type().is_symlink() {
                            return None;
                        }
                        let file = fs::File::open(&manifest).ok()?;
                        let bytes = read_limited(file, MAX_MANIFEST_BYTES, "song.json").ok()?;
                        serde_json::from_slice::<Value>(&bytes).ok()
                    })
                    .flatten()
                    .is_some_and(|song| song["ID"] == chart.id);
                ensure!(
                    !owns_folder,
                    Message::new("error.already_exported").arg("path", path.display())
                );
            }
            Ok(_) => {}
        }
    }
    available.message("error.folders_taken")
}

pub(super) fn level_filename(destination: &Path) -> Result<String> {
    let title = destination
        .file_name()
        .and_then(|name| name.to_str())
        .message("error.chart_filename")?;
    if title.eq_ignore_ascii_case("song") {
        // YunYunLoader requires song.json for the song manifest.
        return Ok(format!("{title} [谱面].json"));
    }
    Ok(format!("{title}.json"))
}

pub(super) fn write_song(
    chart: &Chart,
    source: &mut Source,
    cache: &mut AudioCache,
    options: &Options,
    workspace: &Path,
) -> Result<PathBuf> {
    let difficulty = options
        .difficulty
        .unwrap_or_else(|| chart.suggested_rating().1);
    ensure!(
        options.level.is_none_or(|level| LEVELS.contains(&level))
            && DIFFICULTIES.contains(&difficulty),
        Message::new("error.invalid_rating")
    );
    let level = make_level(chart, options)?;
    let output = workspace_output(&options.output, workspace)?;
    let destination = song_destination(&output, chart)?;
    // Resolve and validate all referenced assets before starting an expensive transcode.
    let audio = source
        .asset(&chart.name, &chart.audio, MAX_AUDIO_BYTES)?
        .with_message(|| Message::new("error.missing_audio").arg("audio", &chart.audio))?;
    let cover = chart
        .cover
        .as_deref()
        .filter(|cover| matches!(extension(Path::new(cover)).as_str(), "jpg" | "jpeg" | "png"))
        .map(|cover| {
            source
                .asset(&chart.name, cover, MAX_COVER_BYTES)
                .map(|asset| {
                    asset.map(|asset| (asset, format!("cover.{}", extension(Path::new(cover)))))
                })
        })
        .transpose()?
        .flatten();
    let staging = tempfile::Builder::new()
        .prefix(".converting-")
        .tempdir_in(&output)?;
    let package = staging.path().join(&chart.id);
    fs::create_dir(&package)?;
    cache.copy_audio(source, &audio, &output, &package, options.ffmpeg.as_deref())?;

    let mut icon = String::new();
    if let Some((cover, name)) = cover {
        source.copy_asset(&cover, &package.join(&name))?;
        icon = name;
    }
    let level_name = level_filename(&destination)?;
    let title = if chart.version_is_song_title {
        chart.song_title().to_owned()
    } else {
        format!("{} [{}]", chart.title, chart.version)
    };
    let song = SongManifest {
        id: &chart.id,
        audio: AUDIO_FILENAME,
        title: &title,
        artist: &chart.artist,
        list_artist: &chart.artist,
        lyricist: "Unknown",
        composer: "Unknown",
        arranger: "Unknown",
        icon: &icon,
        levels: vec![SongLevel {
            editor: &chart.editor,
            difficulty,
            path: &level_name,
        }],
    };
    write_json(&package.join(&level_name), &level)?;
    write_json(&package.join("song.json"), &song)?;
    fs::rename(package, &destination)
        .with_message(|| Message::new("error.save_package").arg("path", destination.display()))?;
    Ok(destination)
}
