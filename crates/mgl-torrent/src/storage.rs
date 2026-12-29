//! Validate all members before opening any for writing. Only a directory with
//! matching saved metadata may be resumed. The caller owns the directory and
//! must exclude other writers, including from outside the engine.
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use librqbit::{ByteBuf, TorrentMetaV1Info, ValidatedTorrentMetaV1Info, torrent_from_bytes};
use sha1w::ISha1;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path},
};

pub const CACHE: &str = ".mgl.resume";
const VERSION: &[u8] = b"MGLT1";
const HEADER: usize = VERSION.len() + 32;

fn checksum(source: &str, bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(VERSION);
    hash.update((source.len() as u64).to_be_bytes());
    hash.update(source.as_bytes());
    hash.update(bytes);
    hash.finalize().into()
}

/// Bind resume metadata to the complete original request. This prevents
/// accidentally reusing trackers from a different magnet for the same hash.
pub async fn load(path: &Path, source: &str) -> Result<Bytes> {
    let record = super::read_bounded(path, super::web::MAX_EXACT_SOURCE_BYTES + HEADER).await?;
    ensure!(
        record.len() > HEADER && record.starts_with(VERSION),
        "invalid torrent resume record"
    );
    let bytes = record.slice(HEADER..);
    ensure!(
        checksum(source, &bytes) == record[VERSION.len()..HEADER],
        "resume record damaged or source changed"
    );
    Ok(bytes)
}

const LOCK: &str = ".mgl.lock";

