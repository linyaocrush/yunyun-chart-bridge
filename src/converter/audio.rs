use super::{
    project::{Asset, AssetKey, Source},
    resource::{MAX_AUDIO_BYTES, check_size},
    schema::AUDIO_FILENAME,
    system_ffmpeg,
};
use crate::i18n::{Message, MessageContext};
use anyhow::{Result, ensure};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

const TRANSCODE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const STDERR_LIMIT: usize = 64 * 1024;
const MAX_CACHE_ENTRIES: usize = 8;
const MAX_CACHE_BYTES: u64 = MAX_AUDIO_BYTES;

struct CachedAudio {
    asset: AssetKey,
    encoder: Option<PathBuf>,
    directory: tempfile::TempDir,
    size: u64,
}

#[derive(Default)]
pub(super) struct AudioCache {
    output: PathBuf,
    entries: VecDeque<CachedAudio>,
    size: u64,
}

impl AudioCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.size = 0;
    }

    pub(super) fn copy_audio(
        &mut self,
        source: &mut Source,
        asset: &Asset,
        output: &Path,
        package: &Path,
        ffmpeg: Option<&Path>,
    ) -> Result<()> {
        if self.output != output {
            self.clear();
            self.output = output.to_owned();
        }
        let encoder = ffmpeg.map(Path::to_owned).or_else(system_ffmpeg);
        if let Some(index) = self
            .entries
            .iter()
            .position(|cached| cached.asset == asset.key && cached.encoder == encoder)
        {
            let cached = self.entries.remove(index).unwrap();
            let result = fs::copy(
                cached.directory.path().join(AUDIO_FILENAME),
                package.join(AUDIO_FILENAME),
            );
            self.entries.push_back(cached);
            result?;
            return Ok(());
        }

        // Cache on disk, not in memory, and only inside the validated output directory.
        let directory = tempfile::Builder::new()
            .prefix(".audio-cache-")
            .tempdir_in(output)?;
        source.copy_asset(asset, &directory.path().join("source-audio"))?;
        write_audio(directory.path(), encoder.as_deref())?;
        let audio = directory.path().join(AUDIO_FILENAME);
        let size = audio.metadata()?.len();
        fs::copy(audio, package.join(AUDIO_FILENAME))?;
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_CACHE_ENTRIES || self.size + size > MAX_CACHE_BYTES)
        {
            self.size -= self.entries.pop_front().unwrap().size;
        }
        self.size += size;
        self.entries.push_back(CachedAudio {
            asset: asset.key.clone(),
            encoder,
            directory,
            size,
        });
        Ok(())
    }
}

struct RunningChild(Child);

impl Drop for RunningChild {
    fn drop(&mut self) {
        // Also reap the child when waiting, reading its logs, or validating output fails.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn read_tail(mut reader: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut tail = VecDeque::with_capacity(limit);
    let mut buffer = [0; 8192];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok(tail.into_iter().collect());
        }
        let overflow = (tail.len() + count).saturating_sub(limit);
        tail.drain(..overflow.min(tail.len()));
        tail.extend(&buffer[count.saturating_sub(limit)..count]);
    }
}

fn run_with_timeout(command: &mut Command, timeout: Duration) -> Result<(ExitStatus, Vec<u8>)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = RunningChild(command.spawn().message("error.start_ffmpeg")?);
    let stderr = child.0.stderr.take().expect("stderr was piped");
    let logs = thread::Builder::new()
        .name("ffmpeg-stderr".into())
        .spawn(move || read_tail(stderr, STDERR_LIMIT))?;
    let start = Instant::now();
    let status: Result<ExitStatus> = loop {
        match child.0.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => {
                break Err(Message::new("error.ffmpeg_timeout")
                    .arg("seconds", timeout.as_secs())
                    .into());
            }
            Err(error) => break Err(error.into()),
        }
    };
    // Stop the child before joining the reader, including on timeout and I/O errors.
    drop(child);
    let stderr = logs
        .join()
        .map_err(|_| Message::new("error.ffmpeg_log"))??;
    Ok((status?, stderr))
}

pub(super) fn write_audio(directory: &Path, ffmpeg: Option<&Path>) -> Result<()> {
    let input = directory.join("source-audio");
    let mut header = Vec::new();
    fs::File::open(&input)?.take(512).read_to_end(&mut header)?;
    if is_vorbis(&header) {
        fs::rename(input, directory.join(AUDIO_FILENAME))?;
        return Ok(());
    }
    let ffmpeg = ffmpeg
        .map(Path::to_owned)
        .or_else(system_ffmpeg)
        .message("error.need_ffmpeg")?;
    let ffmpeg = ffmpeg.canonicalize().message("error.missing_ffmpeg")?;
    ensure!(ffmpeg.is_file(), Message::new("error.missing_ffmpeg"));
    let mut command = Command::new(ffmpeg);
    command.current_dir(directory).args([
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-i",
        "source-audio",
        "-map",
        "0:a:0",
        "-c:a",
        "libvorbis",
        "-q:a",
        "5",
    ]);
    command.args(["-fs", &(MAX_AUDIO_BYTES + 1).to_string(), AUDIO_FILENAME]);
    let (status, stderr) = run_with_timeout(&mut command, TRANSCODE_TIMEOUT)?;
    ensure!(
        status.success(),
        Message::new("error.ffmpeg_conversion")
            .arg("status", status)
            .arg("detail", String::from_utf8_lossy(&stderr).trim())
    );
    ensure!(
        directory
            .join(AUDIO_FILENAME)
            .metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0),
        Message::new("error.ffmpeg_no_output")
    );
    check_size(
        directory.join(AUDIO_FILENAME).metadata()?.len(),
        MAX_AUDIO_BYTES,
        AUDIO_FILENAME,
    )?;
    header.clear();
    fs::File::open(directory.join(AUDIO_FILENAME))?
        .take(512)
        .read_to_end(&mut header)?;
    ensure!(is_vorbis(&header), Message::new("error.ffmpeg_no_output"));
    fs::remove_file(input)?;
    Ok(())
}

