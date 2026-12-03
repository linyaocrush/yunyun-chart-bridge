use super::{
    Options,
    chart::{Chart, parse_chart},
    export, extension,
};
use crate::i18n::{Message, MessageContext};
use anyhow::{Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};
use zip::ZipArchive;

pub(super) enum Source {
    Archive {
        zip: Box<ZipArchive<fs::File>>,
        members: BTreeMap<String, usize>,
    },
    Directory(PathBuf),
}

pub struct Project {
    source: Source,
    pub path: PathBuf,
    pub charts: Vec<Chart>,
}

fn archive_bytes(zip: &mut ZipArchive<fs::File>, index: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_index(index)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn archive_asset_name(chart: &str, asset: &str) -> String {
    let folder = chart.rsplit_once('/').map_or("", |(parent, _)| parent);
    let asset = asset
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    if folder.is_empty() {
        asset.to_lowercase()
    } else {
        format!("{folder}/{asset}").to_lowercase()
    }
}

impl Project {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path
            .canonicalize()
            .with_message(|| Message::new("error.open_chart").arg("path", path.display()))?;
        let mut charts = Vec::new();
        let mut add_chart = |name: String, data: &[u8]| -> Result<()> {
            let chart = parse_chart(name.clone(), data)
                .with_message(|| Message::new("error.read_chart").arg("name", name))?;
            if let Some(chart) = chart {
                charts.push(chart);
            }
            Ok(())
        };
        let source = match extension(&path).as_str() {
            "osz" => {
                let mut zip = ZipArchive::new(fs::File::open(&path)?)?;
                let mut members = BTreeMap::new();
                for index in 0..zip.len() {
                    let entry = zip.by_index(index)?;
                    if entry.is_dir() {
                        continue;
                    }
                    let name = entry.name().replace('\\', "/");
                    members.insert(name.to_lowercase(), index);
                }
                for (name, index) in &members {
                    if name.ends_with(".osu") {
                        add_chart(name.clone(), &archive_bytes(&mut zip, *index)?)?;
                    }
                }
                // Some packs put their shared title in Title and each song name in Version.
                let mut audio_by_title = BTreeMap::new();
                for chart in &charts {
                    let asset = archive_asset_name(&chart.name, &chart.audio);
                    if let Some(&index) = members.get(&asset) {
                        let (first, multiple) = audio_by_title
                            .entry(chart.title.clone())
                            .or_insert((index, false));
                        *multiple |= *first != index;
                    }
                }
                for chart in &mut charts {
                    chart.version_is_song_title = chart.has_version
                        && audio_by_title
                            .get(&chart.title)
                            .is_some_and(|&(_, multiple)| multiple);
                }
                Source::Archive {
                    zip: Box::new(zip),
                    members,
                }
            }
            "osu" => {
                let parent = path.parent().message("error.chart_directory")?;
                add_chart(String::new(), &fs::read(&path)?)?;
                Source::Directory(parent.to_owned())
            }
            _ => bail!(Message::new("error.input_type")),
        };
        ensure!(!charts.is_empty(), Message::new("error.no_charts"));
        let speed = |version: &str| {
            version
                .split_once('x')
                .and_then(|(prefix, _)| prefix.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(f64::INFINITY)
        };
        charts.sort_by(|a, b| {
            speed(&a.version)
                .total_cmp(&speed(&b.version))
                .then(a.version.cmp(&b.version))
        });
        Ok(Self {
            source,
            path,
            charts,
        })
    }

    pub fn export(&mut self, index: usize, options: &Options, workspace: &Path) -> Result<PathBuf> {
        let chart = self.charts.get(index).message("error.stale_chart")?;
        export::write_song(chart, &mut self.source, options, workspace)
    }
}

impl Source {
    pub(super) fn asset(&mut self, chart: &str, asset: &str) -> Result<Option<Vec<u8>>> {
        let asset = asset.replace('\\', "/");
        let relative = Path::new(&asset);
        ensure!(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
            Message::new("error.invalid_asset").arg("asset", asset)
        );
        match self {
            Source::Archive { zip, members } => members
                .get(&archive_asset_name(chart, &asset))
                .map(|index| archive_bytes(zip, *index))
                .transpose(),
            Source::Directory(parent) => {
                let file = match parent.join(relative).canonicalize() {
                    Ok(file) => file,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(err) => return Err(err.into()),
                };
                ensure!(
                    file.starts_with(parent.as_path()),
                    Message::new("error.asset_outside").arg("asset", asset)
                );
                Ok(Some(fs::read(file)?))
            }
        }
    }
}
