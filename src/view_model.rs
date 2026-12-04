use crate::{
    converter::{self, Options, Project},
    i18n::Message,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

#[cfg(test)]
mod tests;

pub use crate::converter::{DIFFICULTIES, LEVELS};

pub struct ChartSummary {
    pub version: Option<String>,
    pub audio: String,
    pub osu_stars: Option<f64>,
    pub overall_difficulty: f64,
    pub bpm: f64,
    pub note_count: usize,
    pub suggested_rating: (u8, u8),
    selected: bool,
}

impl ChartSummary {
    pub fn is_selected(&self) -> bool {
        self.selected
    }
}

pub struct SourceSummary {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub charts: Vec<ChartSummary>,
    pub warnings: Vec<anyhow::Error>,
}

struct ImportedProject {
    // The export worker owns the project while it is reading source assets.
    project: Option<Project>,
    summary: SourceSummary,
}

impl ImportedProject {
    fn new(mut project: Project) -> Self {
        let first = &project.charts[0];
        let default_index = project
            .charts
            .iter()
            .position(|chart| chart.version.eq_ignore_ascii_case("Happy End"))
            .unwrap_or(0);
        let summary = SourceSummary {
            path: project.path.clone(),
            title: first.title.clone(),
            artist: first.artist.clone(),
            charts: project
                .charts
                .iter()
                .enumerate()
                .map(|(index, chart)| ChartSummary {
                    version: chart.has_version.then(|| chart.version.clone()),
                    audio: chart.audio.clone(),
                    osu_stars: chart.osu_stars,
                    overall_difficulty: chart.overall_difficulty,
                    bpm: chart.bpm(),
                    note_count: chart.note_count(),
                    suggested_rating: chart.suggested_rating(),
                    selected: index == default_index,
                })
                .collect(),
            warnings: std::mem::take(&mut project.warnings),
        };
        Self {
            project: Some(project),
            summary,
        }
    }
}

pub enum RatingPreview {
    NoSelection,
    Single { level: u8, difficulty: u8 },
    Multiple,
}

pub struct ExportOutcome {
    pub version: Option<String>,
    pub result: anyhow::Result<PathBuf>,
}

pub struct ExportProgress {
    total: usize,
    outcomes: Vec<ExportOutcome>,
}

impl ExportProgress {
    pub fn total(&self) -> usize {
        self.total
    }

    pub fn outcomes(&self) -> &[ExportOutcome] {
        &self.outcomes
    }

    pub fn saved(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| outcome.result.is_ok())
            .count()
    }
}

enum ExportEvent {
    Outcome(ExportOutcome),
    Finished(Project),
}

enum Job {
    Opening {
        path: PathBuf,
        results: Receiver<anyhow::Result<Project>>,
    },
    Exporting(Receiver<ExportEvent>),
}

pub struct ViewModel {
    workspace: PathBuf,
    imported: Option<ImportedProject>,
    options: Options,
    path_ffmpeg: Option<PathBuf>,
    job: Option<Job>,
    progress: Option<ExportProgress>,
    message: Option<anyhow::Error>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl ViewModel {
    pub fn new(workspace: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            options: Options {
                output: workspace.join("output"),
                level: None,
                difficulty: None,
                offset_ms: 0.0,
                ffmpeg: None,
            },
            workspace,
            imported: None,
            path_ffmpeg: converter::system_ffmpeg(),
            job: None,
            progress: None,
            message: None,
            wake: Arc::new(wake),
        }
    }

