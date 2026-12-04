use super::{COVER, MAP, VORBIS, options};
use crate::converter::{
    Project,
    export::{folder_component, song_destination, workspace_output},
    project::Source,
    resource::{
        MAX_ARCHIVE_ENTRIES, MAX_AUDIO_BYTES, MAX_CHART_BYTES, MAX_CHARTS, MAX_COVER_BYTES,
    },
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{fs, io::Write, path::Path};
use zip::{ZipWriter, write::SimpleFileOptions};

fn write_archive(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
    let mut archive = ZipWriter::new(fs::File::create(path)?);
    for &(name, bytes) in entries {
        archive.start_file(name, SimpleFileOptions::default())?;
        archive.write_all(bytes)?;
    }
    archive.finish()?;
    Ok(())
}

fn error_from_open(path: &Path) -> String {
    format!(
        "{:#}",
        Project::open(path).err().expect("expected import failure")
    )
}

fn change_declared_sizes(path: &Path, size: u32) -> Result<()> {
    // Deliberately corrupt only the central-directory sizes. These inputs must be
    // rejected before decompression; the tests never create multi-gigabyte files.
    let mut bytes = fs::read(path)?;
    let offsets: Vec<_> = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(offset, signature)| (signature == b"PK\x01\x02").then_some(offset))
        .collect();
    for offset in offsets {
        bytes[offset + 24..offset + 28].copy_from_slice(&size.to_le_bytes());
    }
    fs::write(path, bytes)?;
    Ok(())
}

#[test]
fn rejects_oversized_standalone_charts_before_reading_them() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("large.osu");
    fs::File::create(&input)?.set_len(MAX_CHART_BYTES + 1)?;
    assert!(error_from_open(&input).contains("error.resource_limit"));
    Ok(())
}

#[test]
fn skips_an_oversized_chart_without_losing_valid_charts() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let oversized = scratch.path().join("large.osz");
    write_archive(&oversized, &[("large.osu", b"")])?;
    change_declared_sizes(&oversized, MAX_CHART_BYTES as u32 + 1)?;
    assert!(error_from_open(&oversized).contains("error.resource_limit"));

    let input = scratch.path().join("mixed.osz");
    let mut bytes = fs::read(&oversized)?;
    let mut archive = ZipWriter::new_append(std::io::Cursor::new(&mut bytes))?;
    archive.start_file("good.osu", SimpleFileOptions::default())?;
    archive.write_all(MAP.as_bytes())?;
    archive.finish()?;
    fs::write(&input, bytes)?;
    let project = Project::open(&input)?;
    assert_eq!(project.charts.len(), 1);
    assert_eq!(project.warnings.len(), 1);
    Ok(())
}

#[test]
fn isolates_unsupported_compression_in_a_single_chart() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("unsupported.osz");
    write_archive(
        &input,
        &[("bad.osu", MAP.as_bytes()), ("good.osu", MAP.as_bytes())],
    )?;
    let mut bytes = fs::read(&input)?;
    let local = bytes
        .windows(4)
        .position(|signature| signature == b"PK\x03\x04")
        .unwrap();
    let central = bytes
        .windows(4)
        .position(|signature| signature == b"PK\x01\x02")
        .unwrap();
    bytes[local + 8..local + 10].copy_from_slice(&u16::MAX.to_le_bytes());
    bytes[central + 10..central + 12].copy_from_slice(&u16::MAX.to_le_bytes());
    fs::write(&input, bytes)?;
    let project = Project::open(&input)?;
    assert_eq!(project.charts.len(), 1);
    assert_eq!(project.warnings.len(), 1);
    Ok(())
}

