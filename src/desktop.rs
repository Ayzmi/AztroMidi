use crate::{
    humanize::Humanizer,
    keys,
    library::{self, Library},
    midi::Midi,
    playback::{self, Command, Engine, Snapshot, State},
    schedule::{self, Event},
    settings::{self, Output, Settings},
    win::{self, Message, Native, mini},
};
use eframe::egui::{self, Key, Pos2, Vec2, ViewportBuilder, ViewportCommand, WindowLevel};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::HWND;

mod ui;

const APP: &str = "AztroMidi";
const SAVE_DELAY: Duration = Duration::from_millis(350);
const MINI_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Page {
    Player,
    Finder,
    Humanize,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Audio,
    LibraryAndWindow,
    Hotkeys,
}

impl SettingsTab {
    fn title(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::LibraryAndWindow => "Library & window",
            Self::Hotkeys => "Hotkeys",
        }
    }
}

impl Page {
    fn parse(page: &str) -> Self {
        match page {
            "Song finder" => Self::Finder,
            "Humanize" => Self::Humanize,
            "Settings" => Self::Settings,
            _ => Self::Player,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Player => "Player",
            Self::Finder => "Song finder",
            Self::Humanize => "Humanize",
            Self::Settings => "Settings",
        }
    }
}

pub fn run() {
    if let Err(error) = launch() {
        win::error_box(&error.to_string());
    }
}

fn launch() -> Result<(), Box<dyn std::error::Error>> {
    let current = std::env::current_dir()?;
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|arg| current.join(arg))
        .collect();
    let Some(instance) = win::Instance::acquire(&args)? else {
        return Ok(());
    };
    win::keep_audio_responsive();
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap_or(&current);
    let data_dir = settings::storage(dir);
    let settings_path = data_dir.join("settings.json");
    let settings = Settings::load(&settings_path);
    let fallback_songs = data_dir.join("songs");
    let mut viewport = ViewportBuilder::default()
        .with_title(APP)
        .with_inner_size(Vec2::new(
            settings.window_width.unwrap_or(1000.0).clamp(820.0, 3500.0) as f32,
            settings.window_height.unwrap_or(700.0).clamp(600.0, 2200.0) as f32,
        ))
        .with_min_inner_size([820.0, 600.0])
        .with_maximized(settings.window_maximized)
        .with_window_level(if settings.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        })
        .with_drag_and_drop(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../docs/images/logo.png")) {
        viewport = viewport.with_icon(icon);
    }
    if let Some((left, top)) = settings.window_left.zip(settings.window_top)
        && left.abs() < 20_000.0
        && top.abs() < 20_000.0
    {
        viewport = viewport.with_position(Pos2::new(left as f32, top as f32));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        APP,
        options,
        Box::new(move |cc| {
            let native = Native::new(&cc.egui_ctx, instance)?;
            let hwnd = cc
                .window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(raw) => Some(raw.hwnd.get() as HWND),
                    _ => None,
                })
                .unwrap_or_else(null_mut);
            win::style_window(hwnd);
            ui::setup(&cc.egui_ctx);
            let mut app = Desktop::new(
                cc.egui_ctx.clone(),
                hwnd,
                native,
                settings_path,
                fallback_songs,
                settings,
            )?;
            if !args.is_empty() {
                app.enqueue_import(args);
            }
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

struct SongState {
    path: PathBuf,
    title: String,
    midi: Midi,
    enabled: Vec<bool>,
    transpose: i32,
    voice_transpose: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Good,
    Warn,
}

struct Toast {
    text: String,
    kind: ToastKind,
    until: Instant,
}

enum CableTest {
    Running(Receiver<Result<f32, String>>),
    Done(Result<f32, String>),
}

// Picks up finished MIDI downloads so a converted score lands in the library
// without a trip through the Open dialog.
struct Downloads {
    folder: PathBuf,
    seen: HashMap<PathBuf, u64>,
    handled: HashMap<PathBuf, u64>,
    primed: bool,
    next: Instant,
    added: u32,
    last: Option<PathBuf>,
}

impl Downloads {
    const INTERVAL: Duration = Duration::from_millis(1200);

    fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            seen: HashMap::new(),
            handled: HashMap::new(),
            primed: false,
            next: Instant::now(),
            added: 0,
            last: None,
        }
    }

    // A file only counts once two polls saw the same size, so half-written
    // downloads are left alone.
    fn due(&mut self, now: Instant) -> Vec<PathBuf> {
        if now < self.next {
            return Vec::new();
        }
        self.next = now + Self::INTERVAL;
        let files = self.list();
        if !self.primed {
            // Whatever was already sitting in the folder is old news.
            self.handled = files.clone();
            self.seen = files;
            self.primed = true;
            return Vec::new();
        }
        let mut fresh = Vec::new();
        for (path, size) in &files {
            if self.seen.get(path) == Some(size)
                && self.handled.get(path) != Some(size)
                && midi_header(path)
            {
                fresh.push(path.clone());
            }
        }
        fresh.sort();
        fresh.truncate(4);
        for path in &fresh {
            if let Some(size) = files.get(path) {
                self.handled.insert(path.clone(), *size);
            }
        }
        // A deleted download may be fetched again later under the same name.
        self.handled.retain(|path, _| files.contains_key(path));
        self.seen = files;
        fresh
    }

    fn list(&self) -> HashMap<PathBuf, u64> {
        let mut files = HashMap::new();
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return files;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let midi = path.extension().and_then(|extension| extension.to_str());
            if !midi.is_some_and(|extension| {
                extension.eq_ignore_ascii_case("mid") || extension.eq_ignore_ascii_case("midi")
            }) {
                continue;
            }
            // A download still being written has a zero size.
            if let Ok(metadata) = entry.metadata()
                && metadata.is_file()
                && metadata.len() > 0
            {
                files.insert(path, metadata.len());
            }
        }
        files
    }
}

