//! The lock is held by each live task too. Dropping a driver cannot release
//! ownership while a detached transfer still has files open.
use super::*;
use std::{
    collections::HashMap,
    future::poll_fn,
    pin::Pin,
    task::Poll,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinHandle;

#[derive(Clone, Copy, Default)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
    uploaded: u64,
}
struct Active {
    stop: CancellationToken,
    progress: Arc<Mutex<Progress>>,
    saved: Progress,
    task: JoinHandle<Result<Option<String>>>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
#[cfg(feature = "http")]
async fn digest(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        use sha2::{Digest, Sha256};
        let mut f = File::open(path)?;
        if !f.metadata()?.is_file() {
            return Err(Error::Integrity);
        }
        let mut hash = Sha256::new();
        std::io::copy(&mut f, &mut hash)?;
        Ok(format!("{:x}", hash.finalize()))
    })
    .await
    .map_err(|_| Error::Worker)?
}

fn share(rate: u32, slots: u16) -> u32 {
    if rate == 0 {
        0
    } else {
        (rate / u32::from(slots)).max(1)
    }
}
async fn transfer(
    request: Request,
    cfg: Config,
    stop: CancellationToken,
    progress: Arc<Mutex<Progress>>,
) -> Result<Option<String>> {
    let down = share(cfg.download_bps, cfg.parallelism);
    match request {
        #[cfg(feature = "http")]
        Request::Http(mut req) => {
            req.limit_bps = policy::effective_limit(req.limit_bps, u64::from(down));
            let output = req.output.clone();
            let expected = req.sha256.clone();
            http::download(req, stop, move |p| {
                *progress.lock() = Progress {
                    downloaded: p.downloaded,
                    total: p.total,
                    uploaded: 0,
                };
            })
            .await
            .map_err(Error::from)?;
            let hash = match expected {
                Some(s) => s.to_ascii_lowercase(),
                None => digest(output).await?,
            };
            Ok(Some(hash))
        }
        #[cfg(feature = "torrent")]
        Request::Torrent {
            source,
            output,
            mut options,
        } => {
            let up = share(cfg.upload_bps, cfg.parallelism);
            options.download_bps =
                policy::effective_limit(options.download_bps.into(), down.into()) as u32;
            options.upload_bps =
                policy::effective_limit(options.upload_bps.into(), up.into()) as u32;
            if [options.download_bps, options.upload_bps]
                .iter()
                .any(|v| (1..16384).contains(v))
            {
                return Err(Error::InvalidInput);
            }
            torrent::download(
                &source,
                &output,
                &options,
                move |p| {
                    *progress.lock() = Progress {
                        downloaded: p.downloaded,
                        total: Some(p.total),
                        uploaded: p.uploaded,
                    };
                },
                stop,
            )
            .await
            .map_err(|_| Error::Torrent)?;
            Ok(None)
        }
    }
}

// The scheduler caps active transfers at 64. Poll each join handle directly
// so completion and panic both wake the worker. A timer winning the select
// leaves all pending tasks owned by Active for the next iteration.
async fn next_completion(active: &mut HashMap<Id, Active>) -> (Id, Result<Option<String>>) {
    poll_fn(|cx| {
        for (&id, a) in active.iter_mut() {
            if let Poll::Ready(outcome) = Pin::new(&mut a.task).poll(cx) {
                return Poll::Ready((id, outcome.unwrap_or(Err(Error::Worker))));
            }
        }
        Poll::Pending
    })
    .await
}

