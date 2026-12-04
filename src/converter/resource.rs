use crate::i18n::Message;
use anyhow::{Result, ensure};
use std::io::{self, Read, Write};

pub(super) const MAX_CHART_BYTES: u64 = 16 * 1024 * 1024;
pub(super) const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const MAX_COVER_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
pub(super) const MAX_ARCHIVE_ENTRIES: usize = 10_000;
pub(super) const MAX_CHARTS: usize = 1024;
pub(super) const MAX_ARCHIVE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub(super) const MAX_TOTAL_CHART_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn check_size(size: u64, limit: u64, name: &str) -> Result<()> {
    ensure!(
        size <= limit,
        Message::new("error.resource_limit")
            .arg("name", name)
            .arg("limit", limit)
    );
    Ok(())
}

pub(super) fn read_limited(reader: impl Read, limit: u64, name: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    check_size(bytes.len() as u64, limit, name)?;
    Ok(bytes)
}

pub(super) fn copy_limited(
    reader: impl Read,
    mut writer: impl Write,
    limit: u64,
    name: &str,
) -> Result<()> {
    let size = io::copy(&mut reader.take(limit + 1), &mut writer)?;
    check_size(size, limit, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_limits_on_actual_bytes_read() -> Result<()> {
        assert_eq!(read_limited(&b"1234"[..], 4, "test")?, b"1234");
        assert!(read_limited(&b"12345"[..], 4, "test").is_err());
        let mut output = Vec::new();
        assert!(copy_limited(&b"123456789"[..], &mut output, 4, "test").is_err());
        assert_eq!(output, b"12345");
        Ok(())
    }
}
