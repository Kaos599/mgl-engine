//! Drive the native frontend through terminal events. External-worker mode
//! lets us inspect real committed jobs without contacting any transfer host.
use super::*;
use Key::{BackTab, Backspace, Char, Delete, Down, End, Enter, Esc, Home, Left, Up};
use mgl_engine::search::{Indexer, Query, Search};
use ratatui::{Terminal, backend::TestBackend};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

fn open(dir: &TempDir) -> App {
    App::open(
        dir.path().join("state"),
        dir.path().join("downloads"),
        true,
        false,
    )
    .unwrap()
}

fn press(app: &mut App, key: Key) -> Result<(), String> {
    app.input(Event::Key(KeyEvent::new(key, KeyModifiers::NONE)))
}

fn keys(app: &mut App, keys: &[Key]) {
    for key in keys {
        press(app, *key).unwrap();
    }
}

fn ctrl(app: &mut App, ch: char) {
    app.input(Event::Key(KeyEvent::new(
        Key::Char(ch),
        KeyModifiers::CONTROL,
    )))
    .unwrap();
}

fn paste(app: &mut App, text: &str) {
    app.input(Event::Paste(text.into())).unwrap();
}

fn render(app: &App, mode: Mode) -> String {
    assert_eq!(app.mode, mode);
    let mut screen = String::new();
    for (w, h) in [(46, 16), (80, 24), (110, 32)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| view::draw(frame, app)).unwrap();
        screen.clear();
        for row in terminal.backend().buffer().content.chunks_exact(w as usize) {
            for cell in row {
                screen.push_str(cell.symbol());
            }
            screen.push('\n');
        }
        assert!(!screen.trim().is_empty());
        assert!(!screen.contains('\x1b'));
    }
    screen
}

async fn settle(app: &mut App) {
    timeout(Duration::from_secs(5), async {
        while app.busy || app.search.is_some() {
            tokio::task::yield_now().await;
            app.receive();
        }
    })
    .await
    .expect("frontend task did not answer");
}

#[tokio::test]
async fn landing_input_help_and_safe_paste() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    assert!(render(&app, Mode::Query).contains("Search"));
    keys(&mut app, &[Char('?')]);
    render(&app, Mode::Help);
    keys(&mut app, &[Down, Up, Esc, Enter, Down]);
    assert!(render(&app, Mode::Suggestions).contains(PICKS[1]));
    assert!(app.search.is_none());
    keys(&mut app, &[Esc]);
    paste(&mut app, "春の鉄道");
    keys(&mut app, &[Left, Backspace, Home, Delete, End]);
    assert_eq!(app.editor.value, "の道");
    paste(&mut app, &"大".repeat(200));
    render(&app, Mode::Query);
    assert!(app.input(Event::Paste("a\nb".into())).is_err());
    assert!(app.input(Event::Paste("a\x1b[2J".into())).is_err());
    assert!(app.input(Event::Paste("x".repeat(8193))).is_err());
    ctrl(&mut app, 'u');
    paste(&mut app, "magnet:?xt=invalid");
    assert!(press(&mut app, Enter).is_err());
    assert!(app.search.is_none());
    keys(&mut app, &[Key::Tab]);
    assert_eq!(app.tab, Tab::Transfers);
    assert!(render(&app, Mode::List).contains("No transfers"));
    keys(&mut app, &[Char('a')]);
    render(&app, Mode::Source);
    paste(&mut app, &"a".repeat(40));
    keys(&mut app, &[Enter]);
    render(&app, Mode::Filename);
    assert!(!app.drafts[0].http);
    ctrl(&mut app, 'p');
    assert!(app.drafts[0].opts.private);
    keys(&mut app, &[Esc]);
    assert!(app.drafts.is_empty());
    assert!(app.snapshot.jobs.is_empty());
    ctrl(&mut app, 'c');
    assert!(app.quit);
}