    pub fn workspace(&self) -> &Path {
        &self.workspace
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn pending_input(&self) -> Option<&Path> {
        match &self.job {
            Some(Job::Opening { path, .. }) => Some(path),
            _ => None,
        }
    }

    pub fn source(&self) -> Option<&SourceSummary> {
        self.imported
            .as_ref()
            .filter(|imported| imported.project.is_some())
            .map(|imported| &imported.summary)
    }

    pub fn selected_count(&self) -> usize {
        self.imported.as_ref().map_or(0, |imported| {
            imported
                .summary
                .charts
                .iter()
                .filter(|chart| chart.selected)
                .count()
        })
    }

    pub fn toggle_all_charts(&mut self) {
        if !self.is_busy()
            && let Some(imported) = self.imported.as_mut().filter(|item| item.project.is_some())
        {
            let select_all = imported.summary.charts.iter().any(|chart| !chart.selected);
            for chart in &mut imported.summary.charts {
                chart.selected = select_all;
            }
        }
    }

    pub fn select_chart(&mut self, index: usize, selected: bool) {
        if !self.is_busy()
            && let Some(imported) = self.imported.as_mut().filter(|item| item.project.is_some())
            && let Some(chart) = imported.summary.charts.get_mut(index)
        {
            chart.selected = selected;
        }
    }

    pub fn rating_preview(&self) -> RatingPreview {
        let mut ratings = self
            .source()
            .into_iter()
            .flat_map(|source| &source.charts)
            .filter(|chart| chart.selected)
            .map(|chart| chart.suggested_rating);
        match (ratings.next(), ratings.next()) {
            (Some((level, difficulty)), None) => RatingPreview::Single { level, difficulty },
            (_, Some(_)) => RatingPreview::Multiple,
            _ => RatingPreview::NoSelection,
        }
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn set_output(&mut self, path: PathBuf) {
        if self.is_busy() {
            return;
        }
        if converter::is_workspace_directory(&path, &self.workspace) {
            self.options.output = path;
            self.message = None;
        } else {
            self.message = Some(Message::new("error.choose_workspace").into());
        }
    }

    pub fn set_level(&mut self, level: Option<u8>) {
        if !self.is_busy() && level.is_none_or(|level| LEVELS.contains(&level)) {
            self.options.level = level;
        }
    }

    pub fn set_difficulty(&mut self, difficulty: Option<u8>) {
        if !self.is_busy() && difficulty.is_none_or(|stars| DIFFICULTIES.contains(&stars)) {
            self.options.difficulty = difficulty;
        }
    }

    pub fn set_offset_ms(&mut self, offset_ms: f64) {
        if !self.is_busy() {
            if offset_ms.is_finite() {
                self.options.offset_ms = offset_ms;
            } else {
                self.message = Some(Message::new("error.invalid_offset").into());
            }
        }
    }

    pub fn ffmpeg(&self) -> Option<&Path> {
        self.options
            .ffmpeg
            .as_deref()
            .or(self.path_ffmpeg.as_deref())
    }

    pub fn set_ffmpeg(&mut self, path: Option<PathBuf>) {
        if !self.is_busy() {
            self.options.ffmpeg = path;
            if self.options.ffmpeg.is_none() {
                self.path_ffmpeg = converter::system_ffmpeg();
            }
        }
    }

    pub fn can_open_output(&self) -> bool {
        self.options.output.is_dir()
    }

    pub fn open_output(&mut self) {
        if !self.can_open_output() {
            return;
        }
        let program = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(error) = Command::new(program).arg(&self.options.output).spawn() {
            self.message = Some(Message::new("error.open_output").arg("error", error).into());
        }
    }

    pub fn message(&self) -> Option<&anyhow::Error> {
        self.message.as_ref()
    }

    pub fn progress(&self) -> Option<&ExportProgress> {
        self.progress.as_ref()
    }

    pub fn can_export(&self) -> bool {
        !self.is_busy() && self.source().is_some() && self.selected_count() > 0
    }

    pub fn open(&mut self, path: PathBuf) {
        if self.is_busy() {
            return;
        }
        self.message = None;
        self.progress = None;
        let (sender, results) = mpsc::channel();
        self.job = Some(Job::Opening {
            path: path.clone(),
            results,
        });
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let result = Project::open(&path);
            let _ = sender.send(result);
            wake();
        });
    }

    pub fn export(&mut self) {
        if !self.can_export() {
            return;
        }
        let Some(imported) = &mut self.imported else {
            return;
        };
        let Some(mut project) = imported.project.take() else {
            return;
        };
        let selected: Vec<_> = imported
            .summary
            .charts
            .iter()
            .enumerate()
            .filter_map(|(index, chart)| chart.selected.then_some(index))
            .collect();
        self.message = None;
        self.progress = Some(ExportProgress {
            total: selected.len(),
            outcomes: Vec::new(),
        });
        let options = self.options.clone();
        let workspace = self.workspace.clone();
        let (sender, results) = mpsc::channel();
        self.job = Some(Job::Exporting(results));
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            for index in selected {
                let chart = &project.charts[index];
                let version = chart.has_version.then(|| chart.version.clone());
                let result = project.export(index, &options, &workspace);
                if sender
                    .send(ExportEvent::Outcome(ExportOutcome { version, result }))
                    .is_err()
                {
                    return;
                }
                wake();
            }
            project.clear_export_cache();
            let _ = sender.send(ExportEvent::Finished(project));
            wake();
        });
    }

    pub fn poll(&mut self) {
        match &self.job {
            Some(Job::Opening { results, .. }) => match results.try_recv() {
                Ok(result) => {
                    self.job = None;
                    match result {
                        Ok(project) => {
                            self.imported = Some(ImportedProject::new(project));
                            self.options.level = None;
                            self.options.difficulty = None;
                        }
                        Err(error) => self.message = Some(error),
                    }
                }
                Err(TryRecvError::Disconnected) => self.worker_disconnected(),
                Err(TryRecvError::Empty) => {}
            },
            Some(Job::Exporting(results)) => loop {
                match results.try_recv() {
                    Ok(ExportEvent::Outcome(outcome)) => {
                        if let Some(progress) = &mut self.progress {
                            progress.outcomes.push(outcome);
                        }
                    }
                    Ok(ExportEvent::Finished(project)) => {
                        if let Some(imported) = &mut self.imported {
                            imported.project = Some(project);
                        }
                        self.job = None;
                        break;
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.worker_disconnected();
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            },
            None => {}
        }
    }

    fn worker_disconnected(&mut self) {
        self.job = None;
        self.message = Some(Message::new("error.worker").into());
    }
}