impl SongState {
    fn transpose(&self, output: Output) -> i32 {
        if output == Output::Voice {
            self.voice_transpose
        } else {
            self.transpose
        }
    }
}

struct Desktop {
    ctx: egui::Context,
    hwnd: HWND,
    native: Native,
    engine: Engine,
    settings: Settings,
    saved: Settings,
    settings_path: PathBuf,
    fallback_songs: PathBuf,
    page: Page,
    settings_tab: SettingsTab,
    library: Library,
    filter: String,
    favorites_only: bool,
    visible_filter: Option<(String, bool, u64)>,
    visible_songs: Vec<usize>,
    selected: Option<PathBuf>,
    song: Option<SongState>,
    events: Arc<[Event]>,
    generation: u64,
    finished: u64,
    import_queue: VecDeque<Vec<PathBuf>>,
    hotkey_errors: Vec<String>,
    hint: String,
    mini: Option<mini::Mini>,
    mini_update_at: Instant,
    seek_preview: Option<f64>,
    loop_a: Option<f64>,
    loop_b: Option<f64>,
    save_at: Option<Instant>,
    save_worker: Option<JoinHandle<(Settings, std::io::Result<()>)>>,
    save_error: Option<String>,
    rebuild_at: Option<Instant>,
    voice_devices: Option<Result<crate::voice::Devices, String>>,
    live_input: bool,
    live_keys: [Option<u8>; 128],
    key_glow: [f32; 128],
    page_fade: f32,
    nav_bar_y: f32,
    event_density: Vec<f32>,
    toast: Option<Toast>,
    cable_test: Option<CableTest>,
    autostart: bool,
    finder_link: String,
    finder_autofilled: bool,
    downloads: Option<Downloads>,
}

impl Desktop {
    fn new(
        ctx: egui::Context,
        hwnd: HWND,
        native: Native,
        settings_path: PathBuf,
        fallback_songs: PathBuf,
        settings: Settings,
    ) -> std::io::Result<Self> {
        let saved = settings.clone();
        let page = Page::parse(&settings.last_page);
        let mut library = Library::new(library_folder(&settings, &fallback_songs));
        library.set_sort(settings.library_sort);
        let engine = Engine::spawn(ctx.clone())?;
        let mut app = Self {
            ctx,
            hwnd,
            native,
            engine,
            settings,
            saved,
            settings_path,
            fallback_songs,
            page,
            settings_tab: SettingsTab::Audio,
            library,
            filter: String::new(),
            favorites_only: false,
            visible_filter: None,
            visible_songs: Vec::new(),
            selected: None,
            song: None,
            events: Arc::new([]),
            generation: 0,
            finished: 0,
            import_queue: VecDeque::new(),
            hotkey_errors: Vec::new(),
            hint: "Open a MIDI file or choose a library folder.".into(),
            mini: None,
            mini_update_at: Instant::now(),
            seek_preview: None,
            loop_a: None,
            loop_b: None,
            save_at: None,
            save_worker: None,
            save_error: None,
            rebuild_at: None,
            voice_devices: None,
            live_input: false,
            live_keys: [None; 128],
            key_glow: [0.0; 128],
            page_fade: 1.0,
            nav_bar_y: 0.0,
            event_density: Vec::new(),
            toast: None,
            cable_test: None,
            autostart: win::autostart_enabled(),
            finder_link: String::new(),
            finder_autofilled: false,
            downloads: None,
        };
        app.register_hotkeys();
        app.configure();
        let last = PathBuf::from(&app.settings.last_song);
        let restore_song = last.is_file();
        if restore_song {
            app.library.add([last.clone()]);
        }
        app.reload_library();
        if restore_song {
            app.load_song(&last, false);
        }
        Ok(app)
    }

    fn configure(&self) {
        self.engine.send(Command::Configure {
            output: self.settings.output,
            speed: self.settings.speed,
            velocity: self.settings.velocity_keys,
            voice: self.settings.voice.clone(),
        });
    }

    fn register_hotkeys(&mut self) {
        self.hotkey_errors = self
            .native
            .register_hotkeys(self.settings.hotkeys.bindings());
    }

    fn reload_library(&mut self) {
        self.visible_filter = None;
        if let Err(error) = self.library.reload(&self.ctx) {
            self.hint = format!("Could not read the library: {error}");
        }
    }

    fn set_library(&mut self, dir: PathBuf) {
        self.settings.library_folder = dir.to_string_lossy().into_owned();
        self.library.root = dir;
        self.reload_library();
    }

    fn choose_folder(&mut self) {
        self.end_live_input();
        let dialog = rfd::FileDialog::new().set_title("Choose MIDI library");
        let dialog = if self.library.root.is_dir() {
            dialog.set_directory(&self.library.root)
        } else {
            dialog
        };
        if let Some(folder) = dialog.pick_folder() {
            self.set_library(folder);
        }
    }