#[tokio::test]
async fn narrow_indexer_and_worker_hints_survive_notices() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    let narrow = |app: &App| {
        let mut screen = Terminal::new(TestBackend::new(46, 16)).unwrap();
        screen.draw(|frame| view::draw(frame, app)).unwrap();
        screen
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
    };
    keys(&mut app, &[Key::Tab]);
    let text = narrow(&app);
    assert!(text.contains("W Help") && !text.contains("W Start"));
    app.notice = press(&mut app, Char('w')).unwrap_err();
    assert!(narrow(&app).contains("maglev run --watch"));
    keys(&mut app, &[Char('i')]);
    app.at[2] = app
        .backend
        .indexers
        .iter()
        .position(|p| p.warning.is_some())
        .unwrap();
    keys(&mut app, &[Char(' ')]);
    let text = narrow(&app);
    assert!(text.contains("Malware risk. Check names and sizes."));
    assert!(text.contains("Indexer selection saved"));
    for (index, max) in [(0, 64), (4, 32), (7, 100), (8, 60)] {
        for n in [0, max + 1] {
            assert_eq!(
                app.setting(index, Some(n)).unwrap_err(),
                format!("Choose a value from 1 to {max}.")
            );
        }
    }
}

#[tokio::test]
async fn settings_save_exact_rates_and_terminal_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    keys(&mut app, &[BackTab]);
    assert_eq!(app.tab, Tab::Settings);
    assert!(render(&app, Mode::List).contains("Settings"));
    for (index, value) in [
        (0, "2"),
        (1, "123457"),
        (2, "76543"),
        (4, "7"),
        (7, "24"),
        (8, "9"),
    ] {
        app.at[Tab::Settings as usize] = index;
        keys(&mut app, &[Enter]);
        render(&app, Mode::Number(index));
        ctrl(&mut app, 'u');
        if index == 4 {
            paste(&mut app, "33");
            assert!(press(&mut app, Enter).is_err());
            assert_eq!(app.prefs.segments, Prefs::default().segments);
            ctrl(&mut app, 'u');
        }
        paste(&mut app, value);
        keys(&mut app, &[Enter]);
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.values()[index], value);
    }
    for index in [3, 5, 6, 9, 10] {
        app.at[Tab::Settings as usize] = index;
        keys(&mut app, &[Char(' ')]);
    }
    drop(app);
    let mut app = open(&dir);
    let config = app.snapshot.config;
    assert_eq!(config.download_bps, 123457);
    assert_eq!(config.upload_bps, 76543);
    assert!(config.offline);
    assert_eq!(app.prefs.segments, 7);
    assert!(app.prefs.private && app.prefs.seed && app.prefs.include_dead);
    assert!(!app.prefs.motion);
    assert_eq!((app.prefs.limit, app.prefs.timeout), (24, 9));
    keys(&mut app, &[BackTab, Down, Enter]);
    assert_eq!(app.editor.value, "123457");
    keys(&mut app, &[Enter, End, Enter]);
    assert_eq!(app.snapshot.config.download_bps, 123457);
    assert_eq!(app.tab, Tab::Indexers);
    render(&app, Mode::List);
    let original = app.prefs.indexers.clone();
    keys(&mut app, &[Char(' ')]);
    assert_ne!(app.prefs.indexers, original);
    assert_eq!(
        Prefs::load(&app.state).unwrap().indexers,
        app.prefs.indexers
    );
    keys(&mut app, &[Char('d')]);
    assert_eq!(app.prefs.indexers, original);
    app.query = "old search".into();
    keys(&mut app, &[Enter]);
    assert_eq!(app.tab, Tab::Search);
    assert_eq!(app.mode, Mode::Query);
    assert_eq!(app.editor.value, "old search");
    assert!(app.search.is_none());
}

