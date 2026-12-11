use std::{
    fs::{File, OpenOptions},
    io,
    ops::Range,
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::RwLock,
};

use anyhow::{ensure, Context, Result};
use librqbit::{
    storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage},
    ManagedTorrentShared, TorrentMetadata,
};

#[derive(Clone)]
pub struct CacheFactory {
    pub path: PathBuf,
    pub video_index: usize,
}

impl StorageFactory for CacheFactory {
    type Storage = Cache;

    fn create(&self, _: &ManagedTorrentShared, meta: &TorrentMetadata) -> Result<Cache> {
        let video = meta
            .file_infos
            .get(self.video_index)
            .context("File video mancante")?;
        let piece = u64::from(meta.lengths.default_piece_length());
        ensure!(piece > 0, "Dimensione dei pezzi non valida");

        // A piece can overlap the video and neighbouring files. Keep those
        // bytes too, so librqbit can verify the piece against its original hash.
        let start = video.offset_in_torrent / piece * piece;
        let end = (video.offset_in_torrent + video.len)
            .div_ceil(piece)
            .saturating_mul(piece)
            .min(meta.lengths.total_length());
        let files = meta
            .file_infos
            .iter()
            .map(|f| f.offset_in_torrent..f.offset_in_torrent + f.len)
            .collect();
        let file = OpenOptions::new()
            .mode(0o600)
            .read(true)
            .write(true)
            .create_new(true)
            .open(&self.path)
            .context("Impossibile creare il file di cache sulla TV")?;
        Ok(Cache {
            file: RwLock::new(Some(file)),
            files,
            window: start..end,
        })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

pub struct Cache {
    file: RwLock<Option<File>>,
    files: Vec<Range<u64>>,
    window: Range<u64>,
}

impl Cache {
    fn offset(&self, id: usize, offset: u64, size: usize) -> io::Result<u64> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
        let file = self.files.get(id).ok_or_else(invalid)?;
        let start = file.start.checked_add(offset).ok_or_else(invalid)?;
        let end = start.checked_add(size as u64).ok_or_else(invalid)?;
        if start < self.window.start || end > self.window.end || end > file.end {
            return Err(invalid());
        }
        Ok(start - self.window.start)
    }
}

impl TorrentStorage for Cache {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> Result<()> {
        Ok(())
    }

    fn pread_exact(&self, id: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        let offset = self.offset(id, offset, buf.len())?;
        self.file
            .read()
            .unwrap()
            .as_ref()
            .context("Cache chiusa")?
            .read_exact_at(buf, offset)?;
        Ok(())
    }

    fn pwrite_all(&self, id: usize, offset: u64, buf: &[u8]) -> Result<()> {
        let offset = self.offset(id, offset, buf.len())?;
        self.file
            .read()
            .unwrap()
            .as_ref()
            .context("Cache chiusa")?
            .write_all_at(buf, offset)?;
        Ok(())
    }

    fn remove_file(&self, _: usize, _: &Path) -> Result<()> {
        Ok(()) // The worker removes its private directory when it exits.
    }

    fn remove_directory_if_empty(&self, _: &Path) -> Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, _: usize, _: u64) -> Result<()> {
        Ok(()) // Grow the sparse cache only as pieces arrive.
    }

    fn take(&self) -> Result<Box<dyn TorrentStorage>> {
        let file = self.file.write().unwrap().take().context("Cache chiusa")?;
        Ok(Box::new(Self {
            file: RwLock::new(Some(file)),
            files: self.files.clone(),
            window: self.window.clone(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pieces_overlapping_the_video_fit_in_the_cache() {
        let cache = Cache {
            file: RwLock::new(None),
            files: vec![0..19, 19..37, 37..60],
            window: 16..48,
        };
        assert_eq!(cache.offset(0, 16, 3).unwrap(), 0);
        assert_eq!(cache.offset(1, 0, 18).unwrap(), 3);
        assert_eq!(cache.offset(2, 0, 11).unwrap(), 21);
        assert!(cache.offset(0, 15, 1).is_err());
        assert!(cache.offset(1, 17, 2).is_err());
        assert!(cache.offset(2, 10, 2).is_err());
    }
}
