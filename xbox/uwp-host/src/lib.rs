//! Starts a game as a UWP app, for the unofficial Xbox port. Written for the port from the public
//! WinRT documentation (`Windows.ApplicationModel.Core`, `Windows.Storage`).
//!
//! CoreApplication gives a UWP app one view: a CoreWindow owned by a thread the system starts,
//! with the executable's stack reserve. The game runs entirely on that thread, inside
//! `IFrameworkView::Run`, so winit's UWP backend can drive the window from there.
//!
//! A UWP app has no console and may write only to its own folders, so the host also:
//! - sends standard output and standard error to `output.txt` in LocalState, where Device
//!   Portal's file explorer can fetch it;
//! - points the variables that name data folders (`APPDATA`, `HOME`, `HORIZON_HOME`, ...) into
//!   LocalState, so nothing tries to write where the app may not;
//! - sizes the game's thread pools to the processors the console gives it
//!   (`HORIZON_WORKER_THREADS`): an Xbox game sees 8 but gets 6;
//! - sets the variables named in `environment.txt` in LocalState, if the player put one there
//!   (one `NAME=value` a line), such as `HORIZON_TERRAIN_LATER=0`;
//! - turns on safe graphics (`HORIZON_SAFE_RENDERER=1` and the like) while the marker an early
//!   graphics device loss left in LocalState is there (`sunset-safe-graphics.txt`);
//! - logs the app's memory use as it changes, and keeps the output of a run that stopped while it
//!   was running (a crash, or the system ending a game over its memory) as `output-crashed.txt`.

#![cfg(target_vendor = "uwp")]