#[test]
fn bounds_archive_entry_count_chart_count_and_declared_sizes() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("entries.osz");
    let mut archive = ZipWriter::new(fs::File::create(&input)?);
    for index in 0..=MAX_ARCHIVE_ENTRIES {
        archive.start_file(format!("{index}.bin"), SimpleFileOptions::default())?;
    }
    archive.finish()?;
    assert!(error_from_open(&input).contains("error.archive_entries"));

    let input = scratch.path().join("charts.osz");
    let mut archive = ZipWriter::new(fs::File::create(&input)?);
    for index in 0..=MAX_CHARTS {
        archive.start_file(format!("{index}.osu"), SimpleFileOptions::default())?;
    }
    archive.finish()?;
    assert!(error_from_open(&input).contains("error.chart_count_limit"));

    let input = scratch.path().join("huge.osz");
    write_archive(&input, &[("one.bin", b""), ("two.bin", b"")])?;
    change_declared_sizes(&input, u32::MAX - 1)?;
    assert!(error_from_open(&input).contains("error.archive_size"));

    let input = scratch.path().join("combined.osz");
    let mut archive = ZipWriter::new(fs::File::create(&input)?);
    for index in 0..9 {
        archive.start_file(format!("{index}.osu"), SimpleFileOptions::default())?;
    }
    archive.finish()?;
    change_declared_sizes(&input, MAX_CHART_BYTES as u32)?;
    assert!(error_from_open(&input).contains("error.resource_limit"));
    Ok(())
}

#[test]
fn rejects_ambiguous_and_unsafe_archive_paths() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("duplicate.osz");
    write_archive(&input, &[("audio.ogg", VORBIS), ("./AUDIO.OGG", VORBIS)])?;
    assert!(error_from_open(&input).contains("error.duplicate_asset"));
    for name in [
        "../outside.ogg",
        "/rooted.ogg",
        "C:/absolute.ogg",
        "audio.ogg:stream",
    ] {
        write_archive(&input, &[("good.osu", MAP.as_bytes()), (name, b"")])?;
        assert!(
            error_from_open(&input).contains("error.invalid_asset"),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn resolves_normalized_archive_member_paths_consistently() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("normalized.osz");
    write_archive(
        &input,
        &[
            ("./Nested\\4K.osu", MAP.as_bytes()),
            ("Nested/./audio.OGG", VORBIS),
            ("Nested/COVER,SMALL.JPG", COVER),
        ],
    )?;
    let mut project = Project::open(&input)?;
    let folder = project.export(0, &options(scratch.path()), scratch.path())?;
    assert_eq!(fs::read(folder.join("music.ogg"))?, VORBIS);
    assert_eq!(fs::read(folder.join("cover.jpg"))?, COVER);
    Ok(())
}

#[test]
fn validates_asset_paths_and_sizes_before_transcoding() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osu");
    let options = options(scratch.path());
    for audio in [
        "../outside.ogg",
        "/absolute.ogg",
        "C:\\absolute.ogg",
        "audio.ogg:stream",
    ] {
        fs::write(&input, MAP.replace("Audio.ogg", audio))?;
        let mut project = Project::open(&input)?;
        let error = project.export(0, &options, scratch.path()).unwrap_err();
        assert!(error.to_string().contains("error.invalid_asset"), "{audio}");
    }

    fs::write(&input, MAP)?;
    let mut project = Project::open(&input)?;
    fs::File::create(scratch.path().join("Audio.ogg"))?.set_len(MAX_AUDIO_BYTES + 1)?;
    assert!(
        project
            .export(0, &options, scratch.path())
            .unwrap_err()
            .to_string()
            .contains("error.resource_limit")
    );
    fs::write(scratch.path().join("Audio.ogg"), VORBIS)?;
    fs::File::create(scratch.path().join("cover,small.jpg"))?.set_len(MAX_COVER_BYTES + 1)?;
    assert!(
        project
            .export(0, &options, scratch.path())
            .unwrap_err()
            .to_string()
            .contains("error.resource_limit")
    );
    assert_eq!(fs::read_dir(&options.output)?.count(), 0);
    Ok(())
}

#[test]
fn cleans_failed_staging_and_can_export_after_the_source_is_fixed() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osu");
    fs::write(&input, MAP)?;
    fs::write(scratch.path().join("Audio.ogg"), b"not an audio stream")?;
    let mut project = Project::open(&input)?;
    let mut options = options(scratch.path());
    options.ffmpeg = Some(scratch.path().join("missing-ffmpeg.exe"));
    assert!(project.export(0, &options, scratch.path()).is_err());
    assert_eq!(fs::read_dir(&options.output)?.count(), 0);

    fs::write(scratch.path().join("Audio.ogg"), VORBIS)?;
    let folder = project.export(0, &options, scratch.path())?;
    assert!(folder.join("song.json").is_file());
    project.clear_export_cache();
    assert_eq!(fs::read_dir(&options.output)?.count(), 1);
    Ok(())
}

