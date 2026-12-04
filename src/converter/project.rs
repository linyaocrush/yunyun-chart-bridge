use super::{
    Options,
    audio::AudioCache,
    chart::{Chart, parse_chart},
    export, extension,
    resource::{
        MAX_ARCHIVE_BYTES, MAX_ARCHIVE_ENTRIES, MAX_CHART_BYTES, MAX_CHARTS, MAX_TOTAL_CHART_BYTES,
        check_size, copy_limited, read_limited,
    },
};
use crate::i18n::{Message, MessageContext};
use anyhow::{Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};
use zip::ZipArchive;

pub(super) enum Source {
    Archive {
        zip: Box<ZipArchive<fs::File>>,
        members: BTreeMap<String, usize>,
        file: fs::File,
        size: u64,
        modified: Option<SystemTime>,
    },
    Directory(PathBuf),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum AssetKey {
    Archive(usize),
    File {
        path: PathBuf,
        size: u64,
        modified: Option<SystemTime>,
    },
}

pub(super) struct Asset {
    pub(super) key: AssetKey,
    name: String,
    limit: u64,
}

pub struct Project {
    source: Source,
    audio_cache: AudioCache,
    pub path: PathBuf,
    pub charts: Vec<Chart>,
    pub warnings: Vec<anyhow::Error>,
}

fn chart_bytes(zip: &mut ZipArchive<fs::File>, index: usize, name: &str) -> Result<Vec<u8>> {
    let entry = zip.by_index(index)?;
    check_size(entry.size(), MAX_CHART_BYTES, name)?;
    read_limited(entry, MAX_CHART_BYTES, name)
}

fn check_archive_snapshot(file: &fs::File, size: u64, modified: Option<SystemTime>) -> Result<()> {
    let metadata = file.metadata()?;
    ensure!(
        metadata.len() == size && metadata.modified().ok() == modified,
        Message::new("error.asset_changed").arg("asset", ".osz")
    );
    Ok(())
}

fn relative_asset_name(name: &str) -> Result<String> {
    ensure!(
        !name.starts_with(['/', '\\']),
        Message::new("error.invalid_asset").arg("asset", name)
    );
    let mut parts = Vec::new();
    for part in name.split(['/', '\\']) {
        ensure!(
            part != ".." && !part.contains(':') && !part.chars().any(char::is_control),
            Message::new("error.invalid_asset").arg("asset", name)
        );
        if !part.is_empty() && part != "." {
            parts.push(part);
        }
    }
    ensure!(
        !parts.is_empty(),
        Message::new("error.invalid_asset").arg("asset", name)
    );
    Ok(parts.join("/"))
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

fn playback_rate(version: &str) -> Option<f64> {
    version
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.' && ch != '×')
        .find_map(|word| {
            word.strip_suffix(['x', 'X', '×'])
                .and_then(|rate| rate.parse::<f64>().ok())
                .filter(|rate| rate.is_finite() && *rate > 0.0)
        })
}

fn is_speed_variant(version: &str) -> bool {
    playback_rate(version).is_some()
        || version
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|word| {
                matches!(
                    word.to_ascii_lowercase().as_str(),
                    "dt" | "ht" | "nc" | "nightcore"
                )
            })
}

impl Project {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path
            .canonicalize()
            .with_message(|| Message::new("error.open_chart").arg("path", path.display()))?;
        let mut charts = Vec::new();
        let mut warnings = Vec::new();
        let source = match extension(&path).as_str() {
            "osz" => {
                let file = fs::File::open(&path)?;
                let metadata = file.metadata()?;
                let mut zip = ZipArchive::new(file.try_clone()?)?;
                ensure!(
                    zip.len() <= MAX_ARCHIVE_ENTRIES,
                    Message::new("error.archive_entries").arg("limit", MAX_ARCHIVE_ENTRIES)
                );
                let mut members = BTreeMap::new();
                let mut total_size = 0_u64;
                let mut chart_count = 0;
                let mut total_chart_size = 0_u64;
                for index in 0..zip.len() {
                    // Index metadata without constructing a decoder for unrelated assets.
                    // Unsupported compression in one chart is reported per chart below.
                    let entry = zip.by_index_raw(index)?;
                    if entry.is_dir() {
                        continue;
                    }
                    ensure!(
                        entry.size() <= MAX_ARCHIVE_BYTES.saturating_sub(total_size),
                        Message::new("error.archive_size").arg("limit", MAX_ARCHIVE_BYTES)
                    );
                    total_size += entry.size();
                    let name = relative_asset_name(entry.name())?.to_lowercase();
                    if name.ends_with(".osu") {
                        chart_count += 1;
                        ensure!(
                            chart_count <= MAX_CHARTS,
                            Message::new("error.chart_count_limit").arg("limit", MAX_CHARTS)
                        );
                        // Oversized individual charts are skipped below. Bound the combined
                        // size of charts that could actually be parsed and retained in memory.
                        if entry.size() <= MAX_CHART_BYTES {
                            total_chart_size += entry.size();
                            check_size(total_chart_size, MAX_TOTAL_CHART_BYTES, "*.osu")?;
                        }
                    }
                    ensure!(
                        members.insert(name.clone(), index).is_none(),
                        Message::new("error.duplicate_asset").arg("asset", name)
                    );
                }
                for (name, index) in &members {
                    if name.ends_with(".osu") {
                        let chart = chart_bytes(&mut zip, *index, name)
                            .and_then(|bytes| parse_chart(name.clone(), &bytes))
                            .with_message(|| Message::new("error.read_chart").arg("name", name));
                        match chart {
                            Ok(Some(chart)) => charts.push(chart),
                            Ok(None) => {}
                            Err(error) => warnings.push(error),
                        }
                    }
                }
                // Some packs put their shared title in Title and each song name in Version.
                let mut audio_by_title = BTreeMap::new();
                for chart in &charts {
                    let asset = archive_asset_name(&chart.name, &chart.audio);
                    if let Some(&index) = members.get(&asset) {
                        let (first, multiple, speed_variant) = audio_by_title
                            .entry(chart.title.clone())
                            .or_insert((index, false, false));
                        *multiple |= *first != index;
                        *speed_variant |= is_speed_variant(&chart.version);
                    }
                }
                for chart in &mut charts {
                    chart.version_is_song_title = chart.has_version
                        && audio_by_title.get(&chart.title).is_some_and(
                            |&(_, multiple, speed_variant)| multiple && !speed_variant,
                        );
                }
                Source::Archive {
                    zip: Box::new(zip),
                    members,
                    file,
                    size: metadata.len(),
                    modified: metadata.modified().ok(),
                }
            }
            "osu" => {
                let parent = path.parent().message("error.chart_directory")?;
                let file = fs::File::open(&path)?;
                check_size(
                    file.metadata()?.len(),
                    MAX_CHART_BYTES,
                    &path.to_string_lossy(),
                )?;
                let bytes = read_limited(file, MAX_CHART_BYTES, &path.to_string_lossy())?;
                if let Some(chart) = parse_chart(String::new(), &bytes)
                    .with_message(|| Message::new("error.read_chart").arg("name", path.display()))?
                {
                    charts.push(chart);
                }
                Source::Directory(parent.to_owned())
            }
            _ => bail!(Message::new("error.input_type")),
        };
        if charts.is_empty() {
            if let Some(error) = warnings.into_iter().next() {
                return Err(error).message("error.no_charts");
            }
            bail!(Message::new("error.no_charts"));
        }
        charts.sort_by(|a, b| {
            playback_rate(&a.version)
                .unwrap_or(f64::INFINITY)
                .total_cmp(&playback_rate(&b.version).unwrap_or(f64::INFINITY))
                .then(a.version.cmp(&b.version))
        });
        Ok(Self {
            source,
            audio_cache: AudioCache::default(),
            path,
            charts,
            warnings,
        })
    }