use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::ApplicationModel::Activation::{ApplicationExecutionState, IActivatedEventArgs};
use windows::ApplicationModel::Core::{
    CoreApplication, CoreApplicationView, IFrameworkView, IFrameworkView_Impl,
    IFrameworkViewSource, IFrameworkViewSource_Impl,
};
use windows::ApplicationModel::SuspendingEventArgs;
use windows::Foundation::{EventHandler, TypedEventHandler};
use windows::Storage::ApplicationData;
use windows::System::{AppMemoryUsageLevel, AppMemoryUsageLimitChangingEventArgs, MemoryManager};
use windows::UI::Core::{CoreProcessEventsOption, CoreWindow};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
use windows::Win32::System::SystemInformation::{
    GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows_core::{HSTRING, IInspectable, Ref, Result, implement};

/// The exit code when the app can't start at all (EX_SOFTWARE).
const CANNOT_START: i32 = 70;

/// The file at the top of a prepared game data folder.
const MANIFEST: &str = "horizon-resources.json";

/// The file in LocalState whose `NAME=value` lines the host sets before the game starts.
const ENVIRONMENT_FILE: &str = "environment.txt";

/// The marker an early graphics device loss leaves in LocalState (the port's
/// `sunset_launcher::safe_graphics::FILE`): `state=wanted|on|failed`, then `reason=`, `stage=`,
/// `frames=`, `build=` lines.
const SAFE_GRAPHICS_FILE: &str = "sunset-safe-graphics.txt";
/// The note written when even safe graphics couldn't draw (`safe_graphics::FAILED_FILE`).
const GRAPHICS_FAILED_FILE: &str = "sunset-graphics-failed.txt";
/// What safe graphics switches on, before `environment.txt`, which can change any of them:
/// the renderer's safe set (no GPU timer, Fifo, capped limits, HDR off), no GPU culling, the
/// terrain pipelines built before the first frame, and no early frame.
const SAFE_GRAPHICS_SWITCHES: [(&str, &str); 4] = [
    ("HORIZON_SAFE_RENDERER", "1"),
    ("HORIZON_GPU_CULL", "0"),
    ("HORIZON_TERRAIN_LATER", "0"),
    ("HORIZON_EARLY_FRAME", "0"),
];

/// The file in LocalState that says how far this run got: [`RUNNING`] while it runs, then how it
/// ended. A run that stops while it still says [`RUNNING`] crashed or was ended by the system,
/// and the next start keeps its output as [`CRASHED_OUTPUT`]. Its path is also in
/// `SUNSET_RUN_STATE`, for the launcher's own restart.
const RUN_STATE: &str = "run-state.txt";
const RUNNING: &str = "running";
/// The game panicked: its message is in the output, which is kept like a crash's.
const PANICKED: &str = "panicked";
/// The app asked the system to start it again (the launcher's PLAY, or quitting the game).
const RESTARTING: &str = "restarting";
/// The system is suspending the app, and the game is saving for it. A run that stops here is
/// kept like a crash's.
const SUSPENDING: &str = "suspending";
/// The system suspended the app (the console's Home, another app, or on the way to a restart),
/// once the game's save was done: written by the port's winit backend. A suspended app may be
/// ended without another word, which is no crash.
const SUSPENDED: &str = "suspended";
/// The game returned and the app ended by itself.
const ENDED: &str = "ended";

/// The last run's output, kept when it stopped while it was running.
const CRASHED_OUTPUT: &str = "output-crashed.txt";

/// The output of the last run that restarted the app itself.
const RESTARTED_OUTPUT: &str = "output-before-restart.txt";

/// The signed-in account's session for one game run, in LocalState: written by the launcher's
/// PLAY (`sunset_launcher::account::SESSION_FILE`, the same name) just before the restart.
const SESSION_FILE: &str = "session.json";

/// Left in LocalState by the launcher's START FRESH TEST: the next start moves the game files to
/// `LocalState\set-aside\resources-<n>` before anything opens them. The running app can't move
/// them itself, as Windows refuses to rename a folder holding open files.
const FRESH_START: &str = "fresh-start.txt";

/// The logical processors an Xbox gives a Game: six CPU sets in the phase 0 test, of the eight
/// it shows; the other two are the system's.
const XBOX_GAME_PROCESSORS: usize = 6;

/// The app's folders. Everything it keeps is under LocalState, the one folder a UWP app may write
/// that also survives updates, and that Device Portal's file explorer shows.
#[derive(Clone, Debug)]
pub struct Folders {
    pub local_state: PathBuf,
    /// The package's temporary folder; the system may empty it between runs.
    pub temporary: Option<PathBuf>,
    /// The instance the launcher asked to start (`LocalState\launch.txt`, taken away as it is
    /// read): this run is the game. None: this run is Sunset's launcher.
    pub launched: Option<String>,
}

impl Folders {
    /// The folders, and what this run is: `LocalState\launch.txt`, written by the launcher's PLAY
    /// before it restarts the app, is read and removed, so the next start is the launcher again.
    fn new(local_state: PathBuf) -> Self {
        let launch = local_state.join("launch.txt");
        let launched = std::fs::read_to_string(&launch).ok().map(|text| text.trim().to_owned());
        if launched.is_some() {
            let _ = std::fs::remove_file(&launch);
        } else {
            // A launcher run: a session file a game run never read (a refused restart) holds a
            // live token, so it goes.
            let _ = std::fs::remove_file(local_state.join(SESSION_FILE));
        }
        Self { local_state, temporary: temporary_folder(), launched }
    }

    /// The signed-in account's session that the launcher's PLAY wrote for this game run, if any:
    /// the game reads it once and deletes it (`--session-file`).
    fn session(&self) -> Option<PathBuf> {
        let path = self.local_state.join(SESSION_FILE);
        (self.launched.is_some() && path.is_file()).then_some(path)
    }

    /// Saves, `options.txt`, mods and packs (the game's `--game-dir`). The launcher runs in
    /// `LocalState\launcher`, which holds no mods. The game runs in the instance it was launched
    /// for: Main is `LocalState\game`, the others `LocalState\instances\<name>`.
    pub fn game(&self) -> PathBuf {
        let main = self.local_state.join("game");
        match self.launched.as_deref() {
            None => self.local_state.join("launcher"),
            Some(name) => match instance_folder(&self.local_state, name) {
                Some(dir) if dir.is_dir() => dir,
                _ => main,
            },
        }
    }

    /// The launcher's folder starts with Main's `options.txt` (controls, screen, sound, the
    /// accessibility questions already answered), else with the questions marked answered, so
    /// it doesn't open on the game's first-start screens.
    fn give_launcher_options(&self) {
        if self.launched.is_some() {
            return;
        }
        let options = self.game().join("options.txt");
        if options.exists() {
            return;
        }
        let main = self.local_state.join("game").join("options.txt");
        if std::fs::copy(&main, &options).is_err() {
            let _ = std::fs::write(&options, "onboardAccessibility:false\n");
        }
    }

    /// Logs and crash reports (`--home`, `HORIZON_HOME`).
    pub fn home(&self) -> PathBuf {
        self.local_state.join("home")
    }

    /// The prepared game data, made on a PC and copied here (`--resources`):
    /// `LocalState\resources`, or else the one other LocalState folder that holds the manifest,
    /// such as the `26.3` folder Device Portal's file explorer makes of an uploaded `26.3.zip`.
    /// Nothing is moved or renamed.
    pub fn resources(&self) -> PathBuf {
        let named = self.local_state.join("resources");
        if named.join(MANIFEST).is_file() {
            return named;
        }
        let found: Vec<PathBuf> = std::fs::read_dir(&self.local_state)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join(MANIFEST).is_file())
            .collect();
        match found.as_slice() {
            [only] => only.clone(),
            _ => named,
        }
    }

    /// This run's standard output and standard error.
    pub fn output(&self) -> PathBuf {
        self.local_state.join("output.txt")
    }

    /// See [`RUN_STATE`].
    fn run_state(&self) -> PathBuf {
        self.local_state.join(RUN_STATE)
    }

    /// The arguments to start the game with: a UWP app's own command line holds only the
    /// system's `-ServerName:` switch.
    pub fn game_arguments(&self) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = vec![
            "--game-dir".into(),
            self.game().into_os_string(),
            "--home".into(),
            self.home().into_os_string(),
            "--resources".into(),
            self.resources().into_os_string(),
        ];
        if let Some(session) = self.session() {
            arguments.extend(["--session-file".into(), session.into_os_string()]);
        }
        arguments
    }
}

type Game = Box<dyn FnOnce(&Folders) + Send>;

