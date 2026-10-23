use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::fs::MetadataExt;

use anyhow::{Context, Result};

/// Opens the DRM render node with device number `device`, as linux-dmabuf feedback names it.
pub fn open(device: u64) -> Result<File> {
    let entries = fs::read_dir("/dev/dri").context("list /dev/dri")?;
    let path = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
        .map(|entry| entry.path())
        .find(|path| {
            fs::metadata(path)
                .is_ok_and(|meta| meta.file_type().is_char_device() && meta.rdev() == device)
        })
        .with_context(|| format!("no render node with device number {device:#x}"))?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))
}