pub fn lock(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        "expected a dedicated torrent directory"
    );
    let path = root.join(LOCK);
    match fs::symlink_metadata(&path) {
        Ok(m) => ensure!(m.is_file(), "invalid torrent lock"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock().context("torrent directory busy")?;
    Ok(file)
}

pub fn save(root: &Path, source: &str, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(VERSION)?;
    tmp.write_all(&checksum(source, bytes))?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(root.join(CACHE))?;
    #[cfg(unix)]
    File::open(root)?.sync_all()?;
    Ok(())
}

pub fn inspect<'a>(
    root: &Path,
    info: TorrentMetaV1Info<ByteBuf<'a>>,
    only: Option<&[usize]>,
    resume: bool,
) -> Result<ValidatedTorrentMetaV1Info<ByteBuf<'a>>> {
    let info = info.validate()?;
    ensure!(
        info.info().pieces.as_ref().len() as u64 == u64::from(info.lengths().total_pieces()) * 20,
        "wrong number of piece hashes"
    );
    let selected = only.map(|ids| ids.iter().copied().collect::<HashSet<_>>());
    if let Some(ids) = &selected {
        let count = info.iter_file_details().count();
        ensure!(
            !ids.is_empty() && ids.iter().all(|id| *id < count),
            "invalid torrent file selection"
        );
    }
    ensure!(
        info.iter_file_details().enumerate().any(
            |(i, f)| !f.attrs().padding && selected.as_ref().is_none_or(|ids| ids.contains(&i))
        ),
        "no payload files selected"
    );
    let mut seen = HashSet::new();
    for file in info.iter_file_details().filter(|f| !f.attrs().padding) {
        let relative = file.filename.to_pathbuf();
        ensure!(
            seen.insert(relative.to_string_lossy().to_lowercase()),
            "ambiguous torrent filenames"
        );
        let mut path = root.to_owned();
        for c in relative.components() {
            let Component::Normal(name) = c else {
                bail!("invalid torrent path")
            };
            let s = name.to_string_lossy();
            ensure!(
                !s.to_ascii_lowercase().starts_with(".mgl.")
                    && !s.contains([':', '\0'])
                    && !s.ends_with([' ', '.']),
                "reserved torrent path"
            );
            path.push(name);
            match fs::symlink_metadata(&path) {
                Ok(m) => {
                    ensure!(m.is_file() || m.is_dir(), "unsafe torrent member");
                    #[cfg(unix)]
                    if m.is_file() {
                        use std::os::unix::fs::MetadataExt;
                        ensure!(m.nlink() == 1, "linked torrent member");
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        ensure!(path != root, "empty torrent path");
        if path.try_exists()? {
            let m = fs::metadata(path)?;
            ensure!(
                resume && m.is_file() && m.len() <= file.len,
                "refusing to overwrite an existing file"
            );
        }
    }
    Ok(info)
}

/// Recompute selected hashes without allowing the storage backend to resize
/// missing/truncated members. A boundary piece can span unselected neighbors.
pub fn verify(root: &Path, bytes: &[u8], only: Option<&[usize]>) -> Result<()> {
    let info = inspect(root, torrent_from_bytes(bytes)?.info.data, only, true)?;
    let selected = only.map(|ids| ids.iter().copied().collect::<HashSet<_>>());
    let files: Vec<_> = info.iter_file_details_ext().collect();
    let mut needed = vec![false; info.lengths().total_pieces() as usize];
    for (i, f) in files.iter().enumerate() {
        if selected.as_ref().is_none_or(|ids| ids.contains(&i)) && !f.details.attrs().padding {
            ensure!(
                fs::metadata(root.join(f.details.filename.to_pathbuf()))?.len() == f.details.len,
                "incomplete torrent member"
            );
            for p in f.pieces.clone() {
                needed[p as usize] = true;
            }
        }
    }
    let mut buffer = vec![0u8; 65536];
    let mut idx = 0;
    for p in info
        .lengths()
        .iter_piece_infos()
        .filter(|p| needed[p.piece_index.get_usize()])
    {
        let mut offset = info.lengths().piece_offset(p.piece_index);
        let end = offset + u64::from(p.len);
        let mut h = sha1w::Sha1::new();
        while offset < end {
            while files[idx].offset + files[idx].details.len <= offset {
                idx += 1;
            }
            let f = &files[idx];
            let next = end.min(f.offset + f.details.len);
            let mut input = if f.details.attrs().padding {
                None
            } else {
                let mut file = File::open(root.join(f.details.filename.to_pathbuf()))?;
                file.seek(SeekFrom::Start(offset - f.offset))?;
                Some(file)
            };
            while offset < next {
                let n = (next - offset).min(buffer.len() as u64) as usize;
                if let Some(input) = input.as_mut() {
                    input.read_exact(&mut buffer[..n])?;
                } else {
                    buffer[..n].fill(0);
                }
                h.update(&buffer[..n]);
                offset += n as u64;
            }
        }
        ensure!(
            info.info().compare_hash(p.piece_index.get(), h.finish()) == Some(true),
            "piece {} failed verification",
            p.piece_index
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn corrupt_or_rebound_metadata_is_rejected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let record = root.join(CACHE);
        save(root, "source", b"metadata")?;
        assert_eq!(&load(&record, "source").await?[..], b"metadata");
        assert!(load(&record, "changed").await.is_err());
        let mut bytes = fs::read(&record)?;
        bytes[HEADER] ^= 1;
        fs::write(&record, &bytes)?;
        assert!(load(&record, "source").await.is_err());
        assert!(save(root, "source", b"other").is_err());
        Ok(())
    }

    #[test]
    fn a_padding_only_selection_cannot_verify() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bytes=b"d4:infod5:filesld6:lengthi1e4:pathl1:aeed4:attr1:p6:lengthi1e4:pathl1:beee4:name4:docs12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        inspect(
            dir.path(),
            torrent_from_bytes(bytes)?.info.data,
            Some(&[0]),
            false,
        )?;
        assert!(verify(dir.path(), bytes, Some(&[1])).is_err());
        Ok(())
    }

    #[test]
    fn selective_verification_reads_only_needed_boundary_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mut bytes=b"d4:infod5:filesld6:lengthi10000e4:pathl1:aeed6:lengthi10000e4:pathl1:beee4:name4:docs12:piece lengthi16384e6:pieces40:".to_vec();
        let data: Vec<u8> = (0..20000).map(|i| (i % 251) as u8).collect();
        for piece in data.chunks(16384) {
            let mut hash = sha1w::Sha1::new();
            hash.update(piece);
            bytes.extend_from_slice(&hash.finish());
        }
        bytes.extend_from_slice(b"ee");
        fs::write(root.join("a"), &data[..10000])?;
        fs::write(root.join("b"), &data[10000..16384])?;
        verify(root, &bytes, Some(&[0]))?;
        assert!(verify(root, &bytes, None).is_err());
        fs::write(root.join("b"), &data[10000..16383])?;
        assert!(verify(root, &bytes, Some(&[0])).is_err());
        Ok(())
    }

    #[test]
    fn directory_has_one_owner() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let guard = lock(dir.path())?;
        assert!(lock(dir.path()).is_err());
        drop(guard);
        lock(dir.path())?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn payload_may_not_redirect_a_resume() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let outside = tempfile::NamedTempFile::new()?;
        std::os::unix::fs::symlink(outside.path(), dir.path().join("a"))?;
        let bytes =
            b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        assert!(inspect(dir.path(), torrent_from_bytes(bytes)?.info.data, None, true).is_err());
        Ok(())
    }
}