/// Runs `game` as this UWP app's one view, on the CoreWindow's thread, then ends the process.
/// Call it first in `main`, before any other thread starts.
pub fn run(game: impl FnOnce(&Folders) + Send + 'static) -> ! {
    // SAFETY: first call on the process's only thread; the host makes this thread an MTA one
    // before CoreApplication starts the view's own thread.
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

    let folders = match local_state() {
        Ok(local_state) => Folders::new(local_state),
        // Without LocalState there is nowhere to write even the reason.
        Err(_) => std::process::exit(CANNOT_START),
    };
    let fresh_start = set_aside_for_fresh_start(&folders);
    for folder in [folders.game(), folders.home(), folders.resources()] {
        let _ = std::fs::create_dir_all(folder);
    }
    folders.give_launcher_options();
    let last_run = keep_stopped_output(&folders);
    capture_output(&folders);
    let _ = START.set(Instant::now());
    let _ = RUN_STATE_PATH.set(folders.run_state());
    mark_run(RUNNING);
    let resources = folders.resources();
    report_crashes();
    // SAFETY: no other thread exists yet, so nothing reads the environment while it changes.
    unsafe { redirect_data_folders(&folders) };

    println!(
        "Sunset, an unofficial Xbox port of Horizon (personal build, not made or supported by \
         Horizon's developers, Mojang or Microsoft). Host {}, build {}.",
        env!("CARGO_PKG_VERSION"),
        option_env!("XBOX_BUILD_ID").unwrap_or("local"),
    );
    println!("LocalState: {}", folders.local_state.display());
    match &folders.launched {
        Some(name) => println!("Game: instance {name} ({})", folders.game().display()),
        None => println!("Sunset launcher ({})", folders.game().display()),
    }
    if let Some(last_run) = last_run {
        println!("{last_run}");
    }
    report_folder_paths(&folders.local_state);
    match &fresh_start {
        Some(Ok(kept)) => println!("Start fresh: moved the game files to {kept}."),
        Some(Err(why)) => {
            println!("Start fresh: {why}");
            // SAFETY: still no other thread. For the launcher, which shows it.
            unsafe { std::env::set_var("SUNSET_FRESH_START_FAILED", why) };
        }
        None => {}
    }
    // SAFETY: still no other thread.
    unsafe { apply_safe_graphics(&folders) };
    // SAFETY: still no other thread.
    unsafe { set_environment_from_file(&folders) };
    if !resources.join(MANIFEST).is_file() {
        println!(
            "Game files: none found ({MANIFEST} is not in LocalState\\resources, nor in exactly \
             one other LocalState folder)."
        );
    } else if !resources.ends_with("resources") {
        println!("Game files: using {} (it holds {MANIFEST}).", resources.display());
    }
    let source: IFrameworkViewSource =
        ViewSource { game: Mutex::new(Some(Box::new(game))), folders }.into();
    if let Err(error) = CoreApplication::Run(&source) {
        eprintln!("CoreApplication::Run failed: {error}");
        let _ = std::io::stderr().flush();
        std::process::exit(CANNOT_START);
    }
    let _ = std::io::stdout().flush();
    std::process::exit(0)
}

/// Does what START FRESH TEST asked for at the last run (see [`FRESH_START`]), once: the request
/// is removed first, so a move that fails isn't tried at every start. Gives where the files went,
/// or why they weren't moved; `None` when nothing was asked.
fn set_aside_for_fresh_start(folders: &Folders) -> Option<std::result::Result<String, String>> {
    let request = folders.local_state.join(FRESH_START);
    if !request.is_file() {
        return None;
    }
    if let Err(error) = std::fs::remove_file(&request) {
        return Some(Err(format!("couldn't remove {FRESH_START}: {error}")));
    }
    let files = folders.resources();
    if !files.join(MANIFEST).is_file() {
        return Some(Err("there were no game files to move.".into()));
    }
    let kept = folders.local_state.join("set-aside");
    if let Err(error) = std::fs::create_dir_all(&kept) {
        return Some(Err(format!("couldn't make LocalState\\set-aside: {error}")));
    }
    let Some(target) =
        (1..10_000).map(|n| kept.join(format!("resources-{n}"))).find(|path| !path.exists())
    else {
        return Some(Err("LocalState\\set-aside is full.".into()));
    };
    Some(match std::fs::rename(&files, &target) {
        Ok(()) => Ok(format!(
            "LocalState\\set-aside\\{}",
            target.file_name().unwrap_or_default().to_string_lossy()
        )),
        Err(error) => Err(format!("couldn't move the game files: {error}")),
    })
}

/// When the host started, for the memory lines' clock.
static START: OnceLock<Instant> = OnceLock::new();

/// [`RUN_STATE`]'s path, once the host knows LocalState.
static RUN_STATE_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Writes how far this run got into [`RUN_STATE`].
fn mark_run(state: &str) {
    if let Some(path) = RUN_STATE_PATH.get() {
        let _ = std::fs::write(path, state);
    }
}

/// Says how the last run ended, from what it left in [`RUN_STATE`], and keeps its output as
/// [`CRASHED_OUTPUT`] when it stopped while it was running. Called before this run's output
/// replaces the last one's. None the first time (no run of this host has left one).
fn keep_stopped_output(folders: &Folders) -> Option<String> {
    let state = std::fs::read_to_string(folders.run_state()).ok()?;
    let ended = match state.trim() {
        RUNNING | PANICKED | SUSPENDING => {
            let kept = folders.local_state.join(CRASHED_OUTPUT);
            let how = match state.trim() {
                PANICKED => "the game panicked",
                SUSPENDING => "while the game saved for the system's suspend",
                _ => "a crash, or the system ended it, as it does a game over its memory",
            };
            return Some(match std::fs::copy(folders.output(), &kept) {
                Ok(_) => format!(
                    "The last run stopped while it was running ({how}): its output is kept as \
                     {CRASHED_OUTPUT}."
                ),
                Err(error) => format!(
                    "The last run stopped while it was running ({how}); its output was not kept \
                     ({error})."
                ),
            });
        }
        // Kept so a run that restarts on purpose (PLAY, START FRESH TEST, the first start's
        // end) can still be read: output.txt now starts over.
        RESTARTING => {
            match std::fs::copy(folders.output(), folders.local_state.join(RESTARTED_OUTPUT)) {
                Ok(_) => "it restarted the app (its output is kept as output-before-restart.txt)",
                Err(_) => "it restarted the app",
            }
        }
        SUSPENDED => "it was suspended (Home, another app, or a restart) and not resumed",
        ENDED => "it ended by itself",
        other => return Some(format!("The last run left an unknown state: {other:?}.")),
    };
    Some(format!("The last run ended cleanly: {ended}."))
}