fn is_vorbis(header: &[u8]) -> bool {
    if header.len() < 27 || &header[..4] != b"OggS" || header[4] != 0 || header[5] & 2 == 0 {
        return false;
    }
    let segments = usize::from(header[26]);
    let packet_start = 27 + segments;
    if segments == 0 || header.len() < packet_start + 30 || header[27] < 30 {
        return false;
    }
    let packet = &header[packet_start..packet_start + 30];
    &packet[..7] == b"\x01vorbis"
        && packet[7..11] == [0; 4]
        && packet[11] > 0
        && u32::from_le_bytes(packet[12..16].try_into().unwrap()) > 0
        && (6..=13).contains(&(packet[28] & 15))
        && (packet[28] >> 4) >= (packet[28] & 15)
        && (packet[28] >> 4) <= 13
        && packet[29] & 1 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_only_the_bounded_tail_of_stderr() -> Result<()> {
        let input: Vec<_> = (0..100_000).map(|value| (value % 251) as u8).collect();
        assert_eq!(read_tail(input.as_slice(), 1000)?, input[99_000..]);
        assert!(read_tail(input.as_slice(), 0)?.is_empty());
        Ok(())
    }

    #[test]
    fn identifies_vorbis_packets_instead_of_arbitrary_magic_bytes() {
        assert!(is_vorbis(include_bytes!(
            "../../tests/fixtures/silence.ogg"
        )));
        assert!(!is_vorbis(b"OggS\0\x01vorbis"));
        assert!(!is_vorbis(&[0; 512]));
        let header = include_bytes!("../../tests/fixtures/silence.ogg");
        for length in 0..57 {
            assert!(!is_vorbis(&header[..length]));
        }
    }

    #[test]
    fn bounds_disk_cache_entries_and_cleans_up_when_output_changes() -> Result<()> {
        let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let root = scratch.path().canonicalize()?;
        let mut source = Source::Directory(root.clone());
        let mut cache = AudioCache::default();
        let output = root.join("output");
        fs::create_dir(&output)?;
        let mut first_cache = PathBuf::new();
        for index in 0..=MAX_CACHE_ENTRIES {
            let name = format!("audio-{index}.ogg");
            fs::write(
                root.join(&name),
                include_bytes!("../../tests/fixtures/silence.ogg"),
            )?;
            let asset = source.asset("", &name, MAX_AUDIO_BYTES)?.unwrap();
            let package = root.join(format!("package-{index}"));
            fs::create_dir(&package)?;
            cache.copy_audio(&mut source, &asset, &output, &package, None)?;
            if index == 0 {
                first_cache = cache.entries[0].directory.path().to_owned();
            }
            assert!(cache.entries.len() <= MAX_CACHE_ENTRIES);
            assert!(cache.size <= MAX_CACHE_BYTES);
        }
        assert!(!first_cache.exists());
        let next_output = root.join("other-output");
        fs::create_dir(&next_output)?;
        let package = root.join("last-package");
        fs::create_dir(&package)?;
        let asset = source.asset("", "audio-0.ogg", MAX_AUDIO_BYTES)?.unwrap();
        cache.copy_audio(&mut source, &asset, &next_output, &package, None)?;
        assert_eq!(fs::read_dir(&output)?.count(), 0);
        assert_eq!(cache.entries.len(), 1);
        cache.clear();
        assert_eq!(fs::read_dir(&next_output)?.count(), 0);
        Ok(())
    }

    #[test]
    fn child_fixture() {
        if let Some(path) = std::env::var_os("YUNYUN_TIMEOUT_TEST_CHILD") {
            fs::write(path, b"started").unwrap();
            thread::sleep(Duration::from_secs(60));
        }
        if std::env::var_os("YUNYUN_STDERR_TEST_CHILD").is_some() {
            use std::io::Write;
            let mut stderr = io::stderr().lock();
            stderr.write_all(&vec![b'x'; STDERR_LIMIT * 4]).unwrap();
            stderr.write_all(b"\nlast diagnostic line\n").unwrap();
            std::process::exit(42);
        }
    }

    #[test]
    fn terminates_and_reaps_a_timed_out_child() -> Result<()> {
        let scratch = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args([
                "--exact",
                "converter::audio::tests::child_fixture",
                "--nocapture",
            ])
            .env("YUNYUN_TIMEOUT_TEST_CHILD", scratch.path().join("started"));
        let start = Instant::now();
        let error = run_with_timeout(&mut command, Duration::from_millis(300)).unwrap_err();
        assert!(error.to_string().contains("error.ffmpeg_timeout"));
        assert!(start.elapsed() < Duration::from_secs(10));
        Ok(())
    }

    #[test]
    fn drains_large_stderr_without_deadlocking_and_reports_the_exit_status() -> Result<()> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args([
                "--exact",
                "converter::audio::tests::child_fixture",
                "--nocapture",
            ])
            .env("YUNYUN_STDERR_TEST_CHILD", "1");
        let (status, stderr) = run_with_timeout(&mut command, Duration::from_secs(10))?;
        assert_eq!(status.code(), Some(42));
        assert_eq!(stderr.len(), STDERR_LIMIT);
        assert!(stderr.ends_with(b"\nlast diagnostic line\n"));
        Ok(())
    }
}