    fn choose_files(&mut self) {
        self.end_live_input();
        let dialog = rfd::FileDialog::new()
            .set_title("Open MIDI files")
            .add_filter("MIDI", &["mid", "midi", "rmi"]);
        if let Some(paths) = dialog.pick_files() {
            self.enqueue_import(paths);
        }
    }

    fn choose_downloads_folder(&mut self) {
        self.end_live_input();
        let mut dialog = rfd::FileDialog::new().set_title("Folder to watch for MIDI downloads");
        if let Some(folder) = downloads_folder(&self.settings) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.settings.finder_folder = folder.to_string_lossy().into_owned();
            self.downloads = None;
        }
    }

    fn sync_downloads(&mut self, now: Instant) {
        if !self.settings.finder_watch_downloads {
            self.downloads = None;
            return;
        }
        let Some(folder) = downloads_folder(&self.settings) else {
            self.downloads = None;
            return;
        };
        if !matches!(&self.downloads, Some(downloads) if downloads.folder == folder) {
            self.downloads = Some(Downloads::new(folder));
        }
        let fresh = self
            .downloads
            .as_mut()
            .map_or_else(Vec::new, |downloads| downloads.due(now));
        if let Some(first) = fresh.first() {
            let name = first
                .file_name()
                .map_or_else(|| first.to_string_lossy(), |name| name.to_string_lossy());
            self.hint = format!("New download found: {name}");
            if let Some(downloads) = self.downloads.as_mut() {
                downloads.added += fresh.len() as u32;
                downloads.last = Some(first.clone());
            }
            self.enqueue_import(fresh);
        }
        let wait = self.downloads.as_ref().map_or(Duration::ZERO, |downloads| {
            downloads.next.saturating_duration_since(now)
        });
        self.ctx
            .request_repaint_after(wait.max(Duration::from_millis(40)));
    }

    fn open_folder(&mut self, path: &Path) {
        if let Err(error) = std::process::Command::new("explorer.exe")
            .arg("/select,")
            .arg(path)
            .spawn()
        {
            self.hint = format!("Could not open Explorer: {error}");
        }
    }

    fn enqueue_import(&mut self, files: Vec<PathBuf>) {
        if !files.is_empty() {
            self.import_queue.push_back(files);
            self.show_page(Page::Player);
        }
    }

    fn update_import(&mut self) {
        if let Some(result) = self.library.imported() {
            let count = result.paths.len();
            if let Some(first) = result.paths.first().cloned() {
                self.library.add(result.paths);
                self.visible_filter = None;
                self.library.scan_durations(&self.ctx);
                self.favorites_only = false;
                self.filter.clear();
                if self.snapshot().playing() {
                    self.selected = Some(first);
                } else {
                    self.load_song(&first, false);
                }
                if let Some(error) = result.error {
                    self.hint = format!("Some files could not be imported: {error}");
                    self.toast("Some files could not be imported.", ToastKind::Warn);
                } else {
                    self.toast(
                        match count {
                            1 => "Imported 1 song.".into(),
                            count => format!("Imported {count} songs."),
                        },
                        ToastKind::Good,
                    );
                }
            } else {
                self.hint = result
                    .error
                    .unwrap_or_else(|| "No MIDI files found.".into());
            }
        }
        if !self.library.importing()
            && let Some(paths) = self.import_queue.pop_front()
        {
            self.library.root = library_folder(&self.settings, &self.fallback_songs);
            if let Err(error) = self
                .library
                .import(&self.ctx, paths, self.settings.drop_action)
            {
                self.hint = format!("Could not start importing MIDI files: {error}");
                self.ctx.request_repaint();
            }
        }
    }

    fn load_song(&mut self, path: &Path, start: bool) -> bool {
        let midi = match Midi::load(path) {
            Ok(midi) => midi,
            Err(error) => {
                self.hint = format!("Could not open {}: {error}", path.display());
                return false;
            }
        };
        let title = path
            .file_stem()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let enabled = midi
            .tracks
            .iter()
            .map(|track| track.note_count > 0)
            .collect();
        let mut song = SongState {
            path: path.to_path_buf(),
            title,
            midi,
            enabled,
            transpose: 0,
            voice_transpose: 0,
        };
        let tuning = self
            .settings
            .remember_song
            .then(|| self.settings.song_tuning.get(&tuning_key(path)))
            .flatten()
            .cloned();
        if let Some(tuning) = tuning {
            song.transpose = tuning.transpose;
            song.voice_transpose = tuning.voice_transpose;
            self.settings.speed = tuning.speed;
            self.configure();
        } else if self.settings.auto_transpose {
            song.transpose = auto_transpose(&song, &self.settings);
        }
        self.ctx
            .send_viewport_cmd(ViewportCommand::Title(format!("{APP} — {}", song.title)));
        self.song = Some(song);
        self.selected = Some(path.to_path_buf());
        self.seek_preview = None;
        self.clear_loop();
        self.settings.last_song = path.to_string_lossy().into_owned();
        self.generation += 1;
        self.finished = 0;
        self.key_glow.fill(0.0);
        self.rebuild(false);
        self.set_loaded_hint();
        if start {
            self.engine.send(Command::Play(0.0));
        }
        true
    }

    fn set_loaded_hint(&mut self) {
        self.hint = match self.settings.output {
            Output::Keyboard => "Loaded. Press Play when your Roblox piano is ready.",
            Output::Preview => "Loaded. Press Play to listen on this PC.",
            Output::Voice => "Loaded. Press Play to send the piano to your audio device.",
        }
        .into();
    }

    fn rebuild(&mut self, preserve_position: bool) {
        self.rebuild_at = None;
        let Some(song) = &self.song else { return };
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let mut humanizer = Humanizer::new(self.settings.humanize.clone(), seed);
        self.events = schedule::build(
            &song.midi,
            &song.enabled,
            song.transpose(self.settings.output),
            &self.settings,
            &mut humanizer,
        )
        .into();
        self.event_density = event_density(&self.events);
        self.engine.send(Command::Load {
            events: self.events.clone(),
            humanizer,
            generation: self.generation,
            preserve_position,
        });
    }

    fn defer_rebuild(&mut self) {
        self.rebuild_at = Some(Instant::now() + Duration::from_millis(160));
        self.ctx.request_repaint_after(Duration::from_millis(160));
    }

    fn snapshot(&self) -> Snapshot {
        let snapshot = self.engine.snapshot();
        if snapshot.generation == self.generation {
            snapshot
        } else {
            Snapshot {
                length: self.events.last().map_or(0.0, |event| event.time),
                ..Default::default()
            }
        }
    }

    fn play(&mut self, countdown: bool) {
        if self.events.is_empty() {
            self.hint = if self.song.is_some() {
                "Enable a playable track before starting playback."
            } else {
                "Load a MIDI with playable tracks first."
            }
            .into();
            return;
        }
        if self.settings.output == Output::Keyboard
            && self.settings.auto_focus_roblox
            && !win::roblox_focused()
            && !win::focus_roblox()
        {
            self.hint = "Switch to Roblox to start playback.".into();
        }
        let use_countdown = countdown && self.settings.output == Output::Keyboard;
        self.engine.send(Command::Play(if use_countdown {
            f64::from(self.settings.countdown_seconds)
        } else {
            0.0
        }));
    }

    fn toggle_play(&mut self, from_hotkey: bool) {
        let snapshot = self.snapshot();
        if from_hotkey && snapshot.waiting && snapshot.state == State::Playing {
            let focused = win::focus_roblox();
            self.hint = if focused {
                "Returned to Roblox."
            } else {
                "Could not focus Roblox."
            }
            .into();
        } else if snapshot.playing() {
            self.engine.send(Command::Pause);
        } else {
            self.play(snapshot.state != State::Paused);
        }
    }

    fn select(&mut self, path: PathBuf) {
        self.selected = Some(path.clone());
        if !self.snapshot().playing() && !self.is_current(&path) {
            self.load_song(&path, false);
        }
    }

    fn play_selected(&mut self) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let playing = self.snapshot().playing();
        if !self.is_current(&path) {
            if self.load_song(&path, playing) && !playing {
                self.play(true);
            }
        } else if !playing {
            self.play(true);
        }
    }

    fn is_current(&self, path: &Path) -> bool {
        self.song
            .as_ref()
            .is_some_and(|song| library::same(&song.path, path))
    }

    fn refresh_visible_songs(&mut self) {
        // The revision guard matters: library.add/reload re-sort the songs, so a
        // cached row would otherwise point at a different song until the next
        // filter change.
        let revision = self.library.revision();
        if self
            .visible_filter
            .as_ref()
            .is_some_and(|(filter, favorites, cached)| {
                filter == &self.filter && *favorites == self.favorites_only && *cached == revision
            })
        {
            return;
        }
        self.visible_filter = Some((self.filter.clone(), self.favorites_only, revision));
        let query = self.filter.trim().to_lowercase();
        self.visible_songs.clear();
        self.visible_songs.extend(
            self.library
                .songs
                .iter()
                .enumerate()
                .filter(|(_, song)| {
                    song.matches(&query)
                        && (!self.favorites_only || library::favorite(&self.settings, &song.path))
                })
                .map(|(index, _)| index),
        );
    }

    fn step(&mut self, direction: isize, auto_play: bool) {
        self.refresh_visible_songs();
        if self.visible_songs.is_empty() {
            return;
        }
        let index = self
            .visible_songs
            .iter()
            .position(|index| self.is_current(&self.library.songs[*index].path));
        let start = index.map_or(if direction > 0 { -1 } else { 0 }, |index| index as isize);
        let count = self.visible_songs.len() as isize;
        for offset in 1..=count {
            let next = (start + direction * offset).rem_euclid(count) as usize;
            let song = &self.library.songs[self.visible_songs[next]];
            if song.duration == library::SongDuration::Unreadable {
                continue;
            }
            let path = song.path.clone();
            if self.load_song(&path, auto_play) {
                return;
            }
        }
        self.hint = "No readable MIDI files match this view.".into();
    }

    fn random_song(&mut self) {
        self.refresh_visible_songs();
        let playable: Vec<_> = self
            .visible_songs
            .iter()
            .map(|index| &self.library.songs[*index])
            .filter(|song| song.duration != library::SongDuration::Unreadable)
            .map(|song| song.path.clone())
            .collect();
        if playable.is_empty() {
            self.toast("No playable songs in this view.", ToastKind::Warn);
            return;
        }
        // Pick a different song when the view has another one to offer.
        let current = self.song.as_ref().map(|song| &song.path);
        let mut pool: Vec<_> = playable
            .iter()
            .filter(|path| current.is_none_or(|current| !library::same(current, path)))
            .cloned()
            .collect();
        if pool.is_empty() {
            pool = playable.clone();
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos() as usize;
        let path = pool[seed % pool.len()].clone();
        self.selected = Some(path.clone());
        if self.load_song(&path, false) {
            self.play(true);
        }
    }

    fn favorite(&mut self, path: &Path) {
        self.visible_filter = None;
        if library::favorite(&self.settings, path) {
            self.settings
                .favorites
                .retain(|saved| !library::same(Path::new(saved), path));
        } else {
            self.settings
                .favorites
                .push(path.to_string_lossy().into_owned());
        }
    }

    fn remove(&mut self, path: &Path) {
        self.library.remove(path);
        self.visible_filter = None;
        if self
            .selected
            .as_deref()
            .is_some_and(|selected| library::same(selected, path))
        {
            self.selected = None;
        }
    }

    fn speed(&mut self, change: f64) {
        self.settings.speed = ((self.settings.speed + change) * 100.0).round() / 100.0;
        self.settings.speed = self.settings.speed.clamp(0.25, 2.0);
        self.remember_tuning();
        self.configure();
    }

    fn remember_tuning(&mut self) {
        if !self.settings.remember_song {
            return;
        }
        let Some(song) = &self.song else { return };
        let tuning = settings::SongTuning {
            speed: self.settings.speed,
            transpose: song.transpose,
            voice_transpose: song.voice_transpose,
        };
        self.settings
            .song_tuning
            .insert(tuning_key(&song.path), tuning);
    }

    fn show_page(&mut self, page: Page) {
        if page != Page::Player {
            self.end_live_input();
        }
        if page != self.page {
            self.page_fade = if self.settings.animations { 0.0 } else { 1.0 };
        }
        if page == Page::Finder {
            self.finder_autofilled = false;
        }
        self.page = page;
        self.settings.last_page = page.title().into();
    }

    fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast {
            text: text.into(),
            kind,
            until: Instant::now() + Duration::from_secs(3),
        });
    }

    fn start_cable_test(&mut self) {
        if matches!(self.cable_test, Some(CableTest::Running(_))) {
            return;
        }
        let (send, receive) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("VB-CABLE test".into())
            .spawn(move || {
                let _ = send.send(crate::voice::test_cable());
            });
        self.cable_test = Some(match spawned {
            Ok(_) => CableTest::Running(receive),
            Err(error) => CableTest::Done(Err(error.to_string())),
        });
    }

    fn poll_cable_test(&mut self) {
        let result = {
            let Some(CableTest::Running(receiver)) = &self.cable_test else {
                return;
            };
            match receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Err("The VB-CABLE test stopped unexpectedly.".into())
                }
            }
        };
        let (text, kind) = match &result {
            Ok(peak) if *peak > 0.01 => ("VB-CABLE is routing audio.".into(), ToastKind::Good),
            Ok(_) => (
                "VB-CABLE is connected but silent. Check CABLE Output.".into(),
                ToastKind::Warn,
            ),
            Err(error) => (error.clone(), ToastKind::Warn),
        };
        self.cable_test = Some(CableTest::Done(result));
        self.toast(text, kind);
    }

    fn update_window_level(&self) {
        let level = if self.settings.always_on_top && self.mini.is_none() {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        self.ctx
            .send_viewport_cmd(ViewportCommand::WindowLevel(level));
    }

    fn toggle_mini(&mut self) {
        if self.mini.take().is_some() {
            self.update_window_level();
            win::restore_window(self.hwnd);
        } else {
            match self.native.mini() {
                Ok(mini) => {
                    mini.show(&self.settings);
                    self.mini = Some(mini);
                    self.mini_update_at = Instant::now();
                    self.update_window_level();
                }
                Err(error) => self.hint = format!("Could not open the mini player: {error}"),
            }
        }
    }

    fn native_messages(&mut self) {
        while let Ok(message) = self.native.messages.try_recv() {
            match message {
                Message::Open(paths) => {
                    win::restore_window(self.hwnd);
                    self.enqueue_import(paths);
                }
                Message::Hotkey(index) => match index {
                    0 => self.toggle_play(true),
                    1 => self.engine.send(Command::Stop),
                    2 => self.speed(-0.05),
                    3 => self.speed(0.05),
                    4 => self.step(1, self.snapshot().playing()),
                    5 => {
                        self.settings.humanize.enabled = !self.settings.humanize.enabled;
                        self.rebuild(true);
                    }
                    6 => self.toggle_mini(),
                    7 => self.panic(),
                    _ => {}
                },
                Message::Mini(action) => match action {
                    mini::Action::Toggle => self.toggle_play(false),
                    mini::Action::Stop => self.engine.send(Command::Stop),
                    mini::Action::Previous => self.step(-1, self.snapshot().playing()),
                    mini::Action::Next => self.step(1, self.snapshot().playing()),
                    mini::Action::Slower => self.speed(-0.05),
                    mini::Action::Faster => self.speed(0.05),
                    mini::Action::Snap => {
                        self.settings.mini_snap_to_roblox = !self.settings.mini_snap_to_roblox
                    }
                    mini::Action::Expand => self.toggle_mini(),
                    mini::Action::Moved(x, y) => {
                        self.settings.mini_snap_to_roblox = false;
                        self.settings.mini_left = Some(x);
                        self.settings.mini_top = Some(y);
                    }
                    mini::Action::Seek(fraction) => {
                        let length = self.snapshot().length;
                        self.engine.send(Command::Seek(fraction * length));
                    }
                },
            }
        }
    }

    fn shortcuts(&mut self) {
        let ctx = self.ctx.clone();
        for (key, page) in [
            (Key::Num1, Page::Player),
            (Key::Num2, Page::Humanize),
            (Key::Num3, Page::Settings),
            (Key::Num4, Page::Finder),
        ] {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, key)) {
                self.show_page(page);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::O)) {
            self.choose_files();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::M)) {
            self.toggle_mini();
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Space)
        }) {
            self.panic();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) {
            self.show_page(Page::Player);
            ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("library-search")));
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let command = ctx.input(|i| {
            [
                Key::Space,
                Key::Enter,
                Key::Delete,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Minus,
                Key::Plus,
                Key::Equals,
                Key::OpenBracket,
                Key::CloseBracket,
                Key::Backslash,
            ]
            .into_iter()
            .find(|key| i.key_pressed(*key))
        });
        match command {
            Some(Key::Space) => self.toggle_play(false),
            Some(Key::Enter) => self.play_selected(),
            Some(Key::Delete) => {
                if let Some(path) = self.selected.clone() {
                    self.remove(&path);
                }
            }
            Some(Key::ArrowLeft) => self
                .engine
                .send(Command::Seek(self.snapshot().position - 5.0)),
            Some(Key::ArrowRight) => self
                .engine
                .send(Command::Seek(self.snapshot().position + 5.0)),
            Some(Key::Minus) => self.speed(-0.05),
            Some(Key::Plus | Key::Equals) => self.speed(0.05),
            Some(Key::OpenBracket) => {
                let at = self.snapshot().position;
                self.set_loop_a(at);
            }
            Some(Key::CloseBracket) => {
                let at = self.snapshot().position;
                self.set_loop_b(at);
            }
            Some(Key::Backslash) => self.clear_loop(),
            _ => {}
        }
    }

    fn end_live_input(&mut self) {
        if self.live_input {
            self.engine.send(Command::EndLive);
            self.live_keys.fill(None);
            self.live_input = false;
        }
    }

    fn panic(&mut self) {
        self.end_live_input();
        self.engine.send(Command::Panic);
        self.seek_preview = None;
        self.toast("Stopped instantly and released every key.", ToastKind::Info);
    }

    fn clear_loop(&mut self) {
        self.loop_a = None;
        self.loop_b = None;
        self.engine.send(Command::Loop(None));
    }

    fn set_loop_a(&mut self, at: f64) {
        self.loop_a = Some(at.max(0.0));
        self.sync_loop();
    }

    fn set_loop_b(&mut self, at: f64) {
        self.loop_b = Some(at.max(0.0));
        self.sync_loop();
    }

    fn sync_loop(&mut self) {
        let region = self
            .loop_a
            .zip(self.loop_b)
            .map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        self.engine.send(Command::Loop(region));
    }

    fn play_live_keys(&mut self, snapshot: Snapshot) {
        let ctx = &self.ctx;
        if self.settings.output != Output::Voice
            || self.page != Page::Player
            || !self.settings.voice.live_keyboard
            || snapshot.playing()
            || !ctx.input(|input| input.focused)
            || ctx.memory(|memory| {
                memory.any_popup_open() || memory.has_focus(egui::Id::new("library-search"))
            })
            || ctx.output(|output| output.ime.is_some())
        {
            self.end_live_input();
            return;
        }
        self.live_input = true;
        for event in ctx.input(|input| input.events.clone()) {
            let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                modifiers,
            } = event
            else {
                continue;
            };
            let [character] = physical_key.unwrap_or(key).name().as_bytes() else {
                continue;
            };
            let base = character.to_ascii_lowercase();
            if !base.is_ascii_alphanumeric() {
                continue;
            }
            let held = &mut self.live_keys[base as usize];
            if !pressed {
                if let Some(pitch) = held.take() {
                    self.engine.send(Command::LiveKey { pitch, down: false });
                }
            } else if !repeat
                && held.is_none()
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.command
                && let Some(pitch) = keys::keyboard_pitch(base, modifiers.shift)
            {
                *held = Some(pitch);
                self.engine.send(Command::LiveKey { pitch, down: true });
            }
        }
    }

    fn sync_autostart(&mut self) {
        if self.settings.start_with_windows == self.autostart {
            return;
        }
        match win::set_autostart(self.settings.start_with_windows) {
            Ok(()) => self.autostart = self.settings.start_with_windows,
            Err(error) => {
                self.settings.start_with_windows = self.autostart;
                self.toast(
                    format!("Could not update Windows startup: {error}"),
                    ToastKind::Warn,
                );
            }
        }
    }

    fn save_later(&mut self, now: Instant) {
        let previous = window_placement(&self.settings);
        self.ctx.input(|input| {
            let viewport = input.viewport();
            if let Some(maximized) = viewport.maximized {
                self.settings.window_maximized = maximized;
            }
            if viewport.minimized == Some(false) && viewport.maximized == Some(false) {
                if let Some(rect) = viewport.inner_rect
                    && rect.width() >= 820.0
                    && rect.height() >= 600.0
                {
                    self.settings.window_width = Some(f64::from(rect.width()));
                    self.settings.window_height = Some(f64::from(rect.height()));
                }
                if let Some(rect) = viewport.outer_rect {
                    self.settings.window_left = Some(f64::from(rect.left()));
                    self.settings.window_top = Some(f64::from(rect.top()));
                }
            }
        });
        if previous != window_placement(&self.settings) {
            self.save_at = Some(now + SAVE_DELAY);
        }

        if self
            .save_worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            self.ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        if let Some(worker) = self.save_worker.take() {
            match worker.join() {
                Ok((saved, Ok(()))) => {
                    self.saved = saved;
                    if self.save_error.take().is_some() {
                        self.ctx.request_repaint();
                    }
                }
                Ok((_, Err(error))) => self.save_failed(now, &error.to_string()),
                Err(_) => self.save_failed(now, "The settings writer stopped."),
            }
        }

        if self.settings == self.saved {
            self.save_at = None;
            if self.save_error.is_some() {
                self.ctx.request_repaint();
            }
            self.save_error = None;
            return;
        }

        let save_at = *self.save_at.get_or_insert(now + SAVE_DELAY);
        if now < save_at {
            self.ctx.request_repaint_after(save_at - now);
            return;
        }

        self.save_at = None;
        let settings = self.settings.clone();
        let path = self.settings_path.clone();
        // Flushing the file can stall the window's event loop.
        match thread::Builder::new()
            .name("AztroMidi Settings".into())
            .spawn(move || {
                let result = settings.save(&path);
                (settings, result)
            }) {
            Ok(worker) => {
                self.save_worker = Some(worker);
                self.ctx.request_repaint_after(Duration::from_millis(40));
            }
            Err(error) => self.save_failed(now, &error.to_string()),
        }
    }

    fn save_failed(&mut self, now: Instant, error: &str) {
        self.save_error = Some(format!("Could not save settings: {error}"));
        let retry = Duration::from_secs(2);
        self.save_at = Some(now + retry);
        self.ctx.request_repaint();
        self.ctx.request_repaint_after(retry);
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        self.native_messages();
        let drops: Vec<_> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        self.enqueue_import(drops);
        self.shortcuts();
        self.update_import();
        self.sync_downloads(now);
        self.library.update_durations();
        self.poll_cable_test();
        if matches!(self.cable_test, Some(CableTest::Running(_))) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(at) = self.rebuild_at {
            if now >= at {
                self.rebuild(true);
            } else {
                // Re-arm every frame: egui forgets wakeups that were requested
                // earlier, and an unrelated repaint before `at` would cancel it.
                ctx.request_repaint_after(at - now);
            }
        }
        let snapshot = self.snapshot();
        if snapshot.finished > self.finished {
            self.finished = snapshot.finished;
            if self.settings.repeat {
                self.engine.send(Command::Seek(0.0));
                self.engine.send(Command::Play(0.0));
            } else if self.settings.auto_next {
                self.step(1, true);
            }
        }
        self.render(ctx, snapshot);
        self.play_live_keys(snapshot);
        if let Some(mini) = &self.mini
            && now >= self.mini_update_at
        {
            let playing = snapshot.playing();
            mini.update(
                mini::View {
                    title: self
                        .song
                        .as_ref()
                        .map_or_else(|| "No song loaded".into(), |song| song.title.clone()),
                    status: if snapshot.mic_live {
                        "Playing · Mic live"
                    } else {
                        snapshot.status()
                    },
                    output_problem: snapshot.waiting || snapshot.output_error.is_some(),
                    elapsed: format_time(snapshot.position),
                    duration: format_time(snapshot.length),
                    speed: format!("{:.2}x", self.settings.speed),
                    next: playback::upcoming(&self.events, snapshot.index, 8, self.settings.output),
                    progress: (snapshot.position / snapshot.length.max(0.1)).clamp(0.0, 1.0),
                    loop_region: self.loop_a.zip(self.loop_b).map(|(a, b)| {
                        let length = snapshot.length.max(0.1);
                        ((a.min(b) / length) as f32, (a.max(b) / length) as f32)
                    }),
                    playing,
                    snapped: self.settings.mini_snap_to_roblox,
                },
                &self.settings,
            );
            self.mini_update_at = now + MINI_INTERVAL;
        }
        if self.mini.is_some() {
            ctx.request_repaint_after(
                self.mini_update_at
                    .saturating_duration_since(Instant::now()),
            );
        }
        self.sync_autostart();
        self.save_later(now);
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(worker) = self.save_worker.take()
            && let Ok((saved, Ok(()))) = worker.join()
        {
            self.saved = saved;
        }
        if self.settings != self.saved {
            let _ = self.settings.save(&self.settings_path);
        }
    }
}

