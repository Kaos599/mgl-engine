# Extraction inventory

The baseline is [Kaos599/Maglev v1.8](https://github.com/Kaos599/Maglev/tree/de80a1dcf3865e2352f253a4783e006f95d6b5ea) at `de80a1dcf3865e2352f253a4783e006f95d6b5ea`. This document identifies where behavior originates. See [PARITY.md](PARITY.md) for evidence of behavior available to consumers and [the architecture decision](docs/architecture/extraction.md) for the migration order.

| Source root | Scope measured at the tag |
| --- | --- |
| [native/maglev-core/src](https://github.com/Kaos599/Maglev/tree/v1.8/native/maglev-core/src) | 126 Rust files, including tests. The separate vendor tree contains librqbit, librqbit-core and rustls-platform-verifier. |
| [modules/maglev-engine/android/src/main/java/com/maglev/engine](https://github.com/Kaos599/Maglev/tree/v1.8/modules/maglev-engine/android/src/main/java/com/maglev/engine) | 281 Kotlin files, including app-only components |
| [modules/maglev-engine/src](https://github.com/Kaos599/Maglev/tree/v1.8/modules/maglev-engine/src) | 25 TypeScript and TSX files, including the mock bridge. Additional orchestration lives in app, context and utils. |

The source's [engine boundary](https://github.com/Kaos599/Maglev/blob/v1.8/handbook/engine-boundary.md) specifies caller obligations. Its [architecture](https://github.com/Kaos599/Maglev/blob/v1.8/handbook/architecture.md) and [models](https://github.com/Kaos599/Maglev/tree/v1.8/specs) describe recovery and sequencing. The source headings below refer to the roots above. A module name indicates the destination for that responsibility. It does not assert complete parity.

## Rust transfer path

| Source | Responsibility and disposition |
| --- | --- |
| `engine.rs`, `engine/{gate,add,control,tick,settings,snapshot}.rs`, `config.rs`, `types.rs`, `error.rs` | The blocking Android facade owns Tokio, startup holds, ticketed adds and combined snapshots. MGL uses an async worker, typed protocol requests and an independent persistent queue. Android's JSON envelopes and ticket ABI remain adapter work. |
| `http_dl/{machine,rules,client,redirect,cookies,asked_password,sign_in,content_disposition,existing,sidecar}.rs` | HTTP decisions, retry categories, ALPN fallback, credential scope, existing-file and resume evidence in mgl-http. Preserve an explicit choice on changed content. |
| `http_dl/driver/{actions,dispatch,manager,govern,record,session,options,transfer,segments,files,existing_run,publication,duplicates,sign_in,conn_test}.rs` | HTTP state, persistence and effects in mgl-http. A written range and a durable range are different. Flush the file before claiming a checkpoint. Do not reuse a part by name alone. |
| `source.rs`, `engine/{add,trackers}.rs`, `trackers.rs`, `activity.rs`, `peer_diag.rs` | mgl-torrent parses sources and runs the vendored session. Test private discovery, exact-source identity, tracker edits, reannounce cooldowns, activity and diagnostics separately before replacing the host. |
| `priority.rs`, `torrent_limits.rs`, `readiness.rs`, `simd.rs`, `timing.rs` | File choice, rate and seed policies, availability, piece matrix and elapsed time. A lower-level rqbit option alone does not migrate priority history, the matrix UI or persisted elapsed counters. |
| `scheduler.rs`, `storage_guard.rs` | Preserved pure planner and storage thresholds in mgl-policy. Its input facts include prior pause ownership, seed waiver, health and move state. Applications must still supply the facts and apply the returned actions. |
| `file_health.rs`, `engine/{health,storage,takeover}.rs`, `takeover.rs`, `moves.rs`, `relocate.rs`, `sort.rs`, `transfer_instance.rs`, `meta.rs` | Check file identity, stage moves, repair interrupted moves and distinguish old transfer instances. POSIX identities, no-replace semantics and Android provider grants require platform testing. No in-place upgrade of a Maglev profile is implied. |
| `boost.rs`, `boost_torrent.rs`, `android_log.rs`, `jni.rs` | Mobile route binding, device counters, logcat and JVM calls belong in a host adapter. Preserve ordinary segmented downloading without requiring a cellular interface. |
| `vendor/librqbit`, `vendor/librqbit-core`, `vendor/rustls-platform-verifier` | Audit against [MAGLEV_PATCH.md](https://github.com/Kaos599/Maglev/blob/v1.8/native/maglev-core/vendor/librqbit/MAGLEV_PATCH.md). Test the dependency graph from a clean consumer because Cargo only honors patches at its workspace root. |

## Work outside the Rust core

| Source | Behavior a replacement must account for |
| --- | --- |
| `MaglevNativeBridge.ts`, `MaglevEngine.types.ts`, `snapshotMapping.ts`, `context/EngineContext.tsx`, `utils/{optimistic,transferCache,transferRemoval,undoWindow}.ts` | Map snapshots, coalesce updates, reconcile optimistic taps, cache cold starts, defer undoable removals and reject stale responses. Never treat cached speeds or a pending tap as committed state. |
| `MaglevSettingsStore.ts`, `toNativeConfig.ts`, `context/SettingsContext.tsx`, `utils/{rates,speedLimits,boost,ipBlocklist}.ts` | Persist settings, split engine config from device rules, normalize units, mirror effective config and dispatch config changes. Restore rules before releasing startup holds. |
| `utils/{admission,addSpace,downloadDuplicate,alreadyDownloaded,downloadFolder,saveChoice}.ts`, Kotlin `storage/Admission.kt`, `service/StorageGuard.kt` | Budget remaining writes, staging and copies, reserve and hysteresis. mgl-policy ports accounting with 59 shared admission fixtures and 12 storage vectors. The host resolves volume identities, measures free space and serializes competing admissions. |
| Kotlin `EngineHost.kt`, `MaglevEngineModule.kt`, `TelemetryGate.kt`, `service/{NotStarted,RemovalQueue,RemovalIdentity,StorageHealthDriver}.kt` | Start and stop, recover pending admissions, limit lists awaiting JS, retain explicit never-started rows, distinguish delete from remove and reconcile storage health. |
| `RestartPolicy.kt`, `RestartEntry.kt`, `BootReceiver.kt`, `service/{BackgroundStart,MaglevTorrentService,MaglevTileService,CompletionPolicy,NoticePoster}.kt` | Restore headless intent after death, reboot or update. Keep user shutdown and pause authoritative across retry, wake locks and foreground notifications. These remain host concerns. |
| `network/{NetworkWatcher,NetworkGovernanceManager,NetworkRules,BoostController}.kt`, `power/PowerGovernanceManager.kt`, `schedule/{ScheduleEvaluator,ScheduleManager,ScheduleReceiver}.kt` | Observe VPN, metering, captive portals, charging, battery, clock changes and cellular routes. mgl-policy evaluates link holds and local weekly windows. Supply real readings and enforce decisions in the host. |
| `AutoRetryWorker.kt`, `ResolveRetryWorker.kt` | Delayed HTTP retry after network failure, stall or transient status, normally three rounds. Persist counters separately from within-request retries. Reopen dead-peer windows on network recovery or hourly work. Host jobs remain separate from mgl-policy's status classifier. |
| `storage/{StorageManager,SafStorageManager,SafCopyTemp,SafStatusProbe,DownloadTree,DownloadFileCheck,StagingCleanup,TorrentPublications,Takeover,FileActions,StorageUpdates}.kt` | SAF tree grants, direct paths, staged copies, receipt recovery, verification, selected files, safe deletion and media indexing. A completed transfer can still owe delivery. No Android document provider is bundled. |
| `links/KeptLinkStore.kt`, `KeystoreKey.kt`, `browser/{DownloadCookies,MediaHosts,HttpAuthRules}.kt`, `browser/passwords/DownloadSignIn.kt` | Sign-in UI, site-scoped cookies, encrypted kept links and refresh. The host must distinguish public sidecars from sensitive queue data and runtime credentials. |
| `share/{LocalTorrent,ShareClassify,QuickShareAdd,ShareHandoff,TrustedShare,PostSelection}.kt`, `util/TorrentFetcher.kt`, `utils/{shareQueue,linkBatch,addChecks}.ts` | Validate intents, local torrent data, link batches and selected post items. Enforce source identity and limits before handing data to a protocol. |
| `utils/backup/`, `utils/stats/`, `utils/watch/`, Kotlin `watch/` | Backup and restore groups, redaction, long-term rollups, watched sources and Android alerts. Queue persistence alone cannot restore those records. |

## Optional processing and producers

| Family | v1.8 components and boundary |
| --- | --- |
| Manifest download | `http_dl/stream/{hls,dash,plan,fetch}.rs`, `driver/stream_run/`. mgl-http separates HLS and DASH features. Track identity must survive reorder and refresh. Identifying or fetching a stream does not finish an Android mux job. |
| Partial playback | `streaming.rs` is extracted as mgl-streaming. It serves loopback ranges through `ManagedTorrent::stream`. Hold the server for the playback lifetime and keep its bearer URL private. The caller owns the session. |
| Resolution and sniffing | `http_dl/share_link.rs` handles Drive, OneDrive and MediaFire. Kotlin `browser/{FoundClassifier,FrameScan,PlayingMedia,PageScan,PageFileJobs,StreamLinkRefresh}.kt`, `videosites/{VideoJobs,VideoSites,VideoWork,PlaylistQueue,YtDlpInstall,ReadCookies,AudioLadder}.kt`, `videosites/signin/` and `utils/videoSite*.ts` own detection, extraction, refresh, cookies and playlist queues. mgl-sniffer ports URL extension, MIME, media-element and range-request classification from FoundClassifier.kt. WebView and site tools remain external. |
| Debrid | Rust `debrid/{jobs,machine,host,store,tokens,signin,client,http}.rs` and provider modules for Real-Debrid, AllDebrid, Premiumize, TorBox and Offcloud. Kotlin `debrid/` supplies account storage, token access and wait jobs. mgl-debrid exposes the provider clients and state machine. A host still needs persistence, polling, durable child identity and account revocation. |
| Interactive terminal | [Maglev terminal](docs/terminal.md) uses Ratatui and the Rust engine directly. The train, wordmark and colors adapt Maglev v1.8’s `assets/brand` graphics and `DESIGN.md` palette. The SDK remains independent of rendering. The executable is now `maglev`. Existing state paths and environment variables still work. Use `preferences --clear-indexers` to disable terminal searches. CLI searches have independent defaults. |
| Search | Native Rust port of `utils/search/{providers,aggregate,match,magnet,health}` and the result filters from `components/search/sharing.ts`. The 46 built-ins and Torznab run in mgl-search. Provider adaptations originating in [TorrentSearch](https://github.com/prajwalch/TorrentSearch) retain the [MIT notice](crates/mgl-search/NOTICE). The [search guide](docs/search.md) describes host-owned preferences and the static catalog. |
| Feeds | `utils/{feeds,feedRules}.ts`, Kotlin `feeds/{FeedParser,FeedRuleMatcher,FeedStore,FeedEpisodes,FeedScheduler,FeedWorker}.kt`. mgl-feeds ports RSS, Atom and torznab source parsing, title matching, episode identity and oldest-first selection for a single rule. Hosts schedule polls, enforce source policy, choose among overlapping rules, and persist GUIDs and pending adds. |
| Media | Rust `mp3.rs`, `mp4_tags.rs`, `ogg_opus.rs`, `lyrics_tags.rs` split processing with Kotlin `MuxJobs.kt`, `JoinMarksStore.kt`, `storage/{StreamMuxer,Mp3Converter,OpusRoute,M4aRoute,JoinSpace,ReadWatch}.kt`. mgl-media covers selected Rust writers. Device demux, codecs, MP3 encoding and crash-limited join retries require additional integration. |
| Subtitles | Rust `subtitle_cues.rs` and `mp4_text.rs` in mgl-media. `utils/subtitles/`, Kotlin `subtitles/`, `videosites/{SubtitleStaging,VideoEmbed}.kt` handle search, archives, staging and embedding orchestration. |
| Exclusions | `filters/`, `news.rs`, `engine/news.rs`, WebView, password management UI, app updates, assistant, ads, theme, browser state and mock services remain outside the portable engine. |

## JNI surface at the tag

The 123 Kotlin `external fun` names in [NativeCore.kt](https://github.com/Kaos599/Maglev/blob/v1.8/modules/maglev-engine/android/src/main/java/com/maglev/engine/NativeCore.kt) matched the distinct Rust symbols using the `Java_com_maglev_engine_NativeCore_` prefix. This is a name inventory. It does not test signatures or runtime linkage. Each row omits the common `native` prefix.

| Boundary | Calls |
| --- | --- |
| Process and memory | `Init`, `Shutdown`, `SetLowMemory` |
| Debrid sessions | `SetDebridToken`, `SuspendDebridSessions`, `HoldDebridAccount`, `RestoreDebridAccount`, `CommitDebridAccount` |
| Saved links | `SetKeptLinks`, `KeptLinks` |
| Debrid jobs and accounts | `AddDebridTorrent`, `DebridJobAction`, `DebridCancelJob`, `DebridChooseFiles`, `DebridToTorrent`, `DebridRefreshLink`, `DebridCheck`, `DebridSignInStart`, `DebridSignInPoll`, `DebridSignInCancel`, `DebridCheckKey`, `DebridAccount` |
| Torrent resolution and admission | `ResolveMetadata`, `ResolveActivity`, `CancelResolve`, `AddTorrent`, `RecoverTorrentAdd`, `TorrentTicketAbiVersion`, `NotifyTorrentPauseAll`, `FinishTorrentAddV3` |
| File takeover | `TakeOver`, `CancelTakeOver`, `TakeOverDownload`, `TakeOversWaiting` |
| Mixed list | `ListTorrents` |
| Excluded news | `NewsPending`, `NewsDelivered`, `NewsAck` |
| State, holds and recovery | `GetDetail`, `Pause`, `PauseByHand`, `Resume`, `ResumeAnyway`, `SetTargetFree`, `SetRetrying`, `Recheck`, `ResumeRestoredTorrent`, `RecheckRestoredTorrent`, `DeleteInstance` |
| File selection and tracker edits | `SetIncludedFiles`, `SetFilePriorities`, `RemoveFiles`, `Reannounce`, `AddTrackers`, `RemoveTracker`, `ExportTorrent` |
| Configuration and routes | `SetGlobalLimits`, `ApplyConfig`, `GetEffectiveConfig`, `SetTransfersAllowed`, `SetNetworkMetered`, `SetNetworkOff`, `NetworkChanged`, `SetBoostNetwork`, `SetBoostLimit`, `ResetBoostCount`, `BoostStatus` |
| Pieces and seeding | `GetPieceBitfield`, `SetTorrentLimits`, `SetTorrentStopWhenDone` |
| Storage health and movement | `MoveStorage`, `SetHealth`, `ReleaseToHealth`, `ScanFileHealth`, `FileHealth`, `ResolveFiles` |
| Playback | `StreamUrl` |
| HTTP lifecycle and identity | `ProbeUrl`, `TestConnection`, `DownloadConflict`, `AddDownload`, `PauseDownload`, `PauseDownloadByHand`, `ResumeRestoredDownload`, `ResumeDownload`, `ResumeDownloadAnyway`, `ResolveExistingDownload`, `RetryDownload`, `DownloadAgain`, `RemoveDownloadInstance`, `RefreshDownloadUrl`, `DownloadSignInAsking`, `LinkSignInAsking`, `DownloadSignIn`, `SetDownloadLimits`, `AllowLanHost` |
| Streams and mux | `ProbeStream`, `FinishMux`, `StopMux`, `MuxProgress` |
| Encoders and tags | `Mp3Open`, `Mp3Encode`, `Mp3Finish`, `Mp3Abort`, `OpusOpen`, `OpusWrite`, `OpusFinish`, `OpusAbort`, `Mp4Tag`, `AddLyrics`, `Mp4Embed` |
| Naming and version | `SortPreview`, `Version` |
| Excluded browser hooks | `FiltersCompile`, `FiltersLoad`, `FiltersCheck`, `FiltersInspect`, `FiltersDrop`, `FiltersCosmetic`, `FiltersHiddenIds`, `FiltersResources`, `FiltersRedirect`, `FiltersRewrite` |

## Standalone integration changes

* `engine/tick.rs` supplies the seed ratio, elapsed time and counter reset rules in `mgl-torrent/src/seeding.rs`. Limits are serialized. Accounting restarts on each transfer invocation. A legacy worker skips the new internal protocol value `torrent_limited`. No import of past uploads or waivers is implied.
* The HTTP manager stores full and unavailable volumes as storage pauses. The standalone adapter reports `DISK_FULL` and `STORAGE_UNAVAILABLE` so a separate controller can remedy the cause before resuming. The SQL worker remains the owner of explicit user pauses.
* The [fork inventory](docs/torrent-inventory.tsv) compares the exact v1.8 forks and pinned Cargo registry sources, including the dual-stack socket dependency. It covers PEX scope filtering, dropped peers, renegotiation and subscriber ordering for managed and live torrent state. The [Apple socket patch](vendor/librqbit-dualstack-sockets/MGL_PATCH.md) covers the additional dependency override. Host workspaces must opt into the [applicable patches](docs/architecture/platforms.md) at the root.
* Android network selection in the HTTP driver requires `android-boost`. Default Android builds keep the routing registry off. Kotlin must supply a real network handle and manage route policy. The feature does not port the Android foreground service or torrent mobile policy.
* Three [Linux Git consumers](benchmarks/linux/05be8e4-consumers.json) resolved the direct HTTP driver and the HTTP-only and torrent-only engines in separate Cargo projects. Desktop consumers on this target needed no workspace patches. The Android and Apple overrides above remain host responsibilities.
* The torrent adapter passes decoded file information to the storage checks and uses the parsed seed list for magnets. Bounded metadata reads run in one blocking task. The protocol still verifies its own input. Resume publication still syncs the file, publishes without replacement and syncs the directory on Unix.

## Desktop distribution

The terminal and npm tooling are new to this extraction. The [README banner](docs/images/engine.svg) reuses the [v1.8 train and wordmark](https://github.com/Kaos599/Maglev/tree/v1.8/assets/brand). The command and Rust SDK share the same queue. Native archives include the [source and notices](npm/PACKAGING.md) for their build. Linux packages use static musl, Windows uses the static MSVC runtime and macOS links system libraries. The [torrent inventory](docs/torrent-inventory.tsv) records the individual upstream changes.