    pub fn export(&mut self, index: usize, options: &Options, workspace: &Path) -> Result<PathBuf> {
        let chart = self.charts.get(index).message("error.stale_chart")?;
        export::write_song(
            chart,
            &mut self.source,
            &mut self.audio_cache,
            options,
            workspace,
        )
    }

    pub fn clear_export_cache(&mut self) {
        self.audio_cache.clear();
    }
}

impl Source {
    pub(super) fn asset(&mut self, chart: &str, asset: &str, limit: u64) -> Result<Option<Asset>> {
        let asset = relative_asset_name(asset)?;
        match self {
            Source::Archive {
                zip,
                members,
                file,
                size,
                modified,
            } => {
                check_archive_snapshot(file, *size, *modified)?;
                let Some(&index) = members.get(&archive_asset_name(chart, &asset)) else {
                    return Ok(None);
                };
                check_size(zip.by_index_raw(index)?.size(), limit, &asset)?;
                Ok(Some(Asset {
                    key: AssetKey::Archive(index),
                    name: asset,
                    limit,
                }))
            }
            Source::Directory(parent) => {
                let file = match parent.join(&asset).canonicalize() {
                    Ok(file) => file,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(err) => return Err(err.into()),
                };
                ensure!(
                    file.starts_with(parent.as_path()),
                    Message::new("error.asset_outside").arg("asset", asset)
                );
                let metadata = file.metadata()?;
                ensure!(
                    metadata.is_file(),
                    Message::new("error.invalid_asset").arg("asset", &asset)
                );
                check_size(metadata.len(), limit, &asset)?;
                Ok(Some(Asset {
                    key: AssetKey::File {
                        path: file,
                        size: metadata.len(),
                        modified: metadata.modified().ok(),
                    },
                    name: asset,
                    limit,
                }))
            }
        }
    }

    fn with_asset<T>(
        &mut self,
        asset: &Asset,
        read: impl FnOnce(&mut dyn Read) -> Result<T>,
    ) -> Result<T> {
        match (self, &asset.key) {
            (
                Source::Archive {
                    zip,
                    file,
                    size,
                    modified,
                    ..
                },
                AssetKey::Archive(index),
            ) => {
                check_archive_snapshot(file, *size, *modified)?;
                let mut entry = zip.by_index(*index)?;
                check_size(entry.size(), asset.limit, &asset.name)?;
                read(&mut entry)
            }
            (
                Source::Directory(parent),
                AssetKey::File {
                    path,
                    size,
                    modified,
                },
            ) => {
                let path = path.canonicalize()?;
                ensure!(
                    path.starts_with(parent),
                    Message::new("error.asset_outside").arg("asset", &asset.name)
                );
                let mut file = fs::File::open(path)?;
                let metadata = file.metadata()?;
                ensure!(
                    metadata.is_file()
                        && metadata.len() == *size
                        && metadata.modified().ok() == *modified,
                    Message::new("error.asset_changed").arg("asset", &asset.name)
                );
                check_size(metadata.len(), asset.limit, &asset.name)?;
                read(&mut file)
            }
            _ => bail!(Message::new("error.invalid_asset").arg("asset", &asset.name)),
        }
    }

    pub(super) fn copy_asset(&mut self, asset: &Asset, destination: &Path) -> Result<()> {
        self.with_asset(asset, |reader| {
            let output = fs::File::create(destination)?;
            copy_limited(reader, output, asset.limit, &asset.name)
        })
    }
}
