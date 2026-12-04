use super::{
    Options, Project,
    chart::parse_chart,
    export::{folder_component, level_filename, make_level, song_destination, workspace_output},
    system_ffmpeg,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use zip::{ZipWriter, write::SimpleFileOptions};

mod safety;
mod timing;

const MAP: &str = "osu file format v14\r\r\n[General]\nMode:3\nAudioFilename: Audio.ogg\n\
    [Metadata]\nTitle:测试\nVersion:Happy End\nBeatmapID:123\n\
    [Difficulty]\nCircleSize:4\n[Events]\n0,0,\"cover,small.jpg\",0,0\n\
    [TimingPoints]\n100,500,4,1,0,100,1,0\n600,-50,4,1,0,100,0,0\n\
    1100,300,3,1,0,100,1,0\n1700,400,4,1,0,100,1,0\n\
    [HitObjects]\n64,192,50,5,0\n448,192,50,1,0\n192,192,850,128,0,1400:0:0:0:0:\n\
    320,192,1700,1,0\n";

const VORBIS: &[u8] = include_bytes!("../../tests/fixtures/silence.ogg");
const COVER: &[u8] = include_bytes!("../../tests/fixtures/cover.jpg");

fn options(root: &Path) -> Options {
    Options {
        output: root.join("output"),
        level: Some(5),
        difficulty: Some(11),
        offset_ms: 20.0,
        ffmpeg: None,
    }
}

#[test]
fn names_song_folders_after_title_and_disambiguates_collisions() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let mut chart = parse_chart("test.osu".into(), MAP.as_bytes())?.unwrap();
    let root = scratch.path();
    assert_eq!(song_destination(root, &chart)?, root.join("测试"));
    fs::create_dir(root.join("测试"))?;
    assert_eq!(
        song_destination(root, &chart)?,
        root.join("测试 [Happy End]")
    );
    fs::create_dir(root.join("测试 [Happy End]"))?;
    assert_eq!(song_destination(root, &chart)?, root.join("测试 [osu-123]"));
    chart.title = "想见你: / Reply? .".to_owned();
    assert_eq!(
        song_destination(root, &chart)?,
        root.join("想见你_ _ Reply_")
    );
    assert_eq!(folder_component("CON.txt"), "_CON.txt");
    assert_eq!(folder_component("..."), "Untitled");
    assert_eq!(
        level_filename(Path::new("测试 [Happy End]"))?,
        "测试 [Happy End].json"
    );
    assert_eq!(level_filename(Path::new("SONG"))?, "SONG [谱面].json");
    Ok(())
}

#[test]
fn chart_retains_chords_and_hold_across_tempo_change() -> Result<()> {
    let chart = parse_chart("test.osu".into(), MAP.as_bytes())?.unwrap();
    let level = serde_json::to_value(make_level(&chart, &options(Path::new("")))?)?;
    assert_eq!(level["ScoreOffset"], json!(-0.38));
    assert_eq!(
        level["BpmChangeEvents"],
        json!([{"Tick":1440,"Bpm":200.0},{"Tick":2400,"Bpm":150.0}])
    );
    assert_eq!(
        level["TimeSignature"][0],
        json!({"Tick":1440,"Numerator":3,"Denominator":4})
    );
    assert_eq!(
        level["SingleNotes"],
        json!([
            {"Tick":432,"Lane":2,"Type":0}, {"Tick":432,"Lane":5,"Type":0}, {"Tick":2400,"Lane":4,"Type":0}
        ])
    );
    assert_eq!(
        level["HoldNotes"],
        json!([{"Tick":1200,"Lane":3,"Type":0,"Duration":720}])
    );
    Ok(())
}

#[test]
fn calculates_mania_stars_and_maps_them_to_display_limits() -> Result<()> {
    let mut chart = parse_chart("test.osu".into(), MAP.as_bytes())?.unwrap();
    assert!(chart.osu_stars.is_some_and(|stars| stars > 0.0));
    for (stars, expected) in [
        (0.3, (1, 1)),
        (2.0, (3, 2)),
        (4.49, (4, 4)),
        (6.0, (5, 6)),
        (21.0, (5, 20)),
    ] {
        chart.osu_stars = Some(stars);
        assert_eq!(chart.suggested_rating(), expected);
    }
    chart.osu_stars = None;
    chart.overall_difficulty = 3.5;
    assert_eq!(chart.suggested_rating(), (3, 4));
    Ok(())
}