#[tokio::test]
async fn local_media_digest_and_queue_controls() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    keys(&mut app, &[Esc, Char('m')]);
    render(&app, Mode::MediaUrl);
    paste(&mut app, "https://example.invalid/movie?key=hidden-value");
    keys(&mut app, &[Enter, Char('h')]);
    render(&app, Mode::Mime);
    paste(&mut app, "application/vnd.apple.mpegurl");
    keys(&mut app, &[Enter]);
    let screen = render(&app, Mode::List);
    assert!(screen.contains("HLS"));
    assert!(!screen.contains("hidden-value"));
    keys(&mut app, &[Char('d')]);
    assert_eq!(app.editor.value, "movie");
    ctrl(&mut app, 's');
    render(&app, Mode::Digest);
    paste(&mut app, "invalid");
    assert!(press(&mut app, Enter).is_err());
    ctrl(&mut app, 'u');
    let digest = "af".repeat(32);
    paste(&mut app, &digest);
    keys(&mut app, &[Enter]);
    assert_eq!(app.drafts[0].opts.sha256.as_ref(), Some(&digest));
    ctrl(&mut app, 'u');
    paste(&mut app, "movie.m3u8");
    keys(&mut app, &[Enter, Enter]);
    settle(&mut app).await;
    assert_eq!(app.tab, Tab::Transfers);
    assert_eq!(app.snapshot.jobs.len(), 1);
    assert!(render(&app, Mode::List).contains("movie.m3u8"));
    let id = app.snapshot.jobs[0].id;
    for state in [State::Paused, State::Queued] {
        keys(&mut app, &[Enter]);
        settle(&mut app).await;
        assert_eq!(app.snapshot.jobs[0].state, state);
    }
    keys(&mut app, &[Char('x')]);
    render(&app, Mode::Confirm(Action::Cancel, id));
    keys(&mut app, &[Esc]);
    assert_eq!(app.snapshot.jobs[0].state, State::Queued);
    keys(&mut app, &[Char('x'), Char('y')]);
    settle(&mut app).await;
    assert_eq!(app.snapshot.jobs[0].state, State::Cancelled);
    keys(&mut app, &[Char('d')]);
    render(&app, Mode::Confirm(Action::Remove, id));
    keys(&mut app, &[Char('y')]);
    settle(&mut app).await;
    assert!(app.snapshot.jobs.is_empty());
}

// Use a real search response without installing a process-wide indexer or
// touching public mirrors. There is only one HTTP request. In particular,
// batch selection must resolve both editions from the displayed response.
async fn editions() -> Arc<Response> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut lines = BufReader::new(&mut socket).lines();
        assert!(
            lines
                .next_line()
                .await
                .unwrap()
                .unwrap()
                .contains("query=Atlas")
        );
        while !lines.next_line().await.unwrap().unwrap().is_empty() {}
        let feed = concat!(
            "<feed><entry><id>/ebooks/41.opds</id><title>Atlas</title></entry>",
            "<entry><id>/ebooks/42.opds</id><title>Atlas</title></entry></feed>"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{feed}",
            feed.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let index = Indexer::mirror("gutenberg", &base).unwrap();
    let reply = Search::new()
        .unwrap()
        .search(&Query::new("Atlas", vec![index]))
        .await
        .unwrap();
    assert_eq!(reply.results().len(), 2);
    server.await.unwrap();
    Arc::new(reply)
}

