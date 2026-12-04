use super::{RatingPreview, ViewModel};
use anyhow::{Context, Result};
use std::{
    fs::File,
    io::Write,
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn finish_job(view_model: &mut ViewModel, updates: &Receiver<()>) -> Result<()> {
    while view_model.is_busy() {
        updates.recv_timeout(Duration::from_secs(5))?;
        view_model.poll();
    }
    Ok(())
}

fn write_archive(path: &Path) -> Result<()> {
    let mut archive = ZipWriter::new(File::create(path)?);
    for (version, id, audio) in [("1x", 1, "missing.ogg"), ("Happy End", 2, "audio.ogg")] {
        archive.start_file(format!("{id}.osu"), SimpleFileOptions::default())?;
        write!(
            archive,
            "osu file format v14\n[General]\nMode:3\nAudioFilename:{audio}\n\
             [Metadata]\nTitle:Test\nVersion:{version}\nBeatmapID:{id}\n\
             [Difficulty]\nCircleSize:4\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\
             [HitObjects]\n64,192,500,1,0\n"
        )?;
    }
    archive.start_file("audio.ogg", SimpleFileOptions::default())?;
    archive.write_all(include_bytes!("../../tests/fixtures/silence.ogg"))?;
    archive.finish()?;
    Ok(())
}

#[test]
fn restores_selection_after_export_and_failed_import() -> Result<()> {
    let workspace = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = workspace.path().join("test.osz");
    write_archive(&input)?;
    let (wake, updates) = mpsc::channel();
    let mut view_model = ViewModel::new(workspace.path().to_owned(), move || {
        let _ = wake.send(());
    });

    view_model.set_level(Some(5));
    view_model.set_difficulty(Some(20));
    view_model.set_offset_ms(15.0);
    view_model.open(input);
    finish_job(&mut view_model, &updates)?;
    let source = view_model.source().context("expected imported project")?;
    assert_eq!(source.charts.len(), 2);
    assert!(source.charts[1].is_selected());
    assert_eq!(source.charts[1].version.as_deref(), Some("Happy End"));
    assert!(matches!(
        view_model.rating_preview(),
        RatingPreview::Single { .. }
    ));
    assert_eq!(view_model.options().level, None);
    assert_eq!(view_model.options().difficulty, None);
    assert_eq!(view_model.options().offset_ms, 15.0);

    view_model.select_chart(1, false);
    assert!(!view_model.can_export());
    view_model.export();
    assert!(view_model.progress().is_none());
    view_model.toggle_all_charts();
    assert!(matches!(
        view_model.rating_preview(),
        RatingPreview::Multiple
    ));
    view_model.export();
    assert!(view_model.is_busy());
    view_model.open(workspace.path().join("ignored.osu"));
    view_model.toggle_all_charts();
    finish_job(&mut view_model, &updates)?;
    assert_eq!(view_model.selected_count(), 2);
    assert!(view_model.can_export());
    let progress = view_model.progress().context("expected export results")?;
    assert_eq!(progress.total(), 2);
    assert_eq!(progress.saved(), 1);
    assert!(progress.outcomes()[0].result.is_err());
    let folder = progress.outcomes()[1]
        .result
        .as_ref()
        .expect("second export should succeed");
    assert!(folder.join("song.json").is_file());
    assert!(
        std::fs::read_dir(&view_model.options().output)?.all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with('.')
        })
    );

    view_model.open(workspace.path().join("missing.osu"));
    finish_job(&mut view_model, &updates)?;
    assert!(view_model.message().is_some());
    assert!(view_model.progress().is_none());
    assert_eq!(view_model.selected_count(), 2);
    assert!(view_model.can_export());
    Ok(())
}

#[test]
fn keeps_import_warnings_and_rejects_non_finite_offsets() -> Result<()> {
    let workspace = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
    let input = workspace.path().join("test.osz");
    write_archive(&input)?;
    let mut archive = ZipWriter::new_append(
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&input)?,
    )?;
    archive.start_file("broken.osu", SimpleFileOptions::default())?;
    archive.write_all(b"\xff\xfe")?;
    archive.finish()?;
    let (wake, updates) = mpsc::channel();
    let mut view_model = ViewModel::new(workspace.path().to_owned(), move || {
        let _ = wake.send(());
    });
    view_model.open(input);
    finish_job(&mut view_model, &updates)?;
    assert_eq!(view_model.source().unwrap().warnings.len(), 1);
    view_model.set_offset_ms(15.0);
    for offset in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        view_model.set_offset_ms(offset);
        assert_eq!(view_model.options().offset_ms, 15.0);
        assert!(view_model.message().is_some());
    }
    view_model.export();
    finish_job(&mut view_model, &updates)?;
    assert_eq!(view_model.progress().unwrap().saved(), 1);
    assert_eq!(view_model.source().unwrap().warnings.len(), 1);
    Ok(())
}