#[test]
fn exports_standalone_and_nested_osz_with_matching_assets() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let root = scratch.path();
    let input = root.join("4K.osu");
    fs::write(&input, MAP)?;
    fs::write(root.join("Audio.ogg"), VORBIS)?;
    fs::write(root.join("cover,small.jpg"), COVER)?;
    let osz = root.join("谱包.osz");
    let mut archive = ZipWriter::new(fs::File::create(&osz)?);
    for (name, bytes) in [
        ("Nested/4K.osu", MAP.as_bytes()),
        ("Nested/audio.OGG", VORBIS),
        ("Nested/Cover,small.JPG", COVER),
    ] {
        archive.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )?;
        archive.write_all(bytes)?;
    }
    archive.finish()?;
    for (index, source) in [input, osz].iter().enumerate() {
        let mut options = options(root);
        options.output = root.join(format!("export-{index}"));
        let mut project = Project::open(source)?;
        let folder = project.export(0, &options, root)?;
        assert_eq!(folder.file_name().unwrap(), "测试");
        let config: Value = serde_json::from_reader(fs::File::open(folder.join("song.json"))?)?;
        assert_eq!(config["Levels"][0]["Path"], "测试.json");
        let level: Value = serde_json::from_reader(fs::File::open(folder.join("测试.json"))?)?;
        assert_eq!(config["ID"], level["MusicInfoName"]);
        assert_eq!(
            Path::new(config["Audio"].as_str().unwrap())
                .file_stem()
                .unwrap()
                .to_str(),
            level["MusicPath"].as_str()
        );
        assert_eq!(config["Levels"][0]["Difficulty"], 11);
        assert_eq!(level["Level"], 5);
        assert_eq!(fs::read(folder.join("music.ogg"))?, VORBIS);
        assert_eq!(fs::read(folder.join("cover.jpg"))?, COVER);
        assert!(project.export(0, &options, root).is_err());

        options.output = root.join(format!("auto-{index}"));
        options.level = None;
        options.difficulty = None;
        let (slot, stars) = project.charts[0].suggested_rating();
        let folder = project.export(0, &options, root)?;
        let config: Value = serde_json::from_reader(fs::File::open(folder.join("song.json"))?)?;
        let level: Value = serde_json::from_reader(fs::File::open(folder.join("测试.json"))?)?;
        assert_eq!(config["Levels"][0]["Difficulty"], stars);
        assert_eq!(level["Level"], slot);
    }
    Ok(())
}

#[test]
fn names_multi_song_pack_exports_after_each_song() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let root = scratch.path();
    let osz = root.join("Girls Band Cry 4k Stream Songs Pack.osz");
    let mut archive = ZipWriter::new(fs::File::create(&osz)?);
    for (file, title, version, id, audio) in [
        (
            "first",
            "Girls Band Cry 4k Stream Songs Pack",
            "Bleeding Hearts",
            "123",
            "Audio.ogg",
        ),
        (
            "second",
            "Girls Band Cry 4k Stream Songs Pack",
            "I'm Nobody",
            "124",
            "Other.ogg",
        ),
        ("third", "Ordinary Song", "Easy", "125", "Shared.ogg"),
        ("fourth", "Ordinary Song", "Hard", "126", "./shared.OGG"),
    ] {
        let map = MAP
            .replace("Title:测试", &format!("Title:{title}"))
            .replace("Version:Happy End", &format!("Version:{version}"))
            .replace("BeatmapID:123", &format!("BeatmapID:{id}"))
            .replace("Audio.ogg", audio);
        archive.start_file(format!("{file}.osu"), SimpleFileOptions::default())?;
        archive.write_all(map.as_bytes())?;
    }
    for audio in ["Audio.ogg", "Other.ogg", "Shared.ogg"] {
        archive.start_file(audio, SimpleFileOptions::default())?;
        archive.write_all(VORBIS)?;
    }
    archive.finish()?;

    let mut project = Project::open(&osz)?;
    for (version, folder_name, display_title) in [
        ("Bleeding Hearts", "Bleeding Hearts", "Bleeding Hearts"),
        ("I'm Nobody", "I'm Nobody", "I'm Nobody"),
        ("Easy", "Ordinary Song", "Ordinary Song [Easy]"),
        ("Hard", "Ordinary Song [Hard]", "Ordinary Song [Hard]"),
    ] {
        let index = project
            .charts
            .iter()
            .position(|chart| chart.version == version)
            .unwrap();
        let folder = project.export(index, &options(root), root)?;
        assert_eq!(folder.file_name().unwrap(), folder_name);
        let manifest: Value = serde_json::from_reader(fs::File::open(folder.join("song.json"))?)?;
        let filename = format!("{folder_name}.json");
        assert_eq!(manifest["Title"], display_title);
        assert_eq!(manifest["Levels"][0]["Path"], filename);
        assert!(folder.join(filename).is_file());
    }
    Ok(())
}

#[test]
fn keeps_exports_inside_the_workspace() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    assert!(workspace_output(Path::new("../escape"), scratch.path()).is_err());
    assert!(workspace_output(scratch.path().parent().unwrap(), scratch.path()).is_err());
    assert!(workspace_output(Path::new("new-output"), scratch.path())?.is_dir());
    Ok(())
}