#[test]
fn does_not_reuse_stale_directory_audio_or_leave_batch_cache_files() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osu");
    fs::write(&input, MAP)?;
    let audio = scratch.path().join("Audio.ogg");
    fs::write(&audio, VORBIS)?;
    let mut project = Project::open(&input)?;
    let options = options(scratch.path());
    project.export(0, &options, scratch.path())?;
    project.charts.push(
        super::parse_chart(
            String::new(),
            MAP.replace("BeatmapID:123", "BeatmapID:124").as_bytes(),
        )?
        .unwrap(),
    );
    let mut updated = VORBIS.to_vec();
    updated.extend_from_slice(b"changed source");
    fs::write(&audio, &updated)?;
    let folder = project.export(1, &options, scratch.path())?;
    assert_eq!(fs::read(folder.join("music.ogg"))?, updated);
    project.clear_export_cache();
    let directories: Vec<_> = fs::read_dir(&options.output)?.collect::<std::io::Result<_>>()?;
    assert_eq!(directories.len(), 2);
    assert!(
        directories
            .iter()
            .all(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
    );
    Ok(())
}

#[test]
fn detects_an_asset_changed_after_preflight() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let mut source = Source::Directory(scratch.path().canonicalize()?);
    let audio = scratch.path().join("audio.ogg");
    fs::write(&audio, VORBIS)?;
    let asset = source
        .asset("", "audio.ogg", MAX_AUDIO_BYTES)?
        .context("missing asset")?;
    fs::write(&audio, b"changed")?;
    let error = source
        .copy_asset(&asset, &scratch.path().join("copy.ogg"))
        .unwrap_err();
    assert!(error.to_string().contains("error.asset_changed"));
    Ok(())
}

#[test]
fn refuses_to_reuse_cached_assets_after_the_archive_changes() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osz");
    write_archive(
        &input,
        &[("test.osu", MAP.as_bytes()), ("audio.ogg", VORBIS)],
    )?;
    let mut project = Project::open(&input)?;
    let options = options(scratch.path());
    project.export(0, &options, scratch.path())?;
    project.charts.push(
        super::parse_chart(
            "test.osu".into(),
            MAP.replace("BeatmapID:123", "BeatmapID:124").as_bytes(),
        )?
        .unwrap(),
    );
    fs::OpenOptions::new()
        .append(true)
        .open(&input)?
        .write_all(b"archive changed")?;
    let error = project.export(1, &options, scratch.path()).unwrap_err();
    assert!(error.to_string().contains("error.asset_changed"));
    Ok(())
}

#[test]
fn preserves_user_folders_and_protects_the_manifest_filename() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osu");
    fs::write(scratch.path().join("Audio.ogg"), VORBIS)?;
    let options = options(scratch.path());
    let user_folder = options.output.join("测试");
    fs::create_dir_all(&user_folder)?;
    fs::write(user_folder.join("keep.txt"), b"user data")?;
    for title in ["测试", "SONG"] {
        fs::write(&input, MAP.replace("Title:测试", &format!("Title:{title}")))?;
        let mut project = Project::open(&input)?;
        let folder = project.export(0, &options, scratch.path())?;
        let manifest: Value = serde_json::from_slice(&fs::read(folder.join("song.json"))?)?;
        let chart_path = manifest["Levels"][0]["Path"].as_str().unwrap();
        assert_ne!(chart_path.to_ascii_lowercase(), "song.json");
        assert!(chart_path.starts_with(folder.file_name().unwrap().to_str().unwrap()));
        let chart: Value = serde_json::from_slice(&fs::read(folder.join(chart_path))?)?;
        assert_eq!(manifest["ID"], chart["MusicInfoName"]);
        assert!(
            project
                .export(0, &options, scratch.path())
                .unwrap_err()
                .to_string()
                .contains("error.already_exported")
        );
    }
    assert_eq!(fs::read(user_folder.join("keep.txt"))?, b"user data");
    for name in ["CON", "LPT1.txt", "COM¹", "NUL.", "aux"] {
        assert!(folder_component(name).starts_with('_'), "{name}");
    }
    assert!(folder_component(&"🎵".repeat(100)).encode_utf16().count() <= 105);
    Ok(())
}