fn window_placement(
    settings: &Settings,
) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>, bool) {
    (
        settings.window_left,
        settings.window_top,
        settings.window_width,
        settings.window_height,
        settings.window_maximized,
    )
}

fn library_folder(settings: &Settings, fallback: &Path) -> PathBuf {
    let path = Path::new(&settings.library_folder);
    if path.is_dir() {
        path.to_path_buf()
    } else {
        fallback.to_path_buf()
    }
}

// Where the song finder looks for finished downloads.
fn downloads_folder(settings: &Settings) -> Option<PathBuf> {
    let custom = Path::new(&settings.finder_folder);
    if custom.is_dir() {
        Some(custom.to_path_buf())
    } else {
        win::downloads_folder()
    }
}

const MUSESCORE_SEARCH: &str = "https://musescore.com/sheetmusic?text=";
const NANOMIDI: &str = "https://nanomidi.net/musescore-downloader";

fn musescore_search(query: &str) -> String {
    let mut url = String::from(MUSESCORE_SEARCH);
    for byte in query.trim().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                url.push(byte as char);
            }
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

// nanoMIDI only answers for plain score links, so normalize what people paste.
// Shared links often come with a title or other text around the URL.
fn score_url(text: &str) -> Option<String> {
    const HOSTS: [&str; 4] = [
        "https://musescore.com/",
        "http://musescore.com/",
        "https://www.musescore.com/",
        "http://www.musescore.com/",
    ];
    let lower = text.to_ascii_lowercase();
    let mut found = None;
    for host in HOSTS {
        let mut from = 0;
        while let Some(offset) = lower[from..].find(host) {
            let start = from + offset;
            let boundary = text[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '.' && c != '-');
            if boundary {
                found = Some(start + host.len());
                break;
            }
            from = start + 1;
        }
        if found.is_some() {
            break;
        }
    }
    let tail = &text[found?..];
    let end = tail
        .char_indices()
        .find(|(_, c)| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}'
                )
        })
        .map_or(tail.len(), |(index, _)| index);
    let path = tail[..end].split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    // A score link always carries the numeric score id after /scores/.
    let index = segments.iter().position(|part| *part == "scores")?;
    let raw = *segments.get(index + 1)?;
    let id = raw.trim_end_matches(['.', ',', ';', ':', '!']);
    if id.is_empty() || !id.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    let mut kept: Vec<_> = segments[..=index].to_vec();
    kept.push(id);
    Some(format!("https://musescore.com/{}", kept.join("/")))
}

