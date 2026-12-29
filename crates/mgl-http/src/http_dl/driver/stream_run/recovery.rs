use super::*;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use stream::TrackRole;

type Stamp = (u64, u64, u64, i64, i64);

#[cfg(windows)]
fn stamp(metadata: std::fs::Metadata) -> Option<Stamp> {
    use std::os::windows::fs::MetadataExt;
    metadata.is_file().then(|| {
        (
            metadata.creation_time(),
            metadata.file_attributes().into(),
            metadata.len(),
            metadata.last_write_time() as i64,
            0,
        )
    })
}
#[cfg(unix)]
fn stamp(metadata: std::fs::Metadata) -> Option<Stamp> {
    metadata.is_file().then(|| {
        (
            metadata.dev(),
            metadata.ino(),
            metadata.len(),
            metadata.mtime(),
            metadata.mtime_nsec(),
        )
    })
}

/// Hold the files used for verification and append through those same handles.
pub(super) struct Recovered {
    side: Sidecar,
    runs: Vec<(TrackRole, Stamp, TrackRun)>,
}

impl Recovered {
    pub(super) fn unchanged(&self, folder: &Path, name: &str) -> bool {
        if Sidecar::load(&sidecar_path(folder, name)).as_ref() != Some(&self.side) {
            return false;
        }
        [TrackRole::Main, TrackRole::Video, TrackRole::Audio]
            .into_iter()
            .all(|role| {
                let path = folder.join(plan::part_file_name(name, role));
                let entry = self.runs.iter().find(|(r, _, _)| *r == role);
                match (entry, std::fs::symlink_metadata(path)) {
                    (None, Err(e)) => e.kind() == std::io::ErrorKind::NotFound,
                    (Some((_, expected, _)), Ok(info)) => stamp(info) == Some(*expected),
                    _ => false,
                }
            })
    }

    pub(super) fn into_runs(self) -> Vec<TrackRun> {
        self.runs.into_iter().map(|(_, _, run)| run).collect()
    }
}

pub(super) type Failure = continuity::Failure<FetchFail>;

/// An old position is usable only after comparing all saved bytes in writer
/// order, including the init map. A verified transfer never falls back to zero.
pub(super) async fn verify(
    ctx: &ReqCtx,
    memory: &Arc<stream::SegmentMemory>,
    folder: &Path,
    name: &str,
    held: u64,
    done: usize,
    tracks: &[TrackPlan],
    current: impl Fn() -> bool + Sync,
) -> Result<Recovered, Failure> {
    let mismatch = || Failure::Mismatch;
    let side = Sidecar::load(&sidecar_path(folder, name))
        .filter(|s| s.name == name)
        .ok_or_else(mismatch)?;
    let saved = &side.stream.as_ref().ok_or_else(mismatch)?.tracks;
    if saved.len() != tracks.len()
        || held == 0
        || saved.iter().try_fold(0u64, |n, s| n.checked_add(s.bytes)) != Some(held)
        || saved.iter().try_fold(0usize, |n, s| n.checked_add(s.done)) != Some(done)
    {
        return Err(mismatch());
    }
    let mut runs = Vec::new();
    for (track, old) in tracks.iter().zip(saved) {
        let path = folder.join(plan::part_file_name(name, track.role));
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(
                windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
            );
        }
        let mut file = options
            .read(true)
            .write(true)
            .open(path)
            .map_err(|_| mismatch())?;
        super::publication::identity(&file).map_err(|_| mismatch())?;
        let before = file
            .metadata()
            .ok()
            .and_then(stamp)
            .filter(|m| m.2 == old.bytes)
            .ok_or_else(mismatch)?;
        let pos = continuity::Checkpoint {
            done: old.done,
            total: old.total,
            bytes: old.bytes,
            last_len: old.last_len,
        };
        if track
            .items
            .iter()
            .take(old.done)
            .any(|s| s.whole_file || s.key.is_some())
        {
            return Err(mismatch());
        }
        // An fMP4 track may start with an initialization map. A map alone
        // doesn't identify any of the media which would follow.
        let budget = memory.budget(MAX_SEGMENT_BYTES);
        let ok = continuity::verify(
            &mut file,
            pos,
            track.items.len(),
            usize::from(track.fmp4),
            |i| {
                // The previous item has been compared and dropped before the next fetch.
                if i > 0 {
                    budget.release(i - 1);
                }
                let budget = &budget;
                let item = &track.items[i];
                let active = current();
                async move {
                    if !active {
                        return Err(FetchFail::Short);
                    }
                    budget.open(i, item.range.map(|(_, len)| len));
                    let mut data = fetch::fetch_segment(
                        ctx,
                        &item.url,
                        item.range,
                        MAX_SEGMENT_BYTES,
                        budget,
                        i,
                    )
                    .await?;
                    if !track.fmp4 {
                        let trim = data.len() - strip_ts_prefix(&data).len();
                        data.drain(..trim);
                    }
                    Ok(data)
                }
            },
        )
        .await?;
        runs.push((
            track.role,
            before,
            TrackRun {
                needs_sync: true,
                file: Arc::new(file),
                done: ok.done,
                bytes: ok.bytes,
                last_len: ok.last_len,
            },
        ));
    }
    let recovered = Recovered { side, runs };
    if !current() || !recovered.unchanged(folder, name) {
        return Err(mismatch());
    }
    Ok(recovered)
}