#[test]
fn applies_level_and_difficulty_overrides_independently() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("test.osu");
    fs::write(&input, MAP)?;
    fs::write(scratch.path().join("Audio.ogg"), VORBIS)?;
    let mut project = Project::open(&input)?;
    let suggested = project.charts[0].suggested_rating();
    for (index, (level, difficulty)) in [(None, Some(17)), (Some(5), None), (None, None)]
        .into_iter()
        .enumerate()
    {
        let mut options = options(scratch.path());
        options.output = scratch.path().join(format!("output-{index}"));
        options.level = level;
        options.difficulty = difficulty;
        let folder = project.export(0, &options, scratch.path())?;
        let manifest: Value = serde_json::from_slice(&fs::read(folder.join("song.json"))?)?;
        let path = manifest["Levels"][0]["Path"].as_str().unwrap();
        let chart: Value = serde_json::from_slice(&fs::read(folder.join(path))?)?;
        assert_eq!(chart["Level"], level.unwrap_or(suggested.0));
        assert_eq!(
            manifest["Levels"][0]["Difficulty"],
            difficulty.unwrap_or(suggested.1)
        );
    }
    Ok(())
}

fn directory_link(target: &Path, link: &Path) -> Result<()> {
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_dir(target, link);
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    if result
        .as_ref()
        .is_err_and(|error| error.raw_os_error() == Some(1314))
    {
        // Junctions exercise the same directory-escape boundary without requiring
        // administrator privileges or Developer Mode on Windows test machines.
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "Cannot create test junction: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok(());
    }
    result?;
    Ok(())
}

#[test]
fn rejects_existing_and_dangling_output_links_that_escape_the_workspace() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let workspace = scratch.path().join("workspace");
    let outside = scratch.path().join("outside");
    fs::create_dir(&workspace)?;
    fs::create_dir(&outside)?;
    let link = workspace.join("link");
    directory_link(&outside, &link)?;
    assert!(workspace_output(&link.join("new"), &workspace).is_err());
    assert!(!outside.join("new").exists());
    let missing = scratch.path().join("not-created");
    directory_link(&missing, &workspace.join("dangling"))?;
    assert!(workspace_output(&workspace.join("dangling/nested"), &workspace).is_err());
    assert!(!missing.exists());
    Ok(())
}

#[test]
fn rejects_assets_reached_through_an_external_directory_link() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let workspace = scratch.path().join("workspace");
    let outside = scratch.path().join("outside");
    fs::create_dir(&workspace)?;
    fs::create_dir(&outside)?;
    fs::write(outside.join("audio.ogg"), VORBIS)?;
    directory_link(&outside, &workspace.join("assets"))?;
    let mut source = Source::Directory(workspace.canonicalize()?);
    let error = source
        .asset("", "assets/audio.ogg", MAX_AUDIO_BYTES)
        .err()
        .context("expected path rejection")?;
    assert!(error.to_string().contains("error.asset_outside"));
    Ok(())
}

#[test]
fn treats_linked_song_folders_as_occupied_without_reading_external_manifests() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let output = scratch.path().join("output");
    let outside = scratch.path().join("outside");
    fs::create_dir(&output)?;
    fs::create_dir(&outside)?;
    fs::write(outside.join("song.json"), br#"{"ID":"osu-123"}"#)?;
    directory_link(&outside, &output.join("测试"))?;
    let chart = super::parse_chart(String::new(), MAP.as_bytes())?.unwrap();
    assert_eq!(
        song_destination(&output, &chart)?,
        output.join("测试 [Happy End]")
    );
    assert_eq!(fs::read(outside.join("song.json"))?, br#"{"ID":"osu-123"}"#);
    Ok(())
}