/// Marks a running run [`SUSPENDING`] when the system starts to suspend it (the port's winit
/// backend marks it [`SUSPENDED`] once the game's save is done), and [`RUNNING`] again when it
/// resumes, so a suspended app the system ends is not taken for a crash, but a crash in the save
/// is. A run already restarting keeps that. This handler is registered before winit's, so it runs
/// first.
fn watch_suspension() {
    let suspending = EventHandler::<SuspendingEventArgs>::new(|_, _| {
        let state = RUN_STATE_PATH.get().and_then(|path| std::fs::read_to_string(path).ok());
        if state.as_deref().map(str::trim) == Some(RUNNING) {
            mark_run(SUSPENDING);
        }
        eprintln!("Suspending.");
        Ok(())
    });
    let resuming = EventHandler::<IInspectable>::new(|_, _| {
        mark_run(RUNNING);
        eprintln!("Resumed.");
        Ok(())
    });
    if let Err(error) = CoreApplication::Suspending(&suspending) {
        eprintln!("Suspension: not watched ({error})");
    }
    if let Err(error) = CoreApplication::Resuming(&resuming) {
        eprintln!("Resuming: not watched ({error})");
    }
}

/// Logs which ways of asking for an open folder's path the system answers, for LocalState. The
/// console refused the DOS path (`GetFinalPathNameByHandleW`) that std's `canonicalize` and
/// cap-std ask for, so mods' checked files failed with "Access is denied" in build 50; the
/// port's copy of winx then rebuilds the path from the folder's name on its volume.
fn report_folder_paths(local_state: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FileNameInfo, GETFINALPATHNAMEBYHANDLE_FLAGS,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    };

    // Access 0 and backup semantics, as std's canonicalize opens a folder.
    let folder = match std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(local_state)
    {
        Ok(folder) => folder,
        Err(error) => {
            println!("Folder paths: LocalState not opened ({error}).");
            return;
        }
    };
    let handle = HANDLE(folder.as_raw_handle());
    // VOLUME_NAME_DOS, the same as FILE_NAME_OPENED, GUID, NT and NONE.
    let kinds = [("DOS", 0), ("DOS as opened", 8), ("GUID", 1), ("NT", 2), ("on its volume", 4)];
    let mut buffer = vec![0u16; 1024];
    let mut answers: Vec<String> = kinds
        .iter()
        .map(|&(kind, flags)| {
            // SAFETY: an open handle, and a buffer whose length the call is given.
            let len = unsafe {
                GetFinalPathNameByHandleW(
                    handle,
                    &mut buffer,
                    GETFINALPATHNAMEBYHANDLE_FLAGS(flags),
                )
            };
            match len as usize {
                0 => format!("{kind} refused ({})", std::io::Error::last_os_error()),
                len if len > buffer.len() => format!("{kind} too long ({len})"),
                len => format!("{kind} {}", String::from_utf16_lossy(&buffer[..len])),
            }
        })
        .collect();
    // FILE_NAME_INFO: the name's length in bytes, then the name.
    let mut info = vec![0u32; 1 + 1024];
    // SAFETY: an open handle, and a buffer whose size in bytes the call is given.
    let named = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileNameInfo,
            info.as_mut_ptr().cast(),
            (info.len() * 4) as u32,
        )
    };
    answers.push(match named {
        Ok(()) => {
            let len = (info[0] as usize / 2).min((info.len() - 1) * 2);
            // SAFETY: the name follows the length, in the same buffer, as UTF-16.
            let name =
                unsafe { std::slice::from_raw_parts(info.as_ptr().add(1).cast::<u16>(), len) };
            format!("file name info {}", String::from_utf16_lossy(name))
        }
        Err(error) => format!("file name info refused ({error})"),
    });
    println!("Folder paths for LocalState: {}.", answers.join("; "));
}

/// Logs the app's memory use as it changes. Every 2 seconds it looks, and it prints a line when
/// the use moved by 64 MiB or more since the last line, when the system's level for it changes,
/// or a minute after the last line. The system ends a game over its limit without a message, so
/// these lines show a run that used too much (Big Nukes' report on build 50).
fn watch_memory() {
    let _ = std::thread::Builder::new().name("memory-watch".into()).spawn(|| {
        // SAFETY: joins this thread to the process's multithreaded apartment, as the host's.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let mib = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
        let mut last: Option<(u64, AppMemoryUsageLevel, Instant)> = None;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let Ok(used) = MemoryManager::AppMemoryUsage() else { return };
            let level = MemoryManager::AppMemoryUsageLevel().unwrap_or(AppMemoryUsageLevel(-1));
            let due = last.is_none_or(|(printed, printed_level, at)| {
                printed.abs_diff(used) >= 64 << 20
                    || printed_level != level
                    || at.elapsed() >= Duration::from_secs(60)
            });
            if !due {
                continue;
            }
            let limit = MemoryManager::AppMemoryUsageLimit().map_or(f64::NAN, mib);
            let peak = MemoryManager::GetAppMemoryReport()
                .and_then(|report| report.PeakPrivateCommitUsage())
                .map_or_else(|_| "unread".to_string(), |peak| format!("{:.0} MiB", mib(peak)));
            let level_name = match level {
                AppMemoryUsageLevel::Low => "low",
                AppMemoryUsageLevel::Medium => "medium",
                AppMemoryUsageLevel::High => "high",
                AppMemoryUsageLevel::OverLimit => "over the limit",
                _ => "unread",
            };
            let elapsed = START.get().map_or(Duration::ZERO, Instant::elapsed).as_secs();
            eprintln!(
                "Memory at {}:{:02}: {:.0} MiB used of {limit:.0} MiB ({level_name}); most so \
                 far {peak}",
                elapsed / 60,
                elapsed % 60,
                mib(used),
            );
            last = Some((used, level, Instant::now()));
        }
    });
}