// Watchers must not feed HTML error pages to the importer.
fn midi_header(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 4];
    file.read_exact(&mut header).is_ok() && &header == b"MThd"
}

fn auto_transpose(song: &SongState, settings: &Settings) -> i32 {
    keys::best_transpose(
        song.midi
            .notes
            .iter()
            .filter(|note| schedule::included(note, &song.enabled, settings))
            .map(|note| note.pitch),
        settings.layout,
    )
}

// Windows paths are case-insensitive, so saved settings use one spelling.
fn tuning_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn event_density(events: &[Event]) -> Vec<f32> {
    const BINS: usize = 160;
    let mut density = vec![0.0; BINS];
    let length = events.last().map_or(0.0, |event| event.time);
    if length <= 0.0 {
        return density;
    }
    for event in events {
        if event.action == schedule::Action::Press {
            let bin = ((event.time / length) * (BINS - 1) as f64).round() as usize;
            density[bin.min(BINS - 1)] += 1.0;
        }
    }
    let peak = density.iter().copied().fold(0.0, f32::max).max(1.0);
    for value in &mut density {
        *value = (*value / peak).sqrt();
    }
    density
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_queries_are_escaped() {
        assert_eq!(
            musescore_search("  River Flows & You "),
            "https://musescore.com/sheetmusic?text=River%20Flows%20%26%20You"
        );
    }

    #[test]
    fn score_links_are_normalized() {
        assert_eq!(
            score_url(" https://musescore.com/user/123/scores/456789?share=1 ").as_deref(),
            Some("https://musescore.com/user/123/scores/456789")
        );
        assert_eq!(
            score_url("https://www.musescore.com/user/12/scores/34/").as_deref(),
            Some("https://musescore.com/user/12/scores/34")
        );
        assert_eq!(
            score_url("River Flows in You — https://musescore.com/user/1/scores/2?from=share).")
                .as_deref(),
            Some("https://musescore.com/user/1/scores/2")
        );
        assert_eq!(
            score_url("https://musescore.com/user/1/scores/2/download").as_deref(),
            Some("https://musescore.com/user/1/scores/2")
        );
        assert_eq!(
            score_url("https://musescore.com/sheetmusic?text=river"),
            None
        );
        assert_eq!(score_url("https://example.com/user/1/scores/2"), None);
        assert_eq!(score_url("https://notmusescore.com/user/1/scores/2"), None);
        assert_eq!(score_url("https://musescore.com/user/1/scores/abc"), None);
    }

    #[test]
    fn downloads_only_pick_up_settled_files() {
        let dir =
            std::env::temp_dir().join(format!("aztromidi-downloads-{}", settings::unique_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("Old.mid");
        std::fs::write(&old, b"MThd").unwrap();
        let mut downloads = Downloads::new(dir.clone());
        let now = Instant::now();
        // Whatever was there first is never imported.
        assert!(downloads.due(now).is_empty());
        assert!(downloads.due(now + Duration::from_secs(2)).is_empty());
        // A fresh download waits one poll before it counts.
        let fresh = dir.join("New.mid");
        std::fs::write(&fresh, b"MThd").unwrap();
        assert!(downloads.due(now + Duration::from_secs(4)).is_empty());
        assert_eq!(
            downloads.due(now + Duration::from_secs(6)),
            vec![fresh.clone()]
        );
        // It stays imported once only while the file is still there.
        assert!(downloads.due(now + Duration::from_secs(8)).is_empty());
        assert!(downloads.due(now + Duration::from_secs(10)).is_empty());
        // Error pages saved with a .mid name are not MIDI files.
        let junk = dir.join("Error.mid");
        std::fs::write(&junk, b"<!DOCTYPE html>").unwrap();
        assert!(downloads.due(now + Duration::from_secs(12)).is_empty());
        assert!(downloads.due(now + Duration::from_secs(14)).is_empty());
        // Downloading the same name again later does count as new.
        std::fs::remove_file(&fresh).unwrap();
        assert!(downloads.due(now + Duration::from_secs(16)).is_empty());
        std::fs::write(&fresh, b"MThd").unwrap();
        assert!(downloads.due(now + Duration::from_secs(18)).is_empty());
        assert_eq!(
            downloads.due(now + Duration::from_secs(20)),
            vec![fresh.clone()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
