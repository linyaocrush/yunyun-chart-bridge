mod audio;
mod chart;
mod export;
mod project;
mod resource;
mod schema;
#[cfg(test)]
mod tests;

pub use project::Project;
use std::{
    env,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

pub const LEVELS: [u8; 4] = [1, 3, 4, 5];
pub const DIFFICULTIES: RangeInclusive<u8> = 1..=20;

#[derive(Clone)]
pub struct Options {
    pub output: PathBuf,
    pub level: Option<u8>,
    pub difficulty: Option<u8>,
    pub offset_ms: f64,
    pub ffmpeg: Option<PathBuf>,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn workspace() -> PathBuf {
    if let Ok(executable) = env::current_exe()
        && let Some(directory) = executable.parent()
    {
        if directory
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "target")
            && let Some(root) = directory.parent().and_then(Path::parent)
            && root.join("Cargo.toml").is_file()
        {
            return root.to_owned();
        }
        return directory.to_owned();
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn is_workspace_directory(path: &Path, workspace: &Path) -> bool {
    matches!((workspace.canonicalize(), path.canonicalize()), (Ok(root), Ok(path)) if path.starts_with(&root) && path.is_dir())
}

pub fn system_ffmpeg() -> Option<PathBuf> {
    let filename = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    env::var_os("PATH")
        .into_iter()
        .flat_map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(filename))
        .find(|file| file.is_file())
}