#[tokio::test]
async fn batch_marks_cancellation_and_partial_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    app.query = "Atlas".into();
    app.switch(Tab::Search);
    let reply = editions().await;
    app.tx
        .send(Update::Found(app.generation, Ok(reply.clone())))
        .unwrap();
    app.receive();
    assert!(render(&app, Mode::List).contains("Atlas"));
    keys(&mut app, &[Char(' '), Down, Char(' '), Char('d')]);
    assert_eq!(app.marks, BTreeSet::from([0, 1]));
    let screen = render(&app, Mode::Batch);
    assert!(screen.contains("Atlas.epub"));
    assert!(screen.contains("Atlas (2).epub"));
    for (draft, hit) in app.drafts.iter().zip(reply.results()) {
        assert_eq!(draft.selection.as_ref(), Some(&hit.selection));
    }
    // This current-thread test does not yield between the submit and Esc.
    keys(&mut app, &[Enter, Esc]);
    assert!(app.batch.as_ref().unwrap().is_cancelled());
    settle(&mut app).await;
    assert!(app.snapshot.jobs.is_empty());
    assert_eq!(app.marks.len(), 2);

    // A competing writer takes one filename between review and commit.
    keys(&mut app, &[Char('d')]);
    let conflict = app.backend.downloads.join(&app.drafts[1].opts.filename);
    std::fs::write(&conflict, "existing").unwrap();
    keys(&mut app, &[Enter, Enter]);
    settle(&mut app).await;
    assert_eq!(app.snapshot.jobs.len(), 1);
    assert_eq!(app.marks, BTreeSet::from([1]));
    assert!(app.added.contains(&reply.results()[0].selection));
    assert_eq!(app.failures.len(), 1);
    keys(&mut app, &[Home]);
    assert!(press(&mut app, Enter).is_err());
    keys(&mut app, &[Char('d')]);
    render(&app, Mode::Filename);
    assert_eq!(
        app.drafts[0].selection.as_ref(),
        Some(&reply.results()[1].selection)
    );
    keys(&mut app, &[Enter]);
    settle(&mut app).await;
    assert_eq!(app.tab, Tab::Transfers);
    assert_eq!(app.snapshot.jobs.len(), 2);
    assert!(app.marks.is_empty());
    assert_eq!(std::fs::read_to_string(conflict).unwrap(), "existing");

    // A late response from a previously selected source must stay discarded.
    let old = app.generation;
    app.marks.insert(0);
    keys(&mut app, &[Char('i'), Char(' ')]);
    app.tx.send(Update::Found(old, Ok(reply))).unwrap();
    app.receive();
    assert!(app.hits().is_empty());
    assert!(app.marks.is_empty());
}

#[tokio::test]
async fn search_controls_do_not_fall_back_to_public_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    // Keep the engine offline even if a key unexpectedly starts a search.
    app.setting(3, None).unwrap();
    assert!(app.snapshot.config.offline);
    keys(&mut app, &[Char('s'), Down]);
    render(&app, Mode::Sort);
    keys(&mut app, &[Enter]);
    assert_eq!(app.sort, Sort::Seeders);
    keys(&mut app, &[Esc, Char('c'), End]);
    render(&app, Mode::Category);
    keys(&mut app, &[Enter]);
    assert_eq!(app.category, Category::Other);
    paste(&mut app, "Atlas");
    keys(&mut app, &[Enter]);
    assert!(app.search.is_some());
    render(&app, Mode::List);
    keys(&mut app, &[Esc]);
    assert!(app.search.is_none());
    let mut prefs = app.prefs.clone();
    prefs.indexers.clear();
    app.update(prefs).unwrap();
    keys(&mut app, &[Char('/')]);
    assert!(press(&mut app, Enter).is_err());
    assert!(app.search.is_none());
    assert!(Prefs::load(&app.state).unwrap().indexers.is_empty());

    paste(&mut app, "https://example.invalid/item.bin");
    keys(&mut app, &[Enter, Enter]);
    ctrl(&mut app, 'c');
    assert!(app.quit);
    assert!(app.batch.as_ref().unwrap().is_cancelled());
    settle(&mut app).await;
    assert!(app.snapshot.jobs.is_empty());
}

