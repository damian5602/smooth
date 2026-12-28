//! Atomic per-user snapshots. A damaged or incomplete file is never used for search.
use crate::scoped_crypt;
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use smooth_core::file_index::Catalog;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const LIMIT: usize = 64 << 20;
static WRITE: Mutex<()> = Mutex::new(());

fn scope(block: usize) -> String {
    format!("Smooth file index v1\n{block}")
}

pub fn load(path: &Path, roots: &[PathBuf]) -> Option<Catalog> {
    let mut f = File::open(path).ok()?;
    let mut catalog = Catalog::default();
    let mut block = 0;
    loop {
        let mut size = [0; 4];
        f.read_exact(&mut size).ok()?;
        let n = u32::from_le_bytes(size) as usize;
        if !(1..=LIMIT).contains(&n) {
            return None;
        }
        let mut bytes = vec![0; n];
        f.read_exact(&mut bytes).ok()?;
        let data = scoped_crypt(&scope(block), &bytes, false).ok()?;
        if data == b"end" {
            if f.read(&mut size).ok()? != 0 {
                return None;
            }
            return catalog.finish_restore(roots);
        }
        let mut batch = Vec::new();
        ZlibDecoder::new(data.as_slice()).take(LIMIT as u64 + 1).read_to_end(&mut batch).ok()?;
        if batch.len() > LIMIT {
            return None;
        }
        catalog.restore_batch(&batch, roots)?;
        block += 1;
    }
}

pub fn save(path: &Path, catalog: &Catalog, mut proceed: impl FnMut() -> bool) -> io::Result<()> {
    let _guard = WRITE.lock().unwrap();
    let tmp = path.with_extension("tmp");
    let mut write = || {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut f = File::create(&tmp)?;
        let mut block = 0;
        let mut append = |batch: &[u8]| {
            if !proceed() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let bytes = scoped_crypt(&scope(block), batch, true).map_err(io::Error::other)?;
            if bytes.len() > LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            f.write_all(&(bytes.len() as u32).to_le_bytes())?;
            f.write_all(&bytes)?;
            block += 1;
            Ok(())
        };
        catalog.write_snapshot(|batch| {
            if batch.len() > LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(batch)?;
            append(&encoder.finish()?)
        })?;
        append(b"end")?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn clear(path: &Path) {
    let _guard = WRITE.lock().unwrap();
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("tmp"));
}