/// Logs the cores and memory the system gave the app, and sizes Horizon's thread pools to the
/// cores. Called once the window is up: the phase 0 test found a Game's own cores from there,
/// and a check before `CoreApplication::Run` found none on a Game (console test 1 of build 2).
fn report_resources() {
    let visible = std::thread::available_parallelism().map_or(0, |n| n.get());
    let sets = cpu_sets();
    if let Some(sets) = &sets {
        println!(
            "CPU sets (id: flags; 2 set aside, 4 for this process, 8 real time): {}",
            sets.flags
        );
        watch_cpu_sets(sets.flags.clone());
    }
    // No game build has found a set marked as this process's; phase 0's spike, which drew at
    // once, found 258 to 263 marked so. Build 16 found those six marked 0xa (set aside, real
    // time, not this process's) and the system's two unmarked, and its first terrain shaders
    // built at about half speed until its window turned visible, so the console may hand a Game
    // its six only then. On an Xbox, size the pools to the sets set aside, which the game has
    // for most of its run; elsewhere they belong to another process. If an Xbox marks none, it
    // gives a Game six.
    let xbox = on_xbox();
    let (allotted, why) = match &sets {
        Some(sets) if sets.mine > 0 => (Some(sets.mine), "marked as this game's"),
        Some(sets) if xbox && sets.others > 0 => (Some(sets.others), "set aside for the game"),
        Some(sets) if !xbox && sets.others > 0 && sets.others < sets.total => {
            (Some(sets.total - sets.others), "not held by another process")
        }
        _ if xbox => (Some(XBOX_GAME_PROCESSORS.min(visible.max(1))), "what an Xbox gives a game"),
        _ => (None, "none marked"),
    };
    if let Some(count) = allotted
        && std::env::var_os("HORIZON_WORKER_THREADS").is_none()
    {
        // SAFETY: the game, the only Rust code that reads the environment, hasn't started; the
        // system's own threads use Windows' environment calls, which lock the block themselves.
        unsafe { std::env::set_var("HORIZON_WORKER_THREADS", count.to_string()) };
    }
    println!(
        "Processors: {visible} visible, {} for the game's thread pools ({why}).",
        allotted.map_or_else(|| "all".to_string(), |count| count.to_string()),
    );
    // A Game gets about 5 GiB and cores of its own; an App gets about 1 GiB and shares the
    // system's cores. Dev Home's "App type" setting decides which.
    let memory_limit = windows::System::MemoryManager::AppMemoryUsageLimit().unwrap_or(0);
    println!("Memory limit: {:.2} GiB.", memory_limit as f64 / (1u64 << 30) as f64);
    if memory_limit > 0 && memory_limit < 3 << 30 {
        println!(
            "This looks like it runs as an App, not a Game (less memory, no cores of its own). In \
             Dev Home, highlight it, press View, then View details, and set App type to Game."
        );
    }
}

/// Logs the CPU sets' flags each time they change in the game's first minute, to find out when
/// the console hands a Game its cores (see `report_resources`).
fn watch_cpu_sets(mut last: String) {
    let start = std::time::Instant::now();
    let _ = std::thread::Builder::new().name("cpu-set-watch".into()).spawn(move || {
        while start.elapsed() < std::time::Duration::from_secs(60) {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let Some(sets) = cpu_sets() else { return };
            if sets.flags != last {
                println!(
                    "CPU sets {:.1} s after the window was activated: {}",
                    start.elapsed().as_secs_f32(),
                    sets.flags
                );
                last = sets.flags;
            }
        }
    });
}

/// Whether this is an Xbox (the device family `Windows.Xbox`).
fn on_xbox() -> bool {
    windows::System::Profile::AnalyticsInfo::VersionInfo()
        .and_then(|info| info.DeviceFamily())
        .is_ok_and(|family| family == "Windows.Xbox")
}

/// The system's CPU sets, by what it marks them.
struct CpuSets {
    total: usize,
    /// Marked as allocated to this process.
    mine: usize,
    /// Marked as allocated, but not to this process: another process's, or on an Xbox the
    /// game's.
    others: usize,
    /// Every set's id and flags, for the log.
    flags: String,
}

fn cpu_sets() -> Option<CpuSets> {
    /// `SYSTEM_CPU_SET_INFORMATION_ALLOCATED`.
    const ALLOCATED: u8 = 2;
    /// `SYSTEM_CPU_SET_INFORMATION_ALLOCATED_TO_TARGET_PROCESS`.
    const TO_THIS_PROCESS: u8 = 4;
    // SAFETY: a pseudo-handle for this process; it needs no closing.
    let process = unsafe { GetCurrentProcess() };
    let mut length = 0u32;
    // SAFETY: a size query, with no buffer.
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &mut length, Some(process), None) };
    if length == 0 {
        return None;
    }
    // u64s, so each entry (a multiple of 8 bytes) is aligned for its fields.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    // SAFETY: the buffer holds `length` bytes, as the size query asked.
    let filled = unsafe {
        GetSystemCpuSetInformation(
            Some(buffer.as_mut_ptr().cast::<SYSTEM_CPU_SET_INFORMATION>()),
            length,
            &mut length,
            Some(process),
            None,
        )
    };
    if !filled.as_bool() {
        return None;
    }
    let base = buffer.as_ptr().cast::<u8>();
    let mut sets = CpuSets { total: 0, mine: 0, others: 0, flags: String::new() };
    let mut offset = 0usize;
    while offset + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= length as usize {
        // SAFETY: an entry the call wrote, inside the buffer (checked above), 8-byte aligned.
        let entry = unsafe { &*base.add(offset).cast::<SYSTEM_CPU_SET_INFORMATION>() };
        if entry.Size == 0 {
            break;
        }
        // SAFETY: the only kind of entry is a CPU set; its id and flags are plain numbers.
        let (id, flags) =
            unsafe { (entry.Anonymous.CpuSet.Id, entry.Anonymous.CpuSet.Anonymous1.AllFlags) };
        sets.total += 1;
        if flags & TO_THIS_PROCESS != 0 {
            sets.mine += 1;
        } else if flags & ALLOCATED != 0 {
            sets.others += 1;
        }
        if !sets.flags.is_empty() {
            sets.flags.push_str(", ");
        }
        sets.flags.push_str(&format!("{id}: {flags:#x}"));
        offset += entry.Size as usize;
    }
    (sets.total > 0).then_some(sets)
}