#[test]
fn imports_valid_charts_without_hiding_broken_chart_errors() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = scratch.path().join("mixed.osz");
    let mut archive = ZipWriter::new(fs::File::create(&input)?);
    for (name, bytes) in [
        ("good.osu", MAP.as_bytes()),
        ("broken.osu", &b"\xff\xfe"[..]),
        ("standard.osu", MAP.replace("Mode:3", "Mode:0").as_bytes()),
    ] {
        archive.start_file(name, SimpleFileOptions::default())?;
        archive.write_all(bytes)?;
    }
    archive.finish()?;
    let project = Project::open(&input)?;
    assert_eq!(project.charts.len(), 1);
    assert_eq!(project.warnings.len(), 1);
    assert!(format!("{:#}", project.warnings[0]).contains("error.read_chart"));

    let input = scratch.path().join("broken.osz");
    let mut archive = ZipWriter::new(fs::File::create(&input)?);
    archive.start_file("broken.osu", SimpleFileOptions::default())?;
    archive.write_all(b"\xff\xfe")?;
    archive.finish()?;
    let error = Project::open(&input)
        .err()
        .context("expected an import error")?;
    assert!(format!("{error:#}").contains("error.no_charts"));
    assert!(format!("{error:#}").contains("error.read_chart"));
    Ok(())
}

#[test]
fn does_not_mistake_speed_variants_for_a_multi_song_pack() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    for versions in [
        ["1.0x", "1.2x"],
        ["Hard (1.0X)", "Hard (1.2x)"],
        ["Normal", "Hard [DT]"],
        ["1.0×", "1.2×"],
        ["Normal", "Hard+DT"],
    ] {
        let input = scratch.path().join("rates.osz");
        let mut archive = ZipWriter::new(fs::File::create(&input)?);
        for (index, version) in versions.iter().enumerate() {
            let audio = format!("audio-{index}.ogg");
            let map = MAP
                .replace("Happy End", version)
                .replace("Audio.ogg", &audio);
            archive.start_file(format!("{index}.osu"), SimpleFileOptions::default())?;
            archive.write_all(map.as_bytes())?;
            archive.start_file(audio, SimpleFileOptions::default())?;
            archive.write_all(VORBIS)?;
        }
        archive.finish()?;
        let project = Project::open(&input)?;
        assert_eq!(project.charts.len(), 2);
        assert!(
            project
                .charts
                .iter()
                .all(|chart| chart.song_title() == "测试")
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires an external FFmpeg with libvorbis; set YUNYUN_TEST_FFMPEG or use PATH"]
fn converts_mp3_with_external_ffmpeg() -> Result<()> {
    let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let ffmpeg = env::var_os("YUNYUN_TEST_FFMPEG")
        .map(PathBuf::from)
        .or_else(system_ffmpeg)
        .context("FFmpeg is required")?;
    let mut generate = Command::new(&ffmpeg);
    let result = generate
        .current_dir(scratch.path())
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "source.mp3",
        ])
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let input = scratch.path().join("mp3.osu");
    fs::write(&input, MAP.replace("Audio.ogg", "source.mp3"))?;
    let mut project = Project::open(&input)?;
    let mut options = options(scratch.path());
    options.ffmpeg = Some(ffmpeg.clone());
    let package = project.export(0, &options, scratch.path())?;
    let cache_paths = || -> Result<Vec<PathBuf>> {
        Ok(fs::read_dir(&options.output)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".audio-cache-")
            })
            .collect())
    };
    let first_cache = cache_paths()?;
    assert_eq!(first_cache.len(), 1);
    project.charts.push(
        parse_chart(
            String::new(),
            MAP.replace("Audio.ogg", "source.mp3")
                .replace("BeatmapID:123", "BeatmapID:124")
                .as_bytes(),
        )?
        .unwrap(),
    );
    let second = project.export(1, &options, scratch.path())?;
    assert_eq!(
        cache_paths()?,
        first_cache,
        "shared MP3 audio should only be transcoded once"
    );
    assert_eq!(
        fs::read(package.join("music.ogg"))?,
        fs::read(second.join("music.ogg"))?
    );
    project.clear_export_cache();
    assert!(cache_paths()?.is_empty());
    let output = Command::new(ffmpeg)
        .current_dir(package)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-i",
            "music.ogg",
            "-f",
            "null",
            "-",
        ])
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied_input = scratch.path().join("copy.osu");
    fs::write(&copied_input, MAP)?;
    fs::write(scratch.path().join("Audio.ogg"), VORBIS)?;
    let mut copied_project = Project::open(&copied_input)?;
    let mut copied_options = options.clone();
    copied_options.output = scratch.path().join("copied");
    copied_options.ffmpeg = Some(scratch.path().join("not-needed.exe"));
    let copied = copied_project.export(0, &copied_options, scratch.path())?;
    let decoded = Command::new(options.ffmpeg.unwrap())
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(copied.join("music.ogg"))
        .args(["-f", "null", "-"])
        .output()?;
    ensure!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    Ok(())
}
