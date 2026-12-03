use super::{
    DIFFICULTIES, LEVELS, Options, chart::Chart, extension, project::Source, system_ffmpeg,
};
use crate::i18n::{Message, MessageContext};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    path::{Component, Path, PathBuf},
    process::Command,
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

pub(super) fn make_level(chart: &Chart, options: &Options) -> Result<Value> {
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
        let mut value = json!({"Tick": tick, "Lane": note.lane, "Type": 0});
        if let Some(end) = note.end_ms {
            value["Duration"] = json!((to_tick(end)? - tick).max(1));
            holds.push(value);
        } else {
            singles.push(value);
        }
    }
    let signature = |tick, meter| json!({"Tick": tick, "Numerator": meter, "Denominator": 4});
    let score_offset = (origin + options.offset_ms) / 1000.0;
    ensure!(
        score_offset.is_finite(),
        Message::new("error.invalid_offset")
    );
    Ok(json!({
        "Version": 1, "MusicInfoName": chart.id,
        "Level": options.level.unwrap_or_else(|| chart.suggested_rating().0),
        "MusicPath": "music", "ScoreOffset": score_offset,
        "InitBpm": {"Tick": 0, "Bpm": tempos[&0]},
        "InitTimeSignature": signature(0, signatures[&0]),
        "BpmChangeEvents": tempos.iter().skip(1).map(|(tick, bpm)| json!({"Tick": tick, "Bpm": bpm})).collect::<Vec<_>>(),
        "TimeSignature": signatures.iter().skip(1).map(|(&tick, &meter)| signature(tick, meter)).collect::<Vec<_>>(),
        "PhaseChangeEvents": [], "SingleNotes": singles, "HoldNotes": holds, "ShiftNotes": [], "RushNotes": []
    }))
}

fn write_audio(audio: &[u8], directory: &Path, ffmpeg: Option<&Path>) -> Result<()> {
    let header = &audio[..audio.len().min(256)];
    if header.starts_with(b"OggS") && header.windows(7).any(|bytes| bytes == b"\x01vorbis") {
        fs::write(directory.join("music.ogg"), audio)?;
        return Ok(());
    }
    let ffmpeg = ffmpeg
        .map(Path::to_owned)
        .or_else(system_ffmpeg)
        .message("error.need_ffmpeg")?;
    let ffmpeg = ffmpeg.canonicalize().message("error.missing_ffmpeg")?;
    let input = directory.join("source-audio");
    fs::write(&input, audio)?;
    let mut command = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let result = command
        .current_dir(directory)
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-i",
            "source-audio",
            "-map",
            "0:a:0",
            "-c:a",
            "libvorbis",
            "-q:a",
            "5",
            "music.ogg",
        ])
        .output()
        .message("error.start_ffmpeg")?;
    ensure!(
        result.status.success(),
        Message::new("error.ffmpeg_conversion")
            .arg("status", result.status)
            .arg("detail", String::from_utf8_lossy(&result.stderr).trim())
    );
    ensure!(
        directory.join("music.ogg").is_file(),
        Message::new("error.ffmpeg_no_output")
    );
    fs::remove_file(input)?;
    Ok(())
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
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
                let owns_folder = fs::File::open(path.join("song.json"))
                    .ok()
                    .and_then(|file| serde_json::from_reader::<_, Value>(file).ok())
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
    options: &Options,
    workspace: &Path,
) -> Result<PathBuf> {
    let output = workspace_output(&options.output, workspace)?;
    let difficulty = options
        .difficulty
        .unwrap_or_else(|| chart.suggested_rating().1);
    ensure!(
        options.level.is_none_or(|level| LEVELS.contains(&level))
            && DIFFICULTIES.contains(&difficulty),
        Message::new("error.invalid_rating")
    );
    let destination = song_destination(&output, chart)?;
    let level = make_level(chart, options)?;
    let staging = tempfile::Builder::new()
        .prefix(".converting-")
        .tempdir_in(&output)?;
    let package = staging.path().join(&chart.id);
    fs::create_dir(&package)?;
    let audio = source
        .asset(&chart.name, &chart.audio)?
        .with_message(|| Message::new("error.missing_audio").arg("audio", &chart.audio))?;
    write_audio(&audio, &package, options.ffmpeg.as_deref())?;

    let mut icon = String::new();
    if let Some(cover) = &chart.cover {
        let ext = extension(Path::new(cover));
        if matches!(ext.as_str(), "jpg" | "jpeg" | "png")
            && let Some(bytes) = source.asset(&chart.name, cover)?
        {
            icon = format!("cover.{ext}");
            fs::write(package.join(&icon), bytes)?;
        }
    }
    let level_name = level_filename(&destination)?;
    let title = if chart.version_is_song_title {
        chart.song_title().to_owned()
    } else {
        format!("{} [{}]", chart.title, chart.version)
    };
    let song = json!({
        "ID": chart.id, "Audio": "music.ogg", "Title": title,
        "Artist": chart.artist, "ListArtist": chart.artist, "Lyricist": "Unknown", "Composer": "Unknown",
        "Arranger": "Unknown", "Icon": icon,
        "Levels": [{"Editor": chart.editor, "Difficulty": difficulty, "Path": level_name}]
    });
    write_json(&package.join(&level_name), &level)?;
    write_json(&package.join("song.json"), &song)?;
    fs::rename(package, &destination)
        .with_message(|| Message::new("error.save_package").arg("path", destination.display()))?;
    Ok(destination)
}