fn local_state() -> Result<PathBuf> {
    let path = ApplicationData::Current()?.LocalFolder()?.Path()?;
    Ok(PathBuf::from(path.to_os_string()))
}

fn temporary_folder() -> Option<PathBuf> {
    let path = ApplicationData::Current().ok()?.TemporaryFolder().ok()?.Path().ok()?;
    Some(PathBuf::from(path.to_os_string()))
}

/// Prints why the game stopped when a native fault ends it, which leaves no panic message (on
/// UWP, Rust does not report a stack overflow either): the code, the address, the exe's base
/// (the offset between them is looked up in `horizon_client.pdb`) and the thread. Looked up at
/// run time, as the import audit's list does not show the console has it.
fn report_crashes() {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleW, GetProcAddress,
    };
    use windows::core::{s, w};

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        inner: *const Record,
        address: usize,
        count: u32,
        information: [usize; 15],
    }
    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *const std::ffi::c_void,
    }
    type Filter = unsafe extern "system" fn(*const Pointers) -> i32;

    unsafe extern "system" fn filter(pointers: *const Pointers) -> i32 {
        // SAFETY: the system passes a valid record for the exception being raised.
        let record = unsafe { &*(*pointers).record };
        // The module holding the address: build 6's crash was in a system DLL, where an offset
        // from the exe meant nothing. GetModuleHandleExW is looked up like the filter itself.
        let mut module = HMODULE::default();
        // SAFETY: kernel32 is loaded; GetModuleHandleExW with FROM_ADDRESS (4) and
        // UNCHANGED_REFCOUNT (2) reads the address only to find its module.
        let found = unsafe { GetModuleHandleW(w!("kernel32.dll")) }
            .ok()
            .and_then(|kernel32| unsafe { GetProcAddress(kernel32, s!("GetModuleHandleExW")) })
            .is_some_and(|f| {
                let f: unsafe extern "system" fn(u32, usize, *mut HMODULE) -> i32 =
                    unsafe { std::mem::transmute(f) };
                unsafe { f(4 | 2, record.address, &mut module) != 0 }
            });
        let mut name = [0u16; 260];
        // SAFETY: `module` is a loaded module; the buffer's length is passed with it.
        let len = if found { unsafe { GetModuleFileNameW(Some(module), &mut name) } } else { 0 };
        let name = String::from_utf16_lossy(&name[..len as usize]);
        let thread = std::thread::current();
        eprintln!(
            "The game crashed: exception {:#010x} at {:#x} ({} + {:#x}) on thread {:?}.",
            record.code,
            record.address,
            if name.is_empty() { "unknown module" } else { &name },
            record.address.wrapping_sub(module.0 as usize),
            thread.name().unwrap_or("unnamed"),
        );
        if record.code == 0xC000_0005 && record.count >= 2 {
            let kind = ["reading", "writing"].get(record.information[0]).unwrap_or(&"running");
            eprintln!("  Access violation {kind} {:#x}.", record.information[1]);
        }
        0 // EXCEPTION_CONTINUE_SEARCH: the system ends the process as before.
    }

    // SAFETY: kernel32 is loaded in every process; the name is a valid C string.
    let set = unsafe { GetModuleHandleW(w!("kernel32.dll")) }.ok().and_then(|kernel32| unsafe {
        GetProcAddress(kernel32, s!("SetUnhandledExceptionFilter"))
    });
    match set {
        Some(set) => {
            // SAFETY: SetUnhandledExceptionFilter takes a filter and returns the previous one.
            let set: unsafe extern "system" fn(Option<Filter>) -> Option<Filter> =
                unsafe { std::mem::transmute(set) };
            unsafe { set(Some(filter)) };
        }
        None => eprintln!("No crash reports: SetUnhandledExceptionFilter not found."),
    }
}

/// Sends standard output and standard error to `output.txt`, keeping the last run's as
/// `output-previous.txt`. Rust's standard streams look the handle up on every write.
fn capture_output(folders: &Folders) {
    let path = folders.output();
    let _ = std::fs::rename(&path, folders.local_state.join("output-previous.txt"));
    let Ok(file) = File::create(&path) else {
        return;
    };
    let handle = HANDLE(file.as_raw_handle());
    // SAFETY: `handle` is an open file, kept open for the rest of the process (forgotten below).
    unsafe {
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
        let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
    }
    std::mem::forget(file);
}

