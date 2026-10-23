use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wayai_core::{GoldenName, Region, Resolution, ScreenPoint};

use crate::golden::{Golden, GoldenMeta, RegionMeta};
use crate::golden_error::GoldenError;
use crate::image;

/// Golden screenshots in a directory, as `<name>.png` plus `<name>.json`. They outlive the
/// session, so later runs (and replays) can assert against them.
#[derive(Debug, Clone)]
pub struct GoldenStore {
    dir: PathBuf,
}

impl GoldenStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Saves `golden`, replacing one with the same name. Returns whether it replaced one.
    ///
    /// # Errors
    /// The directory or files cannot be written, or the image cannot be encoded.
    pub fn save(&self, golden: &Golden) -> Result<bool, GoldenError> {
        let io = |source| GoldenError::Io {
            dir: self.dir.clone(),
            source,
        };
        fs::create_dir_all(&self.dir).map_err(io)?;
        let (png_path, meta_path) = self.paths(&golden.name);
        let replaced = png_path.exists();
        let png = image::encode_png(&golden.image).map_err(|err| GoldenError::Corrupt {
            name: golden.name.clone(),
            reason: err.to_string(),
        })?;
        let meta =
            serde_json::to_vec_pretty(&meta_of(golden)).map_err(|err| GoldenError::Corrupt {
                name: golden.name.clone(),
                reason: err.to_string(),
            })?;
        write_atomically(&png_path, &png).map_err(io)?;
        write_atomically(&meta_path, &meta).map_err(io)?;
        Ok(replaced)
    }

    /// The golden saved as `name`.
    ///
    /// # Errors
    /// There is no such golden, or its files are unreadable.
    pub fn load(&self, name: &GoldenName) -> Result<Golden, GoldenError> {
        let (png_path, meta_path) = self.paths(name);
        if !png_path.exists() {
            return Err(GoldenError::NotFound {
                name: name.clone(),
                dir: self.dir.clone(),
            });
        }
        let corrupt = |reason: String| GoldenError::Corrupt {
            name: name.clone(),
            reason,
        };
        let png = fs::read(&png_path).map_err(|err| corrupt(err.to_string()))?;
        let meta = fs::read(&meta_path).map_err(|err| corrupt(err.to_string()))?;
        let meta: GoldenMeta =
            serde_json::from_slice(&meta).map_err(|err| corrupt(err.to_string()))?;
        let image = image::decode_png(&png).map_err(corrupt)?;
        let screen: Resolution = meta
            .screen
            .parse()
            .map_err(|err: wayai_core::ResolutionError| corrupt(err.to_string()))?;
        let region = meta.region.map(region_of).transpose().map_err(corrupt)?;
        Ok(Golden {
            name: name.clone(),
            image,
            screen,
            region,
            saved_at: UNIX_EPOCH + Duration::from_secs(meta.saved_unix),
        })
    }

    /// Every golden, by name. A missing directory means there are none.
    ///
    /// # Errors
    /// The directory or a golden in it cannot be read.
    pub fn list(&self) -> Result<Vec<Golden>, GoldenError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(GoldenError::Io {
                    dir: self.dir.clone(),
                    source,
                });
            }
        };
        let mut names: Vec<GoldenName> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension()? == "png").then_some(())?;
                GoldenName::new(path.file_stem()?.to_str()?).ok()
            })
            .collect();
        names.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        names.iter().map(|name| self.load(name)).collect()
    }

    fn paths(&self, name: &GoldenName) -> (PathBuf, PathBuf) {
        let base = self.dir.join(name.as_str());
        (base.with_extension("png"), base.with_extension("json"))
    }
}

fn meta_of(golden: &Golden) -> GoldenMeta {
    GoldenMeta {
        screen: golden.screen.to_string(),
        region: golden.region.map(|region| RegionMeta {
            x: region.origin().x(),
            y: region.origin().y(),
            width: region.size().width(),
            height: region.size().height(),
        }),
        saved_unix: golden
            .saved_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    }
}

fn region_of(meta: RegionMeta) -> Result<Region, String> {
    let size = Resolution::new(meta.width, meta.height).map_err(|err| err.to_string())?;
    Ok(Region::new(ScreenPoint::new(meta.x, meta.y), size))
}

/// Writes through a temporary file, so a crash never leaves half a golden.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

/// Seconds since `time`, for listings.
pub fn age_secs(time: SystemTime) -> u64 {
    SystemTime::now()
        .duration_since(time)
        .map_or(0, |age| age.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wayai_core::Screenshot;

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wayai-goldens-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn golden(name: &str) -> Golden {
        let size = Resolution::new(2, 2).unwrap();
        Golden {
            name: GoldenName::new(name).unwrap(),
            image: Screenshot::new(size, [9, 8, 7, 255].repeat(4)).unwrap(),
            screen: Resolution::new(64, 48).unwrap(),
            region: Some(Region::new(ScreenPoint::new(3, 4), size)),
            saved_at: UNIX_EPOCH + Duration::from_secs(1_000),
        }
    }

    #[test]
    fn saved_goldens_load_back_and_are_listed() {
        let dir = temp_dir("roundtrip");
        let store = GoldenStore::new(&dir);

        assert!(!store.save(&golden("b")).unwrap());
        assert!(store.save(&golden("b")).unwrap(), "saving again replaces");
        store.save(&golden("a")).unwrap();
        let loaded = store.load(&GoldenName::new("b").unwrap()).unwrap();

        assert_eq!(loaded.image, golden("b").image);
        assert_eq!(loaded.region, golden("b").region);
        assert_eq!(loaded.screen, golden("b").screen);
        let names: Vec<String> = store
            .list()
            .unwrap()
            .iter()
            .map(|g| g.name.to_string())
            .collect();
        assert_eq!(names, ["a", "b"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_goldens_and_directories_are_reported() {
        let store = GoldenStore::new(temp_dir("missing"));

        assert!(store.list().unwrap().is_empty());
        let err = store.load(&GoldenName::new("nope").unwrap()).unwrap_err();
        assert!(
            err.to_string().contains("save one with save_golden"),
            "{err}"
        );
    }
}