impl Engine {
    /// Recheck completed bytes without contacting any origin or peer.
    /// A job without a supplied HTTP checksum uses a digest taken at completion.
    pub async fn verify(&self, id: Id) -> Result<()> {
        let _lock = self.ownership()?;
        if self.status(id)?.state != State::Complete {
            return Err(Error::InvalidState);
        }
        match self.request(id)? {
            #[cfg(feature = "http")]
            Request::Http(req) => {
                let expected: Option<String> =
                    self.db
                        .lock()
                        .query_row("SELECT digest FROM jobs WHERE id=?1", [id], |r| r.get(0))?;
                if Some(digest(req.output).await?) != expected {
                    return Err(Error::Integrity);
                }
                Ok(())
            }
            #[cfg(feature = "torrent")]
            Request::Torrent {
                source,
                output,
                options,
            } => torrent::verify(&source, &output, &options)
                .await
                .map_err(|_| Error::Integrity),
        }
    }
    fn claim(&self) -> Result<Option<Id>> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Ok(self
            .db
            .lock()
            .query_row(
                "UPDATE jobs SET state='running',active=1
            WHERE NOT (SELECT json_extract(value,'$.offline') IS 1 FROM settings WHERE id=1) AND id=(SELECT id FROM jobs WHERE active=0 AND state='queued' AND not_before<=?1 AND ((?2 AND protocol='http') OR (?3 AND protocol IN ('torrent','torrent_limited')))
                ORDER BY priority DESC,id LIMIT 1) RETURNING id",
                params![now,cfg!(feature="http"),cfg!(feature="torrent")],
                |r| r.get(0),
            )
            .optional()?)
    }
    fn start(&self, id: Id, cfg: Config, lock: Arc<File>) -> Active {
        let request = self.request(id);
        let stop = CancellationToken::new();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let (token, updates) = (stop.clone(), progress.clone());
        let task = tokio::spawn(async move {
            let _lock = lock;
            transfer(request?, cfg, token, updates).await
        });
        Active {
            stop,
            task,
            progress,
            saved: Progress::default(),
        }
    }
    fn snapshot(&self, id: Id, a: &mut Active) -> Result<()> {
        let p = *a.progress.lock();
        if (p.downloaded, p.total, p.uploaded)
            != (a.saved.downloaded, a.saved.total, a.saved.uploaded)
        {
            self.db.lock().execute(
                "UPDATE jobs SET downloaded=?2,total=?3,uploaded=?4 WHERE id=?1",
                params![id, p.downloaded, p.total, p.uploaded],
            )?;
            a.saved = p;
            self.emit(id);
        }
        Ok(())
    }
    fn finish(&self, id: Id, a: &mut Active, result: Result<Option<String>>) -> Result<()> {
        self.snapshot(id, a)?;
        let (state, digest, error) = match result {
            // A torrent returns Ok(None) only after completion, including a seed
            // limit hit. A later worker stop during storage drain cannot undo it.
            Ok(hash) => ("complete", hash, None),
            Err(_) if a.stop.is_cancelled() => ("queued", None, None),
            Err(e) => ("failed", None, Some(e.code().to_owned())),
        };
        // A concurrent pause or cancellation wins over a stop acknowledgement.
        // If publication already succeeded, keep its receipt even if pause raced it.
        self.db.lock().execute("UPDATE jobs SET active=0,
            error=CASE WHEN state='running' THEN ?2 ELSE NULL END,
            state=CASE WHEN state='running' OR (?3='complete' AND state!='cancelled') THEN ?3 ELSE state END,
            digest=?4 WHERE id=?1",params![id,error,state,digest])?;
        self.emit(id);
        // Completion is durable even when a removable drive goes away here.
        // Explicit remove will retry private staging cleanup.
        let _ = self.cleanup(id);
        Ok(())
    }

    /// Drain runnable jobs. With `stay_open`, also wait for future schedules,
    /// policy changes and new client submissions. Cancel the token and await
    /// this method for graceful shutdown. A new owner recovers interrupted work.
    pub async fn run(&self, stop: CancellationToken, stay_open: bool) -> Result<()> {
        let lock = Arc::new(self.ownership()?);
        let recovered = {
            let db = self.db.lock();
            let mut stmt = db.prepare("UPDATE jobs SET active=0,state=CASE WHEN state='running' THEN 'queued' ELSE state END WHERE active=1 RETURNING id")?;
            stmt.query_map([], |row| row.get::<_, Id>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for id in recovered {
            self.emit(id);
        }
        // The old owner may have died after acknowledging a terminal state
        // but before cleanup. Retry only jobs with remaining HTTP metadata.
        #[cfg(feature = "http")]
        for entry in fs::read_dir(&*self.dir)?.flatten() {
            let name = entry.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|n| n.strip_prefix("http-"))
                .and_then(|suffix| suffix.parse::<Id>().ok())
            {
                // Missing removable volumes must not block unrelated jobs.
                let _ = self.cleanup(id);
            }
        }
        let mut active: HashMap<Id, Active> = HashMap::new();
        let mut previous = self.config()?;
        loop {
            let config = self.config()?;
            let stopping = stop.is_cancelled();
            for (&id, a) in &mut active {
                if a.task.is_finished() {
                    continue;
                }
                if stop.is_cancelled()
                    || previous != config
                    || self.status(id)?.state != State::Running
                {
                    a.stop.cancel();
                }
                self.snapshot(id, a)?;
            }
            if active.is_empty() {
                previous = config;
            }
            if stop.is_cancelled() {
                if active.is_empty() {
                    return Ok(());
                }
            } else if !config.offline && previous == config {
                while active.len() < usize::from(config.parallelism) {
                    let Some(id) = self.claim()? else { break };
                    self.emit(id);
                    active.insert(id, self.start(id, config, lock.clone()));
                }
            }
            if active.is_empty() && !stay_open {
                return Ok(());
            }
            let wait = if active.is_empty() { 500 } else { 125 };
            tokio::select! {
                (id, outcome) = next_completion(&mut active), if !active.is_empty() => {
                    let mut a = active.remove(&id).ok_or(Error::Worker)?;
                    self.finish(id, &mut a, outcome)?;
                }
                _ = stop.cancelled(), if !stopping => {}
                _ = tokio::time::sleep(Duration::from_millis(wait)) => {}
            }
        }
    }
}

#[cfg(all(test, feature = "torrent"))]
mod seed_tests {
    use super::*;

    fn enqueue(engine: &Engine, output: PathBuf, ratio: f64, minutes: u32) -> Result<Id> {
        engine.enqueue(
            Request::Torrent {
                source: "0123456789012345678901234567890123456789".into(),
                output,
                options: torrent::Options {
                    seed: true,
                    seed_ratio_limit: ratio,
                    seed_time_limit_mins: minutes,
                    ..Default::default()
                },
            },
            Schedule::default(),
        )
    }

    #[test]
    fn old_workers_cannot_claim_jobs_requiring_seeding_limits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let engine = Engine::open(dir.path().join("queue"))?;
        let ratio = enqueue(&engine, dir.path().join("ratio"), 1.25, 0)?;
        let time = enqueue(&engine, dir.path().join("time"), 0.0, 5)?;
        let plain = enqueue(&engine, dir.path().join("plain"), 0.0, 0)?;
        // The protocol predicate used by workers before bounded seeding.
        let legacy: Vec<Id> = engine
            .db
            .lock()
            .prepare(
                "SELECT id FROM jobs WHERE active=0 AND state='queued' AND protocol='torrent'",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(legacy, vec![plain]);
        drop(engine);
        let engine = Engine::open(dir.path().join("queue"))?;
        for (id, expected_ratio, expected_minutes) in [(ratio, 1.25, 0), (time, 0.0, 5)] {
            assert_eq!(engine.claim()?, Some(id));
            assert_eq!(engine.status(id)?.protocol, "torrent");
            assert!(matches!(engine.request(id)?, Request::Torrent{options, ..}
                if options.seed && options.seed_ratio_limit == expected_ratio &&
                   options.seed_time_limit_mins == expected_minutes));
        }
        Ok(())
    }

    #[tokio::test]
    async fn late_worker_stop_preserves_completion_and_explicit_cancellation() -> Result<()> {
        for (success, cancel, expected) in [
            (true, false, State::Complete),
            (true, true, State::Cancelled),
            (false, false, State::Queued),
        ] {
            let dir = tempfile::tempdir()?;
            let engine = Engine::open(dir.path().join("queue"))?;
            let id = enqueue(&engine, dir.path().join("output"), 1.0, 0)?;
            assert_eq!(engine.claim()?, Some(id));
            let mut active = Active {
                stop: CancellationToken::new(),
                progress: Default::default(),
                saved: Progress::default(),
                task: tokio::spawn(async { Ok(None) }),
            };
            if cancel {
                engine.cancel(id)?;
            }
            active.stop.cancel();
            engine.finish(
                id,
                &mut active,
                if success {
                    Ok(None)
                } else {
                    Err(Error::Torrent)
                },
            )?;
            let job = engine.status(id)?;
            assert_eq!(job.state, expected);
            assert!(!job.active);
        }
        Ok(())
    }
}