/// Points the variables that name data folders into LocalState. The user's own profile folders
/// exist on the console but a UWP app may not write there.
///
/// # Safety
///
/// No other thread may read or write the environment meanwhile.
unsafe fn redirect_data_folders(folders: &Folders) {
    let local = &folders.local_state;
    // The launcher page in place of the title menu, or Horizon's own title in the game.
    let launcher = if folders.launched.is_some() { "0" } else { "1" };
    // SAFETY: the caller guarantees no other thread uses the environment now.
    unsafe {
        std::env::set_var("SUNSET_LAUNCHER", launcher);
        // For the port's copy of winx, which rebuilds a refused folder path under LocalState.
        std::env::set_var("SUNSET_LOCAL_STATE", local);
        // For the launcher's own restart, which marks it like the host's.
        std::env::set_var("SUNSET_RUN_STATE", folders.run_state());
    }
    let mut set = vec![
        ("HORIZON_HOME", folders.home()),
        ("HOME", local.clone()),
        ("USERPROFILE", local.clone()),
        ("APPDATA", local.join("AppData").join("Roaming")),
        ("LOCALAPPDATA", local.join("AppData").join("Local")),
    ];
    if let Some(temporary) = &folders.temporary {
        set.push(("TEMP", temporary.clone()));
        set.push(("TMP", temporary.clone()));
    }
    for (name, path) in set {
        let _ = std::fs::create_dir_all(&path);
        // SAFETY: the caller guarantees no other thread uses the environment now.
        unsafe { std::env::set_var(name, path) };
    }
}

/// Sets the variables `environment.txt` in LocalState names, and says which: a way to change
/// what only the environment reaches (`HORIZON_TERRAIN_LATER=0` builds the loading screen's
/// terrain pipelines before its first frame again) without a new build. One `NAME=value` a line; blank lines and lines starting with `#` are skipped.
///
/// # Safety
///
/// No other thread may read or write the environment meanwhile.
unsafe fn set_environment_from_file(folders: &Folders) {
    let Ok(text) = std::fs::read_to_string(folders.local_state.join(ENVIRONMENT_FILE)) else {
        return;
    };
    for (name, value) in environment_lines(&text) {
        println!("{ENVIRONMENT_FILE}: {name}={value}");
        // SAFETY: the caller guarantees no other thread uses the environment now.
        unsafe { std::env::set_var(name, value) };
    }
}

/// Turns safe graphics on for this run while the marker in LocalState asks for it, and turns a
/// `wanted` marker into `on`: it stays on until cleared. `SUNSET_SAFE_GRAPHICS=0` in
/// `environment.txt` clears it instead (the marker is removed, nothing set);
/// `SUNSET_SAFE_GRAPHICS=1` there turns it on without a marker. Sets `SUNSET_SAFE_GRAPHICS` to
/// `1`, or `failed` after a run that failed with it, for the game.
///
/// # Safety
///
/// No other thread may read or write the environment meanwhile.
unsafe fn apply_safe_graphics(folders: &Folders) {
    let marker = folders.local_state.join(SAFE_GRAPHICS_FILE);
    let asked =
        std::fs::read_to_string(folders.local_state.join(ENVIRONMENT_FILE)).ok().and_then(|text| {
            environment_lines(&text)
                .filter(|(name, _)| *name == "SUNSET_SAFE_GRAPHICS")
                .last()
                .map(|(_, value)| value != "0")
        });
    if asked == Some(false) {
        let _ = std::fs::remove_file(folders.local_state.join(GRAPHICS_FAILED_FILE));
        if std::fs::remove_file(&marker).is_ok() {
            println!(
                "Sunset safe graphics: cleared ({ENVIRONMENT_FILE} has SUNSET_SAFE_GRAPHICS=0)"
            );
        }
        return;
    }
    let text = std::fs::read_to_string(&marker).unwrap_or_default();
    let (state, reason) = safe_graphics_marker(&text);
    let value = match state {
        Some("wanted") => {
            let on = text.replacen("state=wanted", "state=on", 1);
            if let Err(e) = std::fs::write(&marker, on) {
                println!("Sunset safe graphics: {SAFE_GRAPHICS_FILE} not updated: {e}");
            }
            "1"
        }
        Some("on") => "1",
        Some("failed") => "failed",
        _ if asked == Some(true) => "1",
        _ => return,
    };
    match state {
        Some(_) => println!(
            "Sunset safe graphics: on (the last start lost the graphics device: {})",
            if reason.is_empty() { "no reason given" } else { reason }
        ),
        None => println!("Sunset safe graphics: on ({ENVIRONMENT_FILE} asks for it)"),
    }
    // SAFETY: the caller guarantees no other thread uses the environment now.
    unsafe {
        std::env::set_var("SUNSET_SAFE_GRAPHICS", value);
        for (name, value) in SAFE_GRAPHICS_SWITCHES {
            std::env::set_var(name, value);
        }
    }
}

/// The `state=` (`wanted`, `on` or `failed`; anything else is `None`) and `reason=` of a safe
/// graphics marker.
fn safe_graphics_marker(text: &str) -> (Option<&str>, &str) {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then_some(v.trim())
        })
    };
    let state = value("state").filter(|state| matches!(*state, "wanted" | "on" | "failed"));
    (state, value("reason").unwrap_or(""))
}