#[tokio::test]
async fn cli_preferences_and_ui_share_validation_and_reset() {
    use super::super::{Cli, Command};
    use clap::Parser;
    let dir = tempfile::tempdir().unwrap();
    let state = open(&dir).state;
    let change = |args: &[&str]| {
        let cli = Cli::try_parse_from(
            ["maglev", "preferences"]
                .into_iter()
                .chain(args.iter().copied()),
        )
        .unwrap();
        let Command::Preferences(options) = cli.command else {
            unreachable!()
        };
        preferences(&state, options)
    };
    change(&[
        "--indexer",
        "gutenberg",
        "--segments",
        "5",
        "--motion",
        "false",
    ])
    .unwrap();
    assert!(change(&["--indexer", "gutenberg,gutenberg"]).is_err());
    assert!(change(&["--timeout", "0"]).is_err());
    let app = open(&dir);
    assert_eq!(app.prefs.indexers, ["gutenberg"]);
    assert_eq!(app.prefs.segments, 5);
    assert!(!app.prefs.motion);
    std::fs::write(state.join("terminal.json"), b"{").unwrap();
    assert!(Prefs::load(&state).is_err());
    let restored = change(&["--reset"]).unwrap();
    assert_eq!(restored, serde_json::json!(Prefs::default()));
    assert_eq!(open(&dir).prefs.indexers, Prefs::default().indexers);
}

#[tokio::test]
async fn filter_shortcuts_cannot_resend_a_title_after_switching_indexers() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    app.query = "private title".into();
    app.reply = Some(editions().await);
    app.switch(Tab::Indexers);
    keys(&mut app, &[Key::Char(' '), Key::Enter]);
    assert!(app.reply.is_none());
    for key in ['s', 'c'] {
        keys(&mut app, &[Key::Esc, Key::Char(key), Key::Down, Key::Enter]);
        assert_eq!(app.mode, Mode::Query);
        assert_eq!(app.editor.value, "private title");
        assert!(app.search.is_none());
        keys(&mut app, &[Key::F(1)]);
        ctrl(&mut app, 'u');
        keys(&mut app, &[Key::F(1)]);
        assert_eq!(app.editor.value, "private title");
    }
}

#[tokio::test]
async fn pending_search_cannot_populate_a_new_sort_or_category() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    let response = editions().await;
    for key in ['s', 'c'] {
        app.switch(Tab::Indexers);
        keys(&mut app, &[Key::PageDown]);
        assert_eq!(app.at[2], 8);
        keys(&mut app, &[Key::Char('k'), Key::PageUp]);
        assert_eq!(app.at[2], 0);
        app.query = "Atlas".into();
        app.switch(Tab::Search);
        let previous = app.generation;
        app.search = Some(tokio::spawn(std::future::pending()));
        keys(&mut app, &[Key::Char(key), Key::Down, Key::Enter]);
        assert!(app.search.is_none());
        app.tx
            .send(Update::Found(previous, Ok(response.clone())))
            .unwrap();
        app.receive();
        keys(&mut app, &[Key::Esc]);
        assert!(app.hits().is_empty());
    }
}

#[tokio::test]
async fn landing_shortcuts_and_draft_survive_a_settings_detour() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir);
    for (w, h) in [(46, 16), (80, 24), (110, 32)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| view::draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let screen: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
        assert!(screen.contains("Enter Search or browse · Tab Transfers"));
        assert!(screen.contains("Shift+Tab Settings · F1 Keys · Ctrl+C Quit"));
        assert!(screen.contains("F2 6 indexers · 0 active · 0 transfers"));
    }
    paste(&mut app, "draft");
    keys(&mut app, &[Key::F(2)]);
    assert_eq!(app.tab, Tab::Indexers);
    assert!(render(&app, Mode::List).contains("D Public defaults"));
    keys(&mut app, &[Enter, Left, BackTab, Key::Tab]);
    assert_eq!(app.editor.value, "draft");
    assert_eq!(app.editor.at, 4);
    keys(&mut app, &[Key::Tab, Char('i'), Enter]);
    assert_eq!(app.editor.value, "draft");
    assert!(app.query.is_empty() && app.search.is_none());
    app.query = "prior title".to_owned();
    ctrl(&mut app, 'u');
    keys(&mut app, &[Key::F(2), Enter]);
    assert!(app.editor.value.is_empty());
    assert!(app.search.is_none());
    ctrl(&mut app, 'u');
    paste(&mut app, "https://example.org/image.torrent?data=1");
    keys(&mut app, &[Enter]);
    assert!(render(&app, Mode::Filename).contains("saves the .torrent file only"));
}