/// The `NAME=value` pairs of an `environment.txt`, trimmed; a line without `=`, or with no
/// name, is left out.
/// Quitting the game restarts the app, which then starts as the launcher (`launch.txt` is gone).
/// The request completes only if it fails: on success the system suspends and ends this run.
/// Meanwhile the window's events go on being handled, so the suspension can arrive.
fn back_to_launcher() {
    println!("The game ended: restarting into the launcher.");
    let _ = std::io::stdout().flush();
    mark_run(RESTARTING);
    let operation = match CoreApplication::RequestRestartAsync(&HSTRING::new()) {
        Ok(operation) => operation,
        Err(error) => {
            eprintln!("No restart into the launcher: {error}");
            return;
        }
    };
    let dispatcher = CoreWindow::GetForCurrentThread().and_then(|w| w.Dispatcher()).ok();
    let start = std::time::Instant::now();
    // Status 0 is AsyncStatus::Started: no answer yet.
    while operation.Status().is_ok_and(|s| s.0 == 0)
        && start.elapsed() < std::time::Duration::from_secs(10)
    {
        if let Some(dispatcher) = &dispatcher {
            let _ = dispatcher.ProcessEvents(CoreProcessEventsOption::ProcessAllIfPresent);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    match operation.GetResults() {
        Ok(reason) => eprintln!("No restart into the launcher: reason {}", reason.0),
        Err(error) => eprintln!("No restart into the launcher: {error}"),
    }
}

/// The folder of instance `name`, if `name` can name one (the launcher's rule: letters, digits,
/// spaces, `-` and `_`, at most 32, no space at either end, not "Main", which is `game`).
fn instance_folder(local_state: &std::path::Path, name: &str) -> Option<PathBuf> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.trim() == name
        && name != "Main"
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    ok.then(|| local_state.join("instances").join(name))
}

fn environment_lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .filter(|(name, value)| !name.is_empty() && !name.contains('\0') && !value.contains('\0'))
}

/// Logs how the system started the app and how the last run ended (`PreviousExecutionState`):
/// `Terminated` means the system ended a suspended run, as an Xbox does when it needs the
/// memory. The event comes once the window's messages are handled, in the game's loop.
fn report_activation(view: Option<&CoreApplicationView>) {
    let Some(view) = view else { return };
    let handler = TypedEventHandler::<CoreApplicationView, IActivatedEventArgs>::new(|_, args| {
        if let Some(args) = args.as_ref() {
            let kind = args.Kind().map(|kind| kind.0);
            let previous = args.PreviousExecutionState().map(|state| match state {
                ApplicationExecutionState::NotRunning => "not running",
                ApplicationExecutionState::Running => "running",
                ApplicationExecutionState::Suspended => "suspended",
                ApplicationExecutionState::Terminated => "terminated by the system",
                ApplicationExecutionState::ClosedByUser => "closed by the user",
                _ => "unknown",
            });
            eprintln!(
                "Activated: kind {} (0 is a launch); the last run was {}",
                kind.map_or_else(|e| format!("unread ({e})"), |kind| kind.to_string()),
                previous.unwrap_or("unread")
            );
        }
        Ok(())
    });
    if let Err(error) = view.Activated(&handler) {
        eprintln!("Activated: not watched ({error})");
    }
}

/// Logs the app's memory use and limit, now and whenever the system is about to change the limit
/// (an Xbox may lower a suspended game's; a process over its new limit is ended).
fn report_memory_limit() {
    let mib = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
    match (MemoryManager::AppMemoryUsage(), MemoryManager::AppMemoryUsageLimit()) {
        (Ok(usage), Ok(limit)) => {
            eprintln!("App memory: {:.0} MiB used of {:.0} MiB", mib(usage), mib(limit))
        }
        (usage, limit) => eprintln!("App memory: unread ({usage:?}, {limit:?})"),
    }
    let handler = EventHandler::<AppMemoryUsageLimitChangingEventArgs>::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            let used = MemoryManager::AppMemoryUsage().map(mib).unwrap_or(f64::NAN);
            eprintln!(
                "App memory limit changing: {:.0} MiB to {:.0} MiB; {used:.0} MiB used",
                args.OldLimit().map(mib).unwrap_or(f64::NAN),
                args.NewLimit().map(mib).unwrap_or(f64::NAN)
            );
        }
        Ok(())
    });
    if let Err(error) = MemoryManager::AppMemoryUsageLimitChanging(&handler) {
        eprintln!("App memory limit: not watched ({error})");
    }
}

#[implement(IFrameworkViewSource)]
struct ViewSource {
    game: Mutex<Option<Game>>,
    folders: Folders,
}

impl IFrameworkViewSource_Impl for ViewSource_Impl {
    fn CreateView(&self) -> Result<IFrameworkView> {
        let game = self.game.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        Ok(View { game: Mutex::new(game), folders: self.folders.clone() }.into())
    }
}

#[implement(IFrameworkView)]
struct View {
    game: Mutex<Option<Game>>,
    folders: Folders,
}

impl IFrameworkView_Impl for View_Impl {
    fn Initialize(&self, view: Ref<CoreApplicationView>) -> Result<()> {
        report_activation(view.as_ref());
        report_memory_limit();
        watch_suspension();
        watch_memory();
        Ok(())
    }

    fn SetWindow(&self, _window: Ref<CoreWindow>) -> Result<()> {
        Ok(())
    }

    fn Load(&self, _entry_point: &HSTRING) -> Result<()> {
        Ok(())
    }

    /// Runs the game on this, the CoreWindow's thread. Returning ends the app.
    fn Run(&self) -> Result<()> {
        // Take down the splash screen now; the game shows its own loading screen soon after.
        if let Ok(window) = CoreWindow::GetForCurrentThread() {
            let _ = window.Activate();
        }
        report_resources();
        let game = self.game.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(game) = game {
            let folders = self.folders.clone();
            let launched = folders.launched.is_some();
            // A panic must not unwind into the system's code that called Run.
            if std::panic::catch_unwind(AssertUnwindSafe(move || game(&folders))).is_err() {
                eprintln!("The game stopped with a panic; its message is above.");
                mark_run(PANICKED);
            } else {
                if launched {
                    back_to_launcher();
                }
                // Here when there was no restart to ask for, or the system refused it.
                mark_run(ENDED);
            }
        }
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        Ok(())
    }

    fn Uninitialize(&self) -> Result<()> {
        Ok(())
    }
}
