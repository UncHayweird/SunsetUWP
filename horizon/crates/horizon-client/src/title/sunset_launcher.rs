//! Sunset's launcher (unofficial Xbox port, docs/xbox/UPSTREAM-CHANGES.md in the port repository).
//! The app starts as the launcher, in a folder of its own with no mods (`LocalState\launcher`, set
//! by the port's host), and this page takes the title menu's place; Minecraft's menus aren't
//! reachable from it. PLAY checks the selected instance's mods (`sunset_launcher::check`: Horizon's
//! loader quits at start-up when the switched-on mods can't load), downloads the original jars the
//! mods need that the game's jar folder lacks (`sunset_launcher::jars`: Horizon won't start with a
//! built-in mod's missing), then restarts the app into that instance
//! (`sunset_launcher::instances::launch`), where the game builds the mods' content and opens at
//! Horizon's own title screen. Quitting the game comes back here.
//!
//! - Tabs: PLAY, INSTANCES (separate game folders, each with its own mods, worlds and packs),
//!   MODS (the selected instance's mods: kind, whether it can run, a switch), BROWSE (Horizon's mod
//!   registry, fetched and checked on the console by `sunset_launcher::registry`, installed into
//!   the selected instance as the game's own browser installs), QUIT.
//! - The PLAY tab's account card signs in with a Microsoft account (`sunset_launcher::account`):
//!   the player types a code at microsoft.com/link on a phone or PC while Sunset stays in front.
//!   Signed in, PLAY hands the game run its session (`LocalState\session.json`, renewed first when
//!   it is close to expiring); signed out, the game plays offline as before.
//! - The look is the approved design (voxel synthwave), drawn with fills on a 1280x720 frame
//!   scaled to the screen.
use super::*;
use crate::mod_browser::Listing;
use crate::mod_registry;
use crate::widgets::{self, Kind as WidgetKind};
use ::sunset_launcher::account::{self, Account, Endpoints, Event as AccountEvent};
use ::sunset_launcher::instances::{self, Instance};
use ::sunset_launcher::jars::Missed;
use ::sunset_launcher::packs::Folder;
use ::sunset_launcher::{Kind, ModCheck, Status};
use horizon_mod_package::index::Index;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const NIGHT: u32 = rgba(0x0a, 0x02, 0x16, 255);
const GRID: u32 = rgba(0x3b, 0x14, 0x77, 255);
const NEON: u32 = rgba(0xe0, 0x6b, 0xff, 255);
const CYAN: u32 = rgba(0x4f, 0xd8, 0xff, 255);
const SUN: u32 = rgba(0xff, 0xe4, 0x5c, 255);
const DUSK: u32 = rgba(0xff, 0x3d, 0x6e, 255);
const TEXT: u32 = rgba(0xf5, 0xe9, 0xff, 255);
const MUTED: u32 = rgba(0xcd, 0xb8, 0xe6, 255);
const PANEL: u32 = rgba(0x14, 0x03, 0x1f, 255);
/// The tabs' big panels: solid, so the sun doesn't show through the text.
const SHEET: u32 = rgba(0x0a, 0x02, 0x16, 255);
const GOOD: u32 = rgba(0x7d, 0xff, 0xa8, 255);

/// Mod rows a page of the Mods tab shows.
const ROWS: usize = 5;

/// PLAY's note while a sign-in is open; it goes when the sign-in ends.
const FINISH_SIGN_IN: &str = "Finish or cancel the sign-in first.";

/// Whether the launcher replaces the title menu: on the console, unless `SUNSET_LAUNCHER=0`.
pub(super) fn enabled() -> bool {
    match std::env::var("SUNSET_LAUNCHER").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => cfg!(target_vendor = "uwp"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Home,
    Instances,
    Mods,
    Browse,
}

/// What a press on the page hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Home,
    Instances,
    Mods,
    Browse,
    Quit,
    Play,
    /// The card's button when the mods would stop the game: the Mods tab.
    FixMods,
    Toggle(usize),
    PrevPage,
    NextPage,
    NewInstance,
    /// Make this instance the one PLAY, MODS and BROWSE are for.
    Select(usize),
    /// Delete this instance: the first press asks, the second deletes.
    Delete(usize),
    /// Download and install this registry mod, and switch it on.
    Install(usize),
    /// Fetch the registry again.
    Reload,
    /// A sub-tab of MODS and BROWSE.
    Section(Section),
    /// REMOVE on an installed pack: the first press asks.
    RemovePack(usize),
    /// The account card: sign in with a code typed on another device.
    SignIn,
    /// Stop the sign-in.
    CancelSignIn,
    /// Forget the account: the first press asks.
    SignOut,
    /// The prepare probe (build 56): ownership, Mojang's files, Java in the app's process.
    PrepareTest,
    /// START FRESH TEST (build 64): the first press asks, the second moves the game files aside
    /// and restarts into the first start.
    FreshStart,
    /// INSTALL on a native mod in BROWSE: the QR code that asks for a build with it built in.
    RequestBuild(usize),
    /// CLOSE on that QR code.
    CloseRequest,
    /// INSTALL on the question before a code mod's first install.
    ConfirmInstall,
    /// BACK on that question: nothing is installed.
    CancelInstall,
    /// YES to a new instance with a newly built-in mod on.
    AcceptOffer,
    /// NO to it: the mod stays off in every instance until switched on in MODS.
    DeclineOffer,
}

/// The sub-tabs of MODS and BROWSE.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    Mods,
    /// BROWSE only: the registry's native mods, which a Sunset build has to have built in.
    Native,
    ResourcePacks,
    ShaderPacks,
    Modpacks,
}

impl Section {
    /// BROWSE's sub-tabs.
    const BROWSE: [Section; 5] = [
        Section::Mods,
        Section::Native,
        Section::ResourcePacks,
        Section::ShaderPacks,
        Section::Modpacks,
    ];
    /// MODS's sub-tabs: what an instance holds.
    const INSTALLED: [Section; 3] = [Section::Mods, Section::ResourcePacks, Section::ShaderPacks];

    fn label(self) -> &'static str {
        match self {
            Section::Mods => "MODS",
            Section::Native => "NATIVE",
            Section::ResourcePacks => "RESOURCE PACKS",
            Section::ShaderPacks => "SHADER PACKS",
            Section::Modpacks => "MODPACKS",
        }
    }

    fn folder(self) -> Option<Folder> {
        match self {
            Section::ResourcePacks => Some(Folder::Resource),
            Section::ShaderPacks => Some(Folder::Shader),
            Section::Mods | Section::Native | Section::Modpacks => None,
        }
    }
}

/// PLAY's download of the original jars the mods need, before the game starts.
struct Fetching {
    /// The instance PLAY starts once they are saved.
    instance: String,
    progress: Arc<::sunset_launcher::jars::Progress>,
    /// How many jars it downloads.
    count: usize,
    done: Receiver<Result<Vec<Missed>, Box<Missed>>>,
}

/// What the Browse tab knows of the mod registry.
#[derive(Default)]
struct Browse {
    index: Option<Arc<Index>>,
    /// What the section offers, most downloaded first.
    listings: Vec<Listing>,
    /// Beside `listings`: whether each is a native mod, and whether that is built in.
    native: Vec<bool>,
    built_in: Vec<bool>,
    /// Beside `listings`: whether the copy installed in the instance is a code (wasm) mod.
    code: Vec<bool>,
    /// The ids of the native mods built into this build.
    built: Vec<String>,
    /// What the worker is doing, or why it failed.
    status: Option<(String, bool)>,
    loading: Option<Receiver<Result<Loaded, String>>>,
    /// The name of what is being installed.
    installing: Option<(String, Receiver<Installed>)>,
    /// A code mod downloaded and checked, waiting for the player's yes before it is installed.
    confirm: Option<Pending>,
    page: usize,
}

/// A checked download of a code mod, held until the player answers the question.
struct Pending {
    name: String,
    checked: mod_registry::Checked,
    index: Arc<Index>,
}

impl Browse {
    /// The section's entries from the index, each with what `dir` holds of it.
    fn relist(&mut self, section: Section, dir: &Path) {
        self.native.clear();
        self.built_in.clear();
        self.code.clear();
        let Some(index) = &self.index else {
            self.listings.clear();
            return;
        };
        self.listings = match section {
            Section::Mods => {
                let out = mod_registry::listings(index, dir);
                // Only what is installed: the registry doesn't say which mods have code.
                self.code = out
                    .iter()
                    .map(|l| l.installed.is_some() && mod_registry::installed_code(dir, &l.id))
                    .collect();
                out
            }
            // INSTALL asks for a build with the mod built in.
            Section::Native => {
                let mut out = Vec::new();
                for (listing, built_in) in mod_registry::native_listings(index, &self.built) {
                    out.push(listing);
                    self.native.push(true);
                    self.built_in.push(built_in);
                }
                out
            }
            Section::Modpacks => Vec::new(),
            Section::ResourcePacks | Section::ShaderPacks => {
                let mut out: Vec<Listing> = index
                    .projects
                    .iter()
                    .filter(|p| Folder::of(&p.kind) == section.folder())
                    .filter_map(|p| {
                        let v = ::sunset_launcher::packs::installable(index, p)?;
                        let there =
                            ::sunset_launcher::packs::target(dir, p, v).is_some_and(|t| t.exists());
                        Some(Listing {
                            id: p.id.clone(),
                            name: p.name.clone(),
                            summary: p.summary.clone(),
                            authors: p.authors.clone(),
                            version: v.version.clone(),
                            downloads: p.downloads,
                            installed: there.then(|| v.version.clone()),
                            ..Listing::default()
                        })
                    })
                    .collect();
                out.sort_by(|a, b| b.downloads.cmp(&a.downloads).then(a.name.cmp(&b.name)));
                out
            }
        };
        self.native.resize(self.listings.len(), false);
        self.built_in.resize(self.listings.len(), false);
        self.code.resize(self.listings.len(), false);
        let pages = self.listings.len().div_ceil(ROWS).max(1);
        self.page = self.page.min(pages - 1);
    }
}

/// The sign-in running on a worker (`account::sign_in`).
struct Signing {
    /// The code to type, where, and until when (Unix seconds).
    code: Option<(String, String, u64)>,
    step: &'static str,
    cancel: Arc<AtomicBool>,
    events: Receiver<AccountEvent>,
}

/// The prepare probe running on a worker (`sunset_launcher::probe::run`).
struct ProbeRun {
    /// The step it is on, for the card.
    step: Arc<std::sync::Mutex<String>>,
    progress: Arc<::sunset_launcher::mojang::Progress>,
    done: Receiver<Result<String, String>>,
}

/// PLAY's session for the game run, prepared on a worker (`account::prepare_play`).
struct Preparing {
    /// The instance PLAY starts once it is written.
    instance: String,
    done: Receiver<Result<Option<Account>, String>>,
}

/// INSTALL's QR code for a native mod: the issue form, filled in, that asks for a build with it.
struct Request {
    id: String,
    name: String,
    /// The QR code's side and squares (`sunset_launcher::qr_modules`).
    qr: Option<(usize, Vec<bool>)>,
}

/// The pre-filled issue form that asks for a Sunset build with native mod `id` built in.
fn request_url(id: &str) -> String {
    format!(
        "https://github.com/UncHayweird/SunsetUWP/issues/new?template=mod-install.yml&title=Install%20{id}&mod={id}"
    )
}

/// Installs the registry mod `checked` holds into the instance `game` and switches it on. The
/// install goes by the index as it is now (`install_current_with`), and is served only the
/// checked bytes, so what is installed is what was checked (and, for a code mod, what the player
/// said yes to). Code mods are allowed: the caller asked first where it had to.
fn finish_install(
    name: &str,
    game: &Path,
    index: Arc<Index>,
    checked: &mod_registry::Checked,
) -> (Result<String, String>, Option<Arc<Index>>) {
    let bytes = checked.bytes.clone();
    let url = checked.url.clone();
    let serve = move |at: &str, max: u64| -> Result<Vec<u8>, String> {
        if at != url || bytes.len() as u64 > max {
            return Err("the registry changed since the download: press INSTALL again".into());
        }
        Ok(bytes.to_vec())
    };
    let (done, index) = mod_registry::install_current_with(index, game, &checked.id, &serve, true);
    let done = done.and_then(|d| {
        ::sunset_launcher::set_on(game, &d.id, true)
            .map_err(|e| format!("installed, but the mod settings file couldn't be saved: {e}"))?;
        let how = if d.verified {
            "signature checked"
        } else {
            "checksum checked, unsigned"
        };
        Ok(if d.code {
            format!(
                "Installed {name} {} ({how}). It is a code mod. It is switched on and loads at \
                 PLAY.",
                d.version
            )
        } else {
            format!(
                "Installed {name} {} ({how}) and switched on: it loads at PLAY.",
                d.version
            )
        })
    });
    (done, index)
}

/// A newly built-in native mod, offered a new instance on PLAY.
struct Offer {
    id: String,
    name: String,
    /// It edits the game, so it is on in every instance.
    edits_game: bool,
}

struct Loaded {
    index: Arc<Index>,
    /// Why the fetch failed, when the list shown is the copy from before.
    offline: Option<String>,
}

struct Installed {
    /// The line for the player.
    done: Result<String, String>,
    index: Option<Arc<Index>>,
    /// A code mod checked and not installed: the player is asked first.
    confirm: Option<Pending>,
}

pub(super) struct Launcher {
    tab: Cell<Tab>,
    checks: RefCell<Vec<ModCheck>>,
    /// Why the game would refuse the switched-on mods at its next start.
    blocker: RefCell<Option<String>>,
    page: Cell<usize>,
    /// A line for the player after a failed restart or switch.
    note: RefCell<Option<String>>,
    /// Where each control was drawn last frame, for presses.
    hits: RefCell<Vec<(Hit, [f32; 4])>>,
    /// LocalState, which holds every instance.
    state: PathBuf,
    instances: RefCell<Vec<Instance>>,
    /// The instance whose DELETE was pressed once.
    confirm_delete: Cell<Option<usize>>,
    browse: RefCell<Browse>,
    /// The sub-tab of MODS and BROWSE.
    section: Cell<Section>,
    /// The installed pack whose REMOVE was pressed once.
    confirm_remove: RefCell<Option<String>>,
    /// The jar download PLAY is waiting for.
    jars: RefCell<Option<Fetching>>,
    /// The signed-in account; none plays offline.
    account: RefCell<Option<Account>>,
    signing: RefCell<Option<Signing>>,
    /// The account card's line: why the last sign-in failed, or that it isn't kept.
    account_note: RefCell<Option<String>>,
    /// SIGN OUT was pressed once.
    confirm_sign_out: Cell<bool>,
    /// START FRESH TEST was pressed once.
    confirm_fresh: Cell<bool>,
    /// PLAY's session being written, then the restart.
    preparing: RefCell<Option<Preparing>>,
    /// The prepare probe, while it runs.
    probe: RefCell<Option<ProbeRun>>,
    /// How the prepare probe ended.
    probe_note: RefCell<Option<String>>,
    /// This build has Java and the probe (never a release).
    probe_available: bool,
    /// BROWSE's QR code for a native mod, while it shows.
    request: RefCell<Option<Request>>,
    /// The newly built-in mod PLAY offers a new instance for.
    offer: RefCell<Option<Offer>>,
}

impl Launcher {
    /// The launcher for the game folder that holds `saves`, when it is enabled.
    pub(super) fn if_enabled(saves: &Path) -> Option<Self> {
        if !enabled() {
            return None;
        }
        let launcher_dir = saves.parent().unwrap_or(saves).to_owned();
        let state = instances::state_dir(&launcher_dir);
        log::info!("Sunset launcher: instances in {}", state.display());
        let launcher = Self {
            tab: Cell::new(Tab::Home),
            checks: RefCell::default(),
            blocker: RefCell::default(),
            page: Cell::new(0),
            note: RefCell::default(),
            hits: RefCell::default(),
            state,
            instances: RefCell::default(),
            confirm_delete: Cell::new(None),
            browse: RefCell::default(),
            section: Cell::new(Section::Mods),
            confirm_remove: RefCell::default(),
            jars: RefCell::default(),
            account: RefCell::default(),
            signing: RefCell::default(),
            account_note: RefCell::default(),
            confirm_sign_out: Cell::new(false),
            confirm_fresh: Cell::new(false),
            preparing: RefCell::default(),
            probe: RefCell::default(),
            // The host's move of the game files, if START FRESH TEST's failed.
            probe_note: RefCell::new(
                std::env::var("SUNSET_FRESH_START_FAILED")
                    .ok()
                    .map(|why| format!("Start fresh: {why}")),
            ),
            probe_available: ::sunset_launcher::probe::available(),
            request: RefCell::default(),
            offer: RefCell::default(),
        };
        let account = account::signed_in(&launcher.state);
        log::info!(
            "Sunset launcher: {}",
            if account.is_some() {
                "signed in"
            } else {
                "not signed in: the game plays offline"
            }
        );
        *launcher.account.borrow_mut() = account;
        launcher.refresh();
        launcher.next_offer(true);
        Some(launcher)
    }

    /// Read the instances, then the selected one's mod folders and `horizon-mods.txt`, again.
    pub(super) fn refresh(&self) {
        *self.instances.borrow_mut() = instances::list(&self.state);
        let dir = self.dir();
        let checks = ::sunset_launcher::check(&dir);
        let blocker = ::sunset_launcher::play_blocker(&checks, &dir);
        // Logged when they change, not at each tab.
        let same = *self.checks.borrow() == checks && *self.blocker.borrow() == blocker;
        for c in checks.iter().filter(|_| !same) {
            log::info!(
                "Sunset launcher: {} ({}, {}): {}",
                c.id,
                c.kind.label(),
                if c.on { "on" } else { "off" },
                match &c.status {
                    Status::Ready => "can run",
                    Status::Blocked(why) => why,
                    Status::BuiltIn => "built in",
                }
            );
        }
        if let Some(why) = blocker.as_ref().filter(|_| !same) {
            log::warn!("Sunset launcher: the mods would stop the game: {why}");
        }
        let pages = checks.len().div_ceil(ROWS).max(1);
        self.page.set(self.page.get().min(pages - 1));
        if let Ok(mut browse) = self.browse.try_borrow_mut() {
            browse.built = built_ids(&checks, false);
        }
        *self.checks.borrow_mut() = checks;
        *self.blocker.borrow_mut() = blocker;
    }

    /// The selected instance's name.
    fn instance_name(&self) -> String {
        self.instances
            .borrow()
            .iter()
            .find(|i| i.selected)
            .map_or_else(|| instances::MAIN.to_owned(), |i| i.name.clone())
    }

    /// The selected instance's folder: what MODS shows, BROWSE installs into and PLAY starts.
    fn dir(&self) -> PathBuf {
        instances::dir_of(&self.state, &self.instance_name())
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .borrow()
            .iter()
            .find(|(_, r)| inside((x, y), *r))
            .map(|(hit, _)| *hit)
    }

    /// B or Escape: from another tab back to PLAY. False when there was nowhere to go.
    pub(super) fn back(&self) -> bool {
        if self.request.borrow_mut().take().is_some() {
            return true;
        }
        if self.tab.get() == Tab::Browse && self.browse.borrow().confirm.is_some() {
            self.cancel_install();
            return true;
        }
        // B hides the offer until the next start; it stays unanswered.
        if self.tab.get() == Tab::Home && self.offer.borrow_mut().take().is_some() {
            return true;
        }
        if self.confirm_delete.take().is_some() || self.confirm_remove.borrow_mut().take().is_some()
        {
            return true;
        }
        if self.confirm_sign_out.take() || self.confirm_fresh.take() {
            return true;
        }
        // B cancels a sign-in only where its card shows; elsewhere it goes back to that card.
        if self.tab.get() == Tab::Home && self.signing.borrow().is_some() {
            self.cancel_sign_in();
            return true;
        }
        if self.tab.get() != Tab::Home {
            self.open_tab(Tab::Home);
            return true;
        }
        false
    }

    pub(super) fn open_tab(&self, tab: Tab) {
        self.tab.set(tab);
        self.request.borrow_mut().take();
        self.drop_confirm();
        // MODS has no NATIVE or MODPACKS sub-tab.
        if tab == Tab::Mods && matches!(self.section.get(), Section::Native | Section::Modpacks) {
            self.section.set(Section::Mods);
        }
        *self.note.borrow_mut() = None;
        self.confirm_delete.set(None);
        self.confirm_sign_out.set(false);
        self.confirm_fresh.set(false);
        self.page.set(0);
        self.refresh();
        if tab == Tab::Browse {
            let fetched = self.browse.borrow().index.is_some();
            if !fetched {
                self.reload();
            }
        }
    }

    /// Fetches the signed registry list and the index it pins, on a worker, then lists what
    /// this game can install.
    pub(super) fn reload(&self) {
        let mut browse = self.browse.borrow_mut();
        if browse.loading.is_some() || browse.installing.is_some() {
            return;
        }
        browse.status = Some(("Checking the mod registry…".to_owned(), false));
        let (send, receive) = channel();
        browse.loading = Some(receive);
        let (dist, game) = (self.state.join("registry"), self.dir());
        worker("sunset-registry", move || {
            let synced = ::sunset_launcher::registry::sync(&dist, &game);
            if let Err(why) = &synced {
                log::warn!("Sunset launcher: registry: {why}");
            }
            let offline = synced.err();
            let loaded = match mod_registry::load_index(&game, None) {
                Ok(index) => Ok(Loaded {
                    index: Arc::new(index),
                    offline,
                }),
                Err(e) => Err(offline.unwrap_or(e)),
            };
            let _ = send.send(loaded);
        });
    }

    /// The sub-tab MODS and BROWSE show.
    pub(super) fn section(&self, section: Section) {
        self.section.set(section);
        self.page.set(0);
        self.confirm_remove.borrow_mut().take();
        self.request.borrow_mut().take();
        self.drop_confirm();
        let mut browse = self.browse.borrow_mut();
        browse.page = 0;
        browse.relist(section, &self.dir());
    }

    /// Installs entry `i` of the list on a worker. A mod is downloaded and checked as the game's
    /// own browser checks it (the author's signature, the SHA-256, the package; native mods are
    /// refused). A code mod's first install waits for the player's yes (`confirm_install`), with
    /// the checked file held, so the question can say whether it is signed; anything else is
    /// installed and switched on at once. A pack is installed as the launcher installs it, into
    /// the instance's pack folder.
    pub(super) fn install(&self, i: usize) {
        let section = self.section.get();
        if section == Section::Native {
            return;
        }
        let mut browse = self.browse.borrow_mut();
        let (Some(index), Some(listing)) = (browse.index.clone(), browse.listings.get(i).cloned())
        else {
            return;
        };
        if browse.loading.is_some()
            || browse.installing.is_some()
            || browse.confirm.is_some()
            || self.fetching()
        {
            return;
        }
        if listing.installed.as_deref() == Some(listing.version.as_str()) {
            return;
        }
        log::info!(
            "Sunset launcher: installing {} {}",
            listing.id,
            listing.version
        );
        browse.status = Some((format!("Downloading {}…", listing.name), false));
        let (send, receive) = channel();
        browse.installing = Some((listing.name.clone(), receive));
        let game = self.dir();
        worker("sunset-install", move || {
            let get = &::sunset_launcher::registry::get;
            if section != Section::Mods {
                let done = ::sunset_launcher::packs::install(&index, &game, &listing.id, get).map(
                    |version| {
                        format!(
                            "Installed {} {version}: pick it in the game's options after PLAY.",
                            listing.name
                        )
                    },
                );
                let _ = send.send(Installed {
                    done,
                    index: Some(index),
                    confirm: None,
                });
                return;
            }
            let was_code = mod_registry::installed_code(&game, &listing.id);
            let checked = match mod_registry::check_download(&index, &game, &listing.id, get) {
                Ok(checked) => checked,
                Err(e) => {
                    let _ = send.send(Installed {
                        done: Err(e),
                        index: Some(index),
                        confirm: None,
                    });
                    return;
                }
            };
            // Asked before a first install, and again when an update brings code that wasn't
            // there or isn't signed: either can be new code.
            let ask =
                checked.code && (listing.installed.is_none() || !was_code || !checked.verified);
            if ask {
                let pending = Pending {
                    name: listing.name.clone(),
                    checked,
                    index: index.clone(),
                };
                let done = Ok(String::new());
                let _ = send.send(Installed {
                    done,
                    index: Some(index),
                    confirm: Some(pending),
                });
                return;
            }
            let (done, index) = finish_install(&listing.name, &game, index, &checked);
            let _ = send.send(Installed {
                done,
                index,
                confirm: None,
            });
        });
    }

    /// INSTALL on the code mod question: installs the file that was checked, and switches it on.
    pub(super) fn confirm_install(&self) {
        let mut browse = self.browse.borrow_mut();
        if browse.installing.is_some() || browse.loading.is_some() {
            return;
        }
        let Some(pending) = browse.confirm.take() else {
            return;
        };
        log::info!(
            "Sunset launcher: installing code mod {} (asked)",
            pending.checked.id
        );
        browse.status = Some((format!("Installing {}…", pending.name), false));
        let (send, receive) = channel();
        browse.installing = Some((pending.name.clone(), receive));
        let game = self.dir();
        worker("sunset-install", move || {
            let (done, index) =
                finish_install(&pending.name, &game, pending.index, &pending.checked);
            let _ = send.send(Installed {
                done,
                index,
                confirm: None,
            });
        });
    }

    /// BACK on the code mod question: nothing is installed.
    pub(super) fn cancel_install(&self) {
        let mut browse = self.browse.borrow_mut();
        if let Some(pending) = browse.confirm.take() {
            browse.status = Some((format!("{} was not installed.", pending.name), false));
        }
    }

    /// The code mod question goes, unanswered: nothing is installed.
    fn drop_confirm(&self) {
        if let Ok(mut browse) = self.browse.try_borrow_mut() {
            browse.confirm = None;
        }
    }

    /// Takes what the workers finished.
    fn poll(&self) {
        self.poll_jars();
        self.poll_session();
        self.poll_sign_in();
        self.poll_probe();
        let dir = self.dir();
        let section = self.section.get();
        // The code mod question shows only on BROWSE > MODS, where it was asked.
        let asking_here = self.tab.get() == Tab::Browse && section == Section::Mods;
        let mut browse = self.browse.borrow_mut();
        if let Some(receive) = &browse.loading {
            match receive.try_recv() {
                Ok(Ok(loaded)) => {
                    log::info!(
                        "Sunset launcher: registry: {} projects",
                        loaded.index.projects.len()
                    );
                    browse.status = loaded.offline.map(|why| {
                        (
                            format!("Offline: showing the list from before ({why})"),
                            true,
                        )
                    });
                    browse.index = Some(loaded.index);
                    browse.loading = None;
                    browse.relist(section, &dir);
                }
                Ok(Err(why)) => {
                    browse.status = Some((format!("Couldn't reach the registry: {why}"), true));
                    browse.loading = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    browse.status = Some(("The registry check stopped.".to_owned(), true));
                    browse.loading = None;
                }
            }
        }
        let mut installed = false;
        if let Some((name, receive)) = &browse.installing {
            match receive.try_recv() {
                Ok(got) if got.confirm.is_some() => {
                    if asking_here {
                        log::info!("Sunset launcher: {name} is a code mod: asking first");
                        browse.status = None;
                        browse.confirm = got.confirm;
                    } else {
                        // The player left BROWSE > MODS while it downloaded: don't ask there.
                        log::info!("Sunset launcher: {name} is a code mod, not asked: page left");
                        browse.status = Some((format!("{name} was not installed."), false));
                    }
                    if let Some(index) = got.index {
                        browse.index = Some(index);
                    }
                    browse.installing = None;
                }
                Ok(got) => {
                    browse.status = Some(match got.done {
                        Ok(line) => {
                            log::info!("Sunset launcher: {line}");
                            installed = true;
                            (line, false)
                        }
                        Err(why) => {
                            log::warn!("Sunset launcher: install of {name} failed: {why}");
                            (format!("Couldn't install {name}: {why}"), true)
                        }
                    });
                    if let Some(index) = got.index {
                        browse.index = Some(index);
                    }
                    browse.installing = None;
                    browse.relist(section, &dir);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    browse.status = Some(("The install stopped.".to_owned(), true));
                    browse.installing = None;
                }
            }
        }
        drop(browse);
        if installed {
            self.refresh();
        }
    }

    /// REMOVE on an installed pack: the first press asks, the second removes.
    pub(super) fn remove_pack(&self, i: usize) {
        let Some(folder) = self.section.get().folder() else {
            return;
        };
        let names = ::sunset_launcher::packs::installed(&self.dir(), folder);
        let Some(name) = names.get(i) else {
            return;
        };
        if self.confirm_remove.borrow().as_deref() != Some(name.as_str()) {
            *self.confirm_remove.borrow_mut() = Some(name.clone());
            return;
        }
        self.confirm_remove.borrow_mut().take();
        *self.note.borrow_mut() = Some(
            match ::sunset_launcher::packs::remove(&self.dir(), folder, name) {
                Ok(()) => {
                    log::info!("Sunset launcher: removed {name}");
                    format!("Removed {name}.")
                }
                Err(e) => format!("Couldn't remove {name}: {e}"),
            },
        );
        let mut browse = self.browse.borrow_mut();
        let section = self.section.get();
        browse.relist(section, &self.dir());
    }

    /// INSTALL on native mod `i` in BROWSE: shows the QR code of the form that asks for a Sunset
    /// build with it built in. The console can't compile it itself.
    pub(super) fn request_build(&self, i: usize) {
        let browse = self.browse.borrow();
        let native = browse.native.get(i) == Some(&true) && browse.built_in.get(i) == Some(&false);
        let Some(listing) = browse.listings.get(i).filter(|_| native) else {
            return;
        };
        log::info!("Sunset launcher: asking for a build with {}", listing.id);
        *self.request.borrow_mut() = Some(Request {
            id: listing.id.clone(),
            name: listing.name.clone(),
            qr: ::sunset_launcher::qr_modules(&request_url(&listing.id)),
        });
    }

    pub(super) fn close_request(&self) {
        self.request.borrow_mut().take();
    }

    /// The next built-in mod not yet offered a new instance, if any. At the launcher's start
    /// (`first`), each new one that can be switched off is switched off in every instance that
    /// has no line for it, so the instances stay as they were.
    fn next_offer(&self, first: bool) {
        let checks = self.checks.borrow().clone();
        let requested = ::sunset_launcher::requested_ids();
        let pending =
            instances::pending_offers(&self.state, &built_ids(&checks, false), &requested);
        if first {
            for id in &pending {
                let switchable = checks
                    .iter()
                    .any(|c| c.id == *id && c.can_switch_built_in());
                if switchable && let Err(e) = instances::set_off_where_unset(&self.state, id) {
                    log::warn!("Sunset launcher: {id} couldn't be switched off: {e}");
                }
            }
            if !pending.is_empty() {
                self.refresh();
            }
        }
        *self.offer.borrow_mut() = pending.first().and_then(|id| {
            let c = checks
                .iter()
                .find(|c| c.id == *id && c.status == Status::BuiltIn)?;
            Some(Offer {
                id: c.id.clone(),
                name: c.name.clone(),
                edits_game: c.edits_game,
            })
        });
    }

    /// YES to the offer: a new instance named after the mod, with it on and the other built-in
    /// mods that can be switched off off, selected.
    pub(super) fn accept_offer(&self) {
        let Some(offer) = self.offer.borrow_mut().take() else {
            return;
        };
        let checks = self.checks.borrow().clone();
        let built = built_ids(&checks, true);
        // What the mod needs stays on, or the new instance couldn't start.
        let keep = ::sunset_launcher::required_built_in(&checks, &offer.id);
        let made = instances::create_with_mod(
            &self.state,
            &self.dir(),
            &offer.id,
            &offer.name,
            &built,
            &keep,
        )
        .and_then(|name| instances::select(&self.state, &name).map(|()| name));
        *self.note.borrow_mut() = Some(match made {
            Ok(name) => {
                log::info!("Sunset launcher: made instance {name} with {} on", offer.id);
                *self.browse.borrow_mut() = Browse::default();
                if let Err(e) = instances::mark_offered(&self.state, &offer.id) {
                    log::warn!("Sunset launcher: {e}");
                }
                format!("Made {name} with {} on. PLAY starts it.", offer.name)
            }
            Err(e) => format!("Couldn't make an instance: {e}"),
        });
        self.refresh();
        self.next_offer(false);
    }

    /// NO to the offer: the mod stays off; MODS switches it on.
    pub(super) fn decline_offer(&self) {
        let Some(offer) = self.offer.borrow_mut().take() else {
            return;
        };
        if let Err(e) = instances::mark_offered(&self.state, &offer.id) {
            log::warn!("Sunset launcher: {e}");
        }
        self.next_offer(false);
    }

    pub(super) fn new_instance(&self) {
        if self.fetching() {
            return;
        }
        match instances::create(&self.state, &self.dir()) {
            Ok(name) => {
                log::info!("Sunset launcher: made instance {name}");
                *self.note.borrow_mut() = Some(format!("Made {name}. SELECT it, then PLAY."));
            }
            Err(e) => *self.note.borrow_mut() = Some(format!("Couldn't make an instance: {e}")),
        }
        self.refresh();
    }

    /// Makes instance `i` the one PLAY, MODS and BROWSE are for.
    pub(super) fn select(&self, i: usize) {
        let Some(instance) = self.instances.borrow().get(i).cloned() else {
            return;
        };
        let busy = {
            let browse = self.browse.borrow();
            browse.loading.is_some() || browse.installing.is_some() || self.fetching()
        };
        if instance.selected || busy {
            return;
        }
        *self.note.borrow_mut() = Some(match instances::select(&self.state, &instance.name) {
            Ok(()) => {
                log::info!("Sunset launcher: selected instance {}", instance.name);
                // The registry's copy is kept in each instance.
                *self.browse.borrow_mut() = Browse::default();
                format!("{} selected.", instance.name)
            }
            Err(e) => format!("Couldn't select {}: {e}", instance.name),
        });
        self.refresh();
    }

    /// PLAY: the selected instance's mods checked and the original jars they need downloaded,
    /// then the app restarts into the game in it.
    pub(super) fn play(&self) {
        if self.fetching() {
            return;
        }
        if self.signing.borrow().is_some() {
            *self.note.borrow_mut() = Some(FINISH_SIGN_IN.into());
            return;
        }
        if self.probe.borrow().is_some() {
            *self.note.borrow_mut() = Some("Wait for the prepare test to finish.".into());
            return;
        }
        self.refresh();
        if !self.may_play() {
            self.open_tab(Tab::Mods);
            return;
        }
        let name = self.instance_name();
        let store = crate::logging::game_home().join("jars");
        let needed = ::sunset_launcher::needed_jars(&self.checks.borrow(), &store);
        if needed.is_empty() {
            self.start(&name);
            return;
        }
        for n in &needed {
            log::info!(
                "Sunset launcher: {} needs the original {} {} jar: downloading it",
                n.owners.join(", "),
                n.id,
                n.version
            );
        }
        let progress = Arc::new(::sunset_launcher::jars::Progress::default());
        let (send, done) = channel();
        let shared = progress.clone();
        let count = needed.len();
        worker("sunset-jars", move || {
            let _ = send.send(::sunset_launcher::jars::get_all(&needed, &store, &shared));
        });
        *self.note.borrow_mut() = Some(progress.line());
        *self.jars.borrow_mut() = Some(Fetching {
            instance: name,
            progress,
            count,
            done,
        });
    }

    /// Whether PLAY is under way (its jar download, then the session for the game): the
    /// instances and their mods stay as they are until it ends.
    fn fetching(&self) -> bool {
        self.jars.borrow().is_some() || self.preparing.borrow().is_some()
    }

    /// Takes the jar download's end: the game starts, or the note says why it can't yet.
    fn poll_jars(&self) {
        let got = match self.jars.borrow().as_ref() {
            None => return,
            Some(fetching) => match fetching.done.try_recv() {
                Err(TryRecvError::Empty) => {
                    *self.note.borrow_mut() = Some(fetching.progress.line());
                    return;
                }
                Ok(got) => Some(got),
                Err(TryRecvError::Disconnected) => None,
            },
        };
        let Some(fetching) = self.jars.borrow_mut().take() else {
            return;
        };
        match got {
            Some(Ok(missed)) => {
                log::info!(
                    "Sunset launcher: saved {} of the {} original jar(s) the mods need",
                    fetching.count - missed.len(),
                    fetching.count
                );
                // The game refuses those mods and starts without them; its Mods page says why.
                for m in &missed {
                    log::warn!(
                        "Sunset launcher: {m}. The game leaves {} out.",
                        m.needed.owners()
                    );
                }
                self.refresh();
                if !self.may_play() {
                    self.open_tab(Tab::Mods);
                    return;
                }
                self.start(&fetching.instance);
            }
            Some(Err(m)) => {
                log::warn!("Sunset launcher: {m}");
                *self.note.borrow_mut() = Some(format!(
                    "Couldn't get the file {} needs. PLAY tries again.",
                    m.needed.owners()
                ));
            }
            None => {
                log::warn!("Sunset launcher: the jar download stopped");
                *self.note.borrow_mut() = Some("The download stopped. PLAY tries again.".into());
            }
        }
    }

    /// Starts the game in instance `name`: signed in, once the session for it is written (the
    /// token renewed first when it is close to expiring); else at once, offline.
    fn start(&self, name: &str) {
        if self.account.borrow().is_none() {
            account::discard_session(&self.state);
            self.restart_into(name);
            return;
        }
        let (send, done) = channel();
        let state = self.state.clone();
        worker("sunset-session", move || {
            let _ = send.send(account::prepare_play(&Endpoints::live(), &state));
        });
        *self.note.borrow_mut() = Some("Checking your sign-in…".into());
        *self.preparing.borrow_mut() = Some(Preparing {
            instance: name.to_owned(),
            done,
        });
    }

    /// Takes PLAY's session once it is written: the game starts.
    fn poll_session(&self) {
        let got = match self.preparing.borrow().as_ref() {
            None => return,
            Some(p) => match p.done.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(got) => Some(got),
                Err(TryRecvError::Disconnected) => None,
            },
        };
        let Some(preparing) = self.preparing.borrow_mut().take() else {
            return;
        };
        match got {
            Some(Ok(signed)) => {
                log::info!(
                    "Sunset launcher: the game plays {}",
                    if signed.is_some() {
                        "signed in"
                    } else {
                        "offline"
                    }
                );
                *self.account.borrow_mut() = signed;
                self.restart_into(&preparing.instance);
            }
            Some(Err(why)) => {
                log::warn!("Sunset launcher: no session for the game: {why}");
                let still = account::signed_in(&self.state);
                *self.note.borrow_mut() = Some(match still {
                    Some(_) => format!("{why} PLAY tries again; SIGN OUT plays offline."),
                    None => format!("{why} PLAY now plays offline."),
                });
                *self.account.borrow_mut() = still;
            }
            None => {
                log::warn!("Sunset launcher: the session worker stopped");
                *self.note.borrow_mut() =
                    Some("The sign-in check stopped. PLAY tries again.".into());
            }
        }
    }

    /// The account card's SIGN IN: a code from Microsoft for the player to type on another
    /// device, then the checks, on a worker.
    pub(super) fn sign_in(&self) {
        if self.signing.borrow().is_some() || self.fetching() {
            return;
        }
        log::info!("Sunset launcher: signing in");
        *self.account_note.borrow_mut() = None;
        self.confirm_sign_out.set(false);
        let (send, events) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, state) = (cancel.clone(), self.state.clone());
        worker("sunset-sign-in", move || {
            account::sign_in(&Endpoints::live(), &state, &stop, &|e| {
                let _ = send.send(e);
            });
        });
        *self.signing.borrow_mut() = Some(Signing {
            code: None,
            step: "Asking Microsoft for a code…",
            cancel,
            events,
        });
    }

    /// Stops the sign-in: the worker ends within a moment while it waits for the player.
    pub(super) fn cancel_sign_in(&self) {
        if let Some(signing) = &*self.signing.borrow() {
            signing.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// PREPARE TEST (build 58): confirms ownership, downloads the pinned files from Mojang and
    /// runs horizon-prepare whole, its Java in the app's own process, on a worker. Java starts
    /// once per app start; a second test uses the one running.
    pub(super) fn prepare_test(&self) {
        if self.probe.borrow().is_some() || self.signing.borrow().is_some() || self.fetching() {
            return;
        }
        if !self.probe_available {
            return;
        }
        log::info!("Sunset launcher: prepare test");
        self.confirm_sign_out.set(false);
        *self.probe_note.borrow_mut() = None;
        let step = Arc::new(std::sync::Mutex::new("Starting…".to_owned()));
        let progress = Arc::new(::sunset_launcher::mojang::Progress::default());
        let (send, done) = channel();
        let (state, worker_step, worker_progress) =
            (self.state.clone(), step.clone(), progress.clone());
        worker("sunset-prepare-test", move || {
            let said = |line: &str| {
                *worker_step.lock().unwrap_or_else(|e| e.into_inner()) = line.to_owned();
            };
            let _ = send.send(::sunset_launcher::probe::run(
                &state,
                &worker_progress,
                &said,
            ));
        });
        *self.probe.borrow_mut() = Some(ProbeRun {
            step,
            progress,
            done,
        });
    }

    /// START FRESH TEST (build 64, Java test builds): the first press asks; the second asks the host
    /// to move the game files aside at the next start (`first_start::request_fresh_start`,
    /// nothing is deleted) and restarts, so the app starts as on a console with no game files.
    pub(super) fn fresh_start(&self) {
        if self.probe.borrow().is_some() || self.signing.borrow().is_some() || self.fetching() {
            return;
        }
        if !self.probe_available {
            return;
        }
        self.confirm_sign_out.set(false);
        if !self.confirm_fresh.replace(true) {
            return;
        }
        self.confirm_fresh.set(false);
        match ::sunset_launcher::first_start::request_fresh_start(&self.state) {
            Ok(()) => {
                log::info!(
                    "Sunset launcher: restarting into the first start; the game files are set aside as it starts"
                );
                crate::logging::flush();
                *self.probe_note.borrow_mut() = Some("Restarting with no game files…".into());
                ::sunset_launcher::restart();
            }
            Err(why) => {
                log::warn!("Sunset launcher: start fresh: {why}");
                *self.probe_note.borrow_mut() = Some(why);
            }
        }
    }

    /// Takes how the prepare probe ended.
    fn poll_probe(&self) {
        let mut probe = self.probe.borrow_mut();
        let Some(run) = probe.as_ref() else {
            return;
        };
        let done = match run.done.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The prepare test stopped.".into()),
        };
        *probe = None;
        // A refused sign-in is forgotten: the card shows SIGN IN again.
        *self.account.borrow_mut() = account::signed_in(&self.state);
        *self.probe_note.borrow_mut() = Some(match done {
            Ok(line) => {
                log::info!("Sunset launcher: {line}");
                line
            }
            Err(why) => {
                log::warn!("Sunset launcher: prepare test: {why}");
                format!("Prepare test stopped: {why} Send output.txt.")
            }
        });
    }

    /// SIGN OUT: the first press asks, the second forgets the account on this console.
    pub(super) fn sign_out(&self) {
        if self.fetching() || self.signing.borrow().is_some() || self.probe.borrow().is_some() {
            return;
        }
        if !self.confirm_sign_out.replace(true) {
            return;
        }
        self.confirm_sign_out.set(false);
        *self.account_note.borrow_mut() = match account::sign_out(&self.state) {
            Ok(()) => {
                log::info!("Sunset launcher: signed out");
                *self.account.borrow_mut() = None;
                None
            }
            Err(e) => {
                log::warn!("Sunset launcher: sign-out: {e}");
                Some(format!("Couldn't forget the sign-in: {e}"))
            }
        };
    }

    /// Takes what the sign-in worker said.
    fn poll_sign_in(&self) {
        let mut signing = self.signing.borrow_mut();
        let Some(s) = signing.as_mut() else {
            return;
        };
        let done = loop {
            match s.events.try_recv() {
                Ok(AccountEvent::Code {
                    user_code,
                    uri,
                    expires_at,
                }) => s.code = Some((user_code, uri, expires_at)),
                Ok(AccountEvent::Step(step)) => s.step = step,
                Ok(AccountEvent::Done(done)) => break Some(done),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break None,
            }
        };
        let cancelled = s.cancel.load(Ordering::Relaxed);
        *signing = None;
        {
            let mut note = self.note.borrow_mut();
            if note.as_deref() == Some(FINISH_SIGN_IN) {
                *note = None;
            }
        }
        *self.account_note.borrow_mut() = match done {
            // CANCEL pressed as the last check passed: the player asked for no sign-in.
            Some(Ok(_)) if cancelled => match account::sign_out(&self.state) {
                Ok(()) => {
                    log::info!("Sunset launcher: sign-in cancelled");
                    None
                }
                Err(e) => {
                    log::warn!("Sunset launcher: cancelled sign-in not forgotten: {e}");
                    *self.account.borrow_mut() = account::signed_in(&self.state);
                    Some(format!("Couldn't forget the sign-in: {e}"))
                }
            },
            Some(Ok((signed, kept))) => {
                *self.account.borrow_mut() = Some(signed);
                match kept {
                    None => {
                        log::info!("Sunset launcher: signed in");
                        None
                    }
                    Some(why) => {
                        log::warn!("Sunset launcher: signed in, not kept: {why}");
                        Some(format!(
                            "Signed in until the game starts: the console couldn't keep the \
                             sign-in ({why})."
                        ))
                    }
                }
            }
            Some(Err(why)) => {
                log::warn!("Sunset launcher: sign-in: {why}");
                (why != account::CANCELLED).then_some(why)
            }
            None => {
                log::warn!("Sunset launcher: the sign-in worker stopped");
                Some("The sign-in stopped. Try again.".into())
            }
        };
    }

    /// Restarts the app into the game in instance `name`.
    fn restart_into(&self, name: &str) {
        let name = name.to_owned();
        match instances::launch(&self.state, &name) {
            Ok(()) => {
                log::info!("Sunset launcher: starting the game in instance {name}");
                crate::logging::flush();
                *self.note.borrow_mut() = Some(format!("Starting {name}…"));
                ::sunset_launcher::restart();
            }
            Err(e) => {
                // The session prepared for this start holds a live token: don't leave it behind.
                account::discard_session(&self.state);
                *self.note.borrow_mut() = Some(format!("Couldn't start {name}: {e}"));
            }
        }
    }

    pub(super) fn delete(&self, i: usize) {
        if self.fetching() {
            return;
        }
        if self.confirm_delete.get() != Some(i) {
            self.confirm_delete.set(Some(i));
            return;
        }
        self.confirm_delete.set(None);
        let Some(instance) = self.instances.borrow().get(i).cloned() else {
            return;
        };
        *self.note.borrow_mut() = Some(match instances::delete(&self.state, &instance.name) {
            Ok(()) => {
                log::info!("Sunset launcher: deleted instance {}", instance.name);
                format!("Deleted {}.", instance.name)
            }
            Err(e) => format!("Couldn't delete {}: {e}", instance.name),
        });
        self.refresh();
    }

    pub(super) fn may_play(&self) -> bool {
        self.blocker.borrow().is_none()
    }

    pub(super) fn toggle(&self, i: usize) {
        if self.fetching() {
            return;
        }
        let Some(c) = self.checks.borrow().get(i).cloned() else {
            return;
        };
        let built_in = c.status == Status::BuiltIn;
        if built_in && !c.can_switch_built_in() {
            return;
        }
        if !built_in && !c.on && !c.can_turn_on() {
            return;
        }
        let saved = if built_in && c.on {
            ::sunset_launcher::set_off_native(&self.dir(), &c.id)
        } else {
            ::sunset_launcher::set_on(&self.dir(), &c.id, !c.on)
        };
        if let Err(e) = saved {
            *self.note.borrow_mut() = Some(format!("Couldn't save horizon-mods.txt: {e}"));
        }
        log::info!(
            "Sunset launcher: {} switched {}",
            c.id,
            if c.on { "off" } else { "on" }
        );
        self.refresh();
    }

    pub(super) fn page(&self, delta: isize) {
        let step = |page: usize, len: usize| {
            let pages = len.div_ceil(ROWS).max(1);
            (page as isize + delta).clamp(0, pages as isize - 1) as usize
        };
        if self.tab.get() == Tab::Browse {
            let mut browse = self.browse.borrow_mut();
            browse.page = step(browse.page, browse.listings.len());
        } else if let Some(folder) = self.section.get().folder()
            && self.tab.get() == Tab::Mods
        {
            let len = ::sunset_launcher::packs::installed(&self.dir(), folder).len();
            self.page.set(step(self.page.get(), len));
        } else if self.tab.get() == Tab::Instances {
            self.page
                .set(step(self.page.get(), self.instances.borrow().len()));
        } else {
            self.page
                .set(step(self.page.get(), self.checks.borrow().len()));
        }
    }

    pub(super) fn draw(&self, atlas: &HudAtlas, batch: &mut HudBatch, cursor: (f32, f32)) {
        let mut f = Frame::new(batch);
        if let Some(why) = ::sunset_launcher::restart_failure() {
            log::warn!("Sunset launcher: no restart: {why}");
            // The session prepared for this start holds a live token, and a game run started
            // by hand would come too late to read it.
            account::discard_session(&self.state);
            *self.note.borrow_mut() = Some(if self.account.borrow().is_some() {
                // Opening Sunset again must reach this page, so PLAY prepares a fresh session
                // instead of the game starting offline without saying so.
                let _ = std::fs::remove_file(self.state.join(instances::LAUNCH));
                "Close Sunset and open it again, then PLAY.".to_owned()
            } else {
                format!(
                    "Close Sunset and open it again: {} starts.",
                    self.instance_name()
                )
            });
        }
        self.poll();
        self.hits.borrow_mut().clear();
        f.background(atlas, batch);
        self.header(&mut f, atlas, batch, cursor);
        match self.tab.get() {
            Tab::Home => self.home(&mut f, atlas, batch, cursor),
            Tab::Instances => self.instances_tab(&mut f, atlas, batch, cursor),
            Tab::Mods => self.mods(&mut f, atlas, batch, cursor),
            Tab::Browse => self.browse_tab(&mut f, atlas, batch, cursor),
        }
        // The controller's buttons, bottom right.
        let mut x = 1232.0;
        for hint in ["LB RB TABS", "(B) BACK", "(A) SELECT"] {
            let tw = f.text_w(atlas, hint, 13.0) + 28.0;
            x -= tw;
            f.fill(
                atlas,
                batch,
                [x, 672.0 - 38.0, tw, 38.0],
                rgba(0x0a, 0x02, 0x16, 204),
            );
            f.outline(
                atlas,
                batch,
                [x, 634.0, tw, 38.0],
                2.0,
                rgba(0xe0, 0x6b, 0xff, 102),
            );
            f.text(atlas, batch, hint, x + 14.0, 647.0, 13.0, MUTED);
            x -= 12.0;
        }
    }

    fn control(
        &self,
        f: &Frame,
        hit: Hit,
        label: &str,
        rect: [f32; 4],
        kind: WidgetKind,
        cursor: (f32, f32),
    ) -> bool {
        let r = f.rect(rect);
        widgets::record_with_id(None, label, r, true, kind);
        widgets::target_as(r, kind);
        let hovered = inside(cursor, r);
        widgets::widget_cursor(hovered, true);
        self.hits.borrow_mut().push((hit, r));
        hovered
    }

    fn header(&self, f: &mut Frame, atlas: &HudAtlas, batch: &mut HudBatch, cursor: (f32, f32)) {
        f.fill_gradient(
            atlas,
            batch,
            [0.0, 0.0, 1280.0, 110.0],
            rgba(5, 1, 13, 204),
            rgba(5, 1, 13, 0),
        );
        f.sun_logo(atlas, batch, 48.0, 28.0, 40.0);
        f.text(atlas, batch, "SUNSET", 102.0, 30.0, 28.0, TEXT);
        let instance = format!("INSTANCE: {}", self.instance_name());
        f.text(atlas, batch, &instance, 102.0, 62.0, 12.0, CYAN);
        let tab = self.tab.get();
        let tabs = [
            (Hit::Home, "PLAY", tab == Tab::Home),
            (Hit::Instances, "INSTANCES", tab == Tab::Instances),
            (Hit::Mods, "MODS", tab == Tab::Mods),
            (Hit::Browse, "BROWSE", tab == Tab::Browse),
            (Hit::Quit, "QUIT", false),
        ];
        let mut x = 300.0;
        for (hit, label, active) in tabs {
            let w = f.text_w(atlas, label, 16.0) + 36.0;
            let rect = [x, 28.0, w, 42.0];
            let hovered = self.control(f, hit, label, rect, WidgetKind::Tab(active), cursor);
            if active {
                f.fill(atlas, batch, rect, SUN);
            } else {
                f.fill(atlas, batch, rect, rgba(0x0a, 0x02, 0x16, 150));
            }
            let border = if hovered {
                CYAN
            } else {
                rgba(0xe0, 0x6b, 0xff, 102)
            };
            if !active || hovered {
                f.outline(atlas, batch, rect, 2.0, border);
            }
            f.text(
                atlas,
                batch,
                label,
                x + 18.0,
                42.0,
                16.0,
                if active { NIGHT } else { TEXT },
            );
            x += w + 8.0;
        }
    }

    fn home(&self, f: &mut Frame, atlas: &HudAtlas, batch: &mut HudBatch, cursor: (f32, f32)) {
        // A newly built-in mod's question takes the instance card's place until YES, NO or B.
        if self.offer.borrow().is_some() {
            self.offer_card(f, atlas, batch, cursor);
            self.account_card(f, atlas, batch, cursor);
            return;
        }
        let on = self.checks.borrow().iter().filter(|c| c.on).count();
        let worlds = self
            .instances
            .borrow()
            .iter()
            .find(|i| i.selected)
            .map_or(0, |i| i.worlds);
        let line = format!(
            "Java Edition 26.3 · {on} mod{} on · {worlds} world{}",
            if on == 1 { "" } else { "s" },
            if worlds == 1 { "" } else { "s" }
        );
        let note = self.note.borrow().clone();
        let blocker = self.blocker.borrow().clone();
        let lines = blocker
            .as_deref()
            .map_or_else(Vec::new, |why| f.wrap(atlas, why, 13.0, 384.0, 4));
        let note_lines = note
            .as_deref()
            .map_or_else(Vec::new, |note| f.wrap(atlas, note, 13.0, 384.0, 3));
        let card_h = 250.0
            + lines.len() as f32 * 20.0
            + note_lines.len() as f32 * 20.0
            + if note_lines.is_empty() { 0.0 } else { 4.0 };
        let card = [48.0, 672.0 - card_h, 440.0, card_h];
        f.fill(atlas, batch, card, SHEET);
        f.outline(
            atlas,
            batch,
            card,
            2.0,
            if blocker.is_some() { DUSK } else { CYAN },
        );
        let mut y = card[1] + 28.0;
        let (kicker, kicker_color) = if blocker.is_some() {
            ("MODS NEED A LOOK", DUSK)
        } else {
            ("INSTANCE READY", CYAN)
        };
        f.text(atlas, batch, kicker, 76.0, y, 13.0, kicker_color);
        y += 30.0;
        f.text(atlas, batch, &self.instance_name(), 76.0, y, 30.0, TEXT);
        y += 46.0;
        f.text(atlas, batch, &line, 76.0, y, 15.0, MUTED);
        y += 26.0;
        for l in &lines {
            f.text(atlas, batch, l, 76.0, y, 13.0, DUSK);
            y += 20.0;
        }
        for l in &note_lines {
            f.text(atlas, batch, l, 76.0, y, 13.0, SUN);
            y += 20.0;
        }
        if !note_lines.is_empty() {
            y += 4.0;
        }
        let button = [76.0, y + 4.0, 384.0, 72.0];
        let (hit, label) = if blocker.is_some() {
            (Hit::FixMods, "OPEN MODS")
        } else {
            (Hit::Play, "PLAY")
        };
        let hovered = self.control(f, hit, label, button, WidgetKind::Button, cursor);
        if blocker.is_some() {
            f.fill(atlas, batch, button, rgba(0x3b, 0x14, 0x77, 255));
        } else {
            f.fill_gradient(atlas, batch, button, SUN, DUSK);
        }
        if hovered {
            f.outline(atlas, batch, button, 3.0, CYAN);
        }
        let tw = f.text_w(atlas, label, 28.0);
        let color = if blocker.is_some() { TEXT } else { NIGHT };
        f.text(
            atlas,
            batch,
            label,
            button[0] + (button[2] - tw) / 2.0,
            button[1] + 22.0,
            28.0,
            color,
        );
        self.account_card(f, atlas, batch, cursor);
    }

    /// PLAY's question when a native mod is newly built in: a new instance with it on? It sits
    /// where the instance card does, which comes back once it is answered (or hidden with B).
    fn offer_card(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
    ) {
        let offer = self.offer.borrow();
        let Some(offer) = &*offer else {
            return;
        };
        let question = format!(
            "{} is now built in. Make a new instance with it on?",
            offer.name
        );
        let mut lines: Vec<(String, u32)> = f
            .wrap(atlas, &question, 16.0, 384.0, 3)
            .into_iter()
            .map(|l| (l, TEXT))
            .collect();
        if offer.edits_game {
            let note = "It changes the game itself, so it is on in every instance.";
            lines.extend(
                f.wrap(atlas, note, 13.0, 384.0, 2)
                    .into_iter()
                    .map(|l| (l, SUN)),
            );
        }
        let card_h = 120.0 + lines.len() as f32 * 22.0;
        let card = [48.0, 672.0 - card_h, 440.0, card_h];
        f.fill(atlas, batch, card, SHEET);
        f.outline(atlas, batch, card, 2.0, SUN);
        let mut y = card[1] + 24.0;
        f.text(atlas, batch, "NEW MOD BUILT IN", 76.0, y, 13.0, SUN);
        y += 28.0;
        for (l, color) in &lines {
            let size = if *color == TEXT { 16.0 } else { 13.0 };
            f.text(atlas, batch, l, 76.0, y, size, *color);
            y += 22.0;
        }
        let yes = [76.0, y + 6.0, 180.0, 40.0];
        let no = [280.0, y + 6.0, 180.0, 40.0];
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::AcceptOffer,
            "YES",
            yes,
            ButtonStyle::Solid,
        );
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::DeclineOffer,
            "NO",
            no,
            ButtonStyle::Outline,
        );
    }

    /// BROWSE's QR code for a native mod: the phone opens the filled-in form that asks for a
    /// Sunset build with it built in.
    fn request_card(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        request: &Request,
    ) {
        let line = format!("{}: ask for a Sunset build with it built in", request.name);
        self.sheet(f, atlas, batch, "INSTALL", &line);
        // The QR code on white with a quiet zone of 4 squares, about 320 px across.
        let (qx, qy, box_side) = (96.0, 180.0, 330.0);
        if let Some((side, modules)) = &request.qr {
            let cells = *side as f32 + 8.0;
            let px = (box_side / cells).floor().max(1.0);
            let whole = px * cells;
            f.fill(
                atlas,
                batch,
                [qx, qy, whole, whole],
                rgba(255, 255, 255, 255),
            );
            for (n, dark) in modules.iter().enumerate() {
                if *dark {
                    let (mx, my) = ((n % side) as f32 + 4.0, (n / side) as f32 + 4.0);
                    f.fill(
                        atlas,
                        batch,
                        [qx + mx * px, qy + my * px, px, px],
                        rgba(0, 0, 0, 255),
                    );
                }
            }
        }
        // A long id at 34 px would run past the panel: smaller then (an id has no spaces to
        // wrap at).
        let id_size = if f.text_w(atlas, &request.id, 34.0) > 700.0 {
            22.0
        } else {
            34.0
        };
        let tx = 480.0;
        let mut y = 184.0;
        let mut text = |s: &str, size: f32, color: u32| {
            for l in f.wrap(atlas, s, size, 700.0, 2) {
                f.text(atlas, batch, &l, tx, y, size, color);
                y += size + 9.0;
            }
        };
        text("Scan with your phone, or go to", 15.0, MUTED);
        text(
            "github.com/UncHayweird/SunsetUWP/issues/new/choose",
            22.0,
            CYAN,
        );
        text("and pick \"Install a native mod\". Mod id:", 15.0, MUTED);
        text(&request.id, id_size, SUN);
        y += 8.0;
        let mut text = |s: &str| {
            for l in f.wrap(atlas, s, 14.0, 700.0, 2) {
                f.text(atlas, batch, &l, tx, y, 14.0, TEXT);
                y += 22.0;
            }
        };
        text("1. Submit the request (signed in as the owner).");
        text("2. When the build is done, install it as an update in the Device Portal.");
        text(&format!(
            "3. Start Sunset: it offers a new instance with {} on.",
            request.name
        ));
        let close = [tx, y + 14.0, 180.0, 40.0];
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::CloseRequest,
            "CLOSE",
            close,
            ButtonStyle::Outline,
        );
    }

    /// BROWSE's question before a code mod's first install: what it can do, whether it is
    /// signed, INSTALL or BACK. The file is already downloaded and checked.
    fn confirm_card(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        pending: &Pending,
    ) {
        self.sheet(f, atlas, batch, "INSTALL", "a code mod");
        let (tx, mut y) = (96.0, 200.0);
        for l in f.wrap(
            atlas,
            &format!("{} runs code inside the game.", pending.name),
            24.0,
            1080.0,
            2,
        ) {
            f.text(atlas, batch, &l, tx, y, 24.0, SUN);
            y += 34.0;
        }
        y += 6.0;
        let signed = if pending.checked.verified {
            ("Signed by its author.", GOOD)
        } else {
            ("Unsigned: nobody's key vouches for this file.", DUSK)
        };
        for (l, color) in [
            (
                "It can only use the game's mod calls: no files, no network.",
                TEXT,
            ),
            signed,
            ("A: Install   B: Back", MUTED),
        ] {
            f.text(atlas, batch, l, tx, y, 16.0, color);
            y += 30.0;
        }
        // INSTALL where the row's INSTALL was, so the controller's cursor is already on it.
        let install = [1008.0, y + 16.0, 180.0, 40.0];
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::ConfirmInstall,
            "INSTALL",
            install,
            ButtonStyle::Solid,
        );
        let back = [808.0, y + 16.0, 180.0, 40.0];
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::CancelInstall,
            "BACK",
            back,
            ButtonStyle::Outline,
        );
    }

    /// The PLAY tab's account card, right of the instance's: signed out, signing in (the code to
    /// type on another device), or signed in. It ends above the controller hints.
    fn account_card(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
    ) {
        // (text, size, colour, space it takes), top to bottom.
        let mut lines: Vec<(String, f32, u32, f32)> = Vec::new();
        let text = |lines: &mut Vec<_>, s: &str, size: f32, color: u32, wrap: usize| {
            for l in f.wrap(atlas, s, size, 384.0, wrap) {
                lines.push((l, size, color, size + 7.0));
            }
        };
        let (kicker, kicker_color, outline, button) = if let Some(s) = &*self.signing.borrow() {
            let stopping = s.cancel.load(Ordering::Relaxed);
            match &s.code {
                Some((code, uri, expires_at)) if s.step == account::WAITING => {
                    text(&mut lines, "On your phone or PC, go to", 15.0, MUTED, 1);
                    let shown = uri
                        .trim_start_matches("https://")
                        .trim_start_matches("www.");
                    text(&mut lines, shown, 26.0, CYAN, 1);
                    text(&mut lines, "and enter this code:", 15.0, MUTED, 1);
                    text(&mut lines, code, 40.0, SUN, 1);
                    let left = expires_at.saturating_sub(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs()),
                    );
                    let wait =
                        format!("Waiting… the code works for {}:{:02}", left / 60, left % 60);
                    text(&mut lines, &wait, 13.0, TEXT, 1);
                }
                _ => text(&mut lines, s.step, 15.0, TEXT, 2),
            }
            let label = if stopping { "STOPPING…" } else { "CANCEL" };
            (
                "SIGN IN ON ANOTHER DEVICE",
                CYAN,
                CYAN,
                (Hit::CancelSignIn, label, ButtonStyle::Outline),
            )
        } else if let Some(signed) = &*self.account.borrow() {
            text(&mut lines, &signed.name, 26.0, TEXT, 1);
            text(
                &mut lines,
                "Online servers, chat and your skin use this Java Edition account.",
                13.0,
                MUTED,
                2,
            );
            if let Some(run) = &*self.probe.borrow() {
                let step = run.step.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let line = if run
                    .progress
                    .active
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    run.progress.line()
                } else {
                    step
                };
                text(&mut lines, &line, 13.0, CYAN, 3);
            } else if let Some(note) = &*self.probe_note.borrow() {
                text(&mut lines, note, 13.0, SUN, 4);
            }
            let label = if self.confirm_sign_out.get() {
                "PRESS AGAIN TO SIGN OUT"
            } else {
                "SIGN OUT"
            };
            (
                "SIGNED IN",
                GOOD,
                GRID,
                (Hit::SignOut, label, ButtonStyle::Danger),
            )
        } else {
            text(&mut lines, "Playing offline", 26.0, TEXT, 1);
            text(
                &mut lines,
                "Sign in with the Microsoft account that owns Java Edition to play on online \
                 servers. Offline play needs no account.",
                13.0,
                MUTED,
                3,
            );
            (
                "MICROSOFT ACCOUNT",
                CYAN,
                GRID,
                (Hit::SignIn, "SIGN IN", ButtonStyle::Outline),
            )
        };
        if let Some(note) = &*self.account_note.borrow() {
            text(&mut lines, note, 13.0, DUSK, 3);
        }
        // Signed in and not signing in: PREPARE TEST above SIGN OUT.
        let test = self.probe_available
            && self.signing.borrow().is_none()
            && self.account.borrow().is_some();
        let extra = if test { 136.0 } else { 0.0 };
        let body: f32 = lines.iter().map(|l| l.3).sum();
        let card_h = 28.0 + 30.0 + body + 12.0 + 56.0 + 28.0 + extra;
        let card = [792.0, 620.0 - card_h, 440.0, card_h];
        f.fill(atlas, batch, card, SHEET);
        f.outline(atlas, batch, card, 2.0, outline);
        let mut y = card[1] + 28.0;
        f.text(atlas, batch, kicker, 820.0, y, 13.0, kicker_color);
        y += 30.0;
        for (l, size, color, advance) in &lines {
            f.text(atlas, batch, l, 820.0, y, *size, *color);
            y += advance;
        }
        if test {
            let label = if self.probe.borrow().is_some() {
                "TESTING…"
            } else {
                "PREPARE TEST"
            };
            let rect = [820.0, y + 12.0, 384.0, 56.0];
            self.button(
                f,
                atlas,
                batch,
                cursor,
                Hit::PrepareTest,
                label,
                rect,
                ButtonStyle::Outline,
            );
            y += 68.0;
            let label = if self.confirm_fresh.get() {
                "PRESS AGAIN: NO GAME FILES"
            } else {
                "START FRESH TEST"
            };
            let rect = [820.0, y + 12.0, 384.0, 56.0];
            self.button(
                f,
                atlas,
                batch,
                cursor,
                Hit::FreshStart,
                label,
                rect,
                ButtonStyle::Danger,
            );
            y += 68.0;
        }
        let (hit, label, style) = button;
        let rect = [820.0, y + 12.0, 384.0, 56.0];
        self.button(f, atlas, batch, cursor, hit, label, rect, style);
    }

    fn mods(&self, f: &mut Frame, atlas: &HudAtlas, batch: &mut HudBatch, cursor: (f32, f32)) {
        let panel = [48.0, 104.0, 1184.0, 516.0];
        f.fill(atlas, batch, panel, SHEET);
        f.outline(atlas, batch, panel, 2.0, rgba(0xe0, 0x6b, 0xff, 102));
        let checks = self.checks.borrow();
        let on = checks.iter().filter(|c| c.on).count();
        f.text(atlas, batch, "MODS", 76.0, 128.0, 24.0, TEXT);
        let summary = format!(
            "{} installed · {on} on · instance {}",
            checks.len(),
            self.instance_name()
        );
        f.text(atlas, batch, &summary, 200.0, 134.0, 14.0, MUTED);
        self.subtabs(f, atlas, batch, cursor, &Section::INSTALLED);
        // What stops play, else the last thing done.
        let mut y = 212.0;
        let blocker = self.blocker.borrow();
        let note = self.note.borrow();
        if let Some(why) = blocker.as_deref() {
            for l in f.wrap(
                atlas,
                &format!("The game would stop at start-up: {why}"),
                13.0,
                1120.0,
                2,
            ) {
                f.text(atlas, batch, &l, 76.0, y, 13.0, DUSK);
                y += 18.0;
            }
        } else if let Some(note) = note.as_deref() {
            f.text(atlas, batch, note, 76.0, y, 13.0, SUN);
            y += 18.0;
        }
        y = y.max(240.0);
        if let Some(folder) = self.section.get().folder() {
            drop(checks);
            self.packs_list(f, atlas, batch, cursor, folder, y);
            return;
        }
        if checks.is_empty() {
            let lines = [
                "No mods in this instance yet.",
                "BROWSE installs mods from the mod registry. Mods made elsewhere go in this",
                "instance's horizon-mods folder (Device Portal, LocalState).",
            ];
            for l in lines {
                f.text(atlas, batch, l, 76.0, y, 16.0, MUTED);
                y += 28.0;
            }
            return;
        }
        let first = self.page.get() * ROWS;
        // Room for the page buttons under the rows when there is more than one page.
        let bottom = if checks.len() > ROWS { 570.0 } else { 604.0 };
        let row_h = ((bottom - y) / ROWS as f32).min(80.0);
        for (i, c) in checks.iter().enumerate().skip(first).take(ROWS) {
            self.mod_row(
                f,
                atlas,
                batch,
                cursor,
                i,
                c,
                [76.0, y, 1128.0, row_h - 8.0],
            );
            y += row_h;
        }
        let pages = checks.len().div_ceil(ROWS);
        if pages > 1 {
            let label = format!("PAGE {} OF {pages}", self.page.get() + 1);
            f.text(atlas, batch, &label, 560.0, 586.0, 13.0, MUTED);
            for (hit, label, x) in [
                (Hit::PrevPage, "< PREV", 420.0),
                (Hit::NextPage, "NEXT >", 720.0),
            ] {
                let rect = [x, 578.0, 120.0, 30.0];
                let hovered = self.control(f, hit, label, rect, WidgetKind::Button, cursor);
                f.outline(atlas, batch, rect, 2.0, if hovered { CYAN } else { NEON });
                f.text(atlas, batch, label, x + 22.0, 587.0, 13.0, TEXT);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mod_row(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        i: usize,
        c: &ModCheck,
        row: [f32; 4],
    ) {
        let [x, y, w, h] = row;
        f.fill(atlas, batch, row, PANEL);
        // The kind's letter in the icon square.
        let icon = h - 16.0;
        f.fill(atlas, batch, [x + 8.0, y + 8.0, icon, icon], GRID);
        let letter = match c.kind {
            Kind::Content => "C",
            Kind::Wasm => "W",
            Kind::Native => "N",
            Kind::Unreadable => "?",
        };
        let lw = f.text_w(atlas, letter, 20.0);
        f.text(
            atlas,
            batch,
            letter,
            x + 8.0 + (icon - lw) / 2.0,
            y + h / 2.0 - 8.0,
            20.0,
            MUTED,
        );
        let tx = x + icon + 24.0;
        f.text(atlas, batch, &c.name, tx, y + 10.0, 17.0, TEXT);
        f.text(
            atlas,
            batch,
            &c.detail(),
            tx + f.text_w(atlas, &c.name, 17.0) + 16.0,
            y + 12.0,
            13.0,
            MUTED,
        );
        let (status, color) = match &c.status {
            Status::Ready if c.kind == Kind::Wasm => (
                "Can run (WebAssembly mods are untested on the console)".to_owned(),
                GOOD,
            ),
            Status::Ready => ("Can run".to_owned(), GOOD),
            Status::Blocked(why) => (why.clone(), DUSK),
            Status::BuiltIn if c.edits_game => (
                "Built into this build. It changes the game itself, so it is on in every instance"
                    .to_owned(),
                GOOD,
            ),
            Status::BuiltIn => (
                "Built into this build: switch it on or off for this instance".to_owned(),
                GOOD,
            ),
        };
        let mut sy = y + 34.0;
        for l in f.wrap(atlas, &status, 12.0, w - icon - 220.0, 2) {
            f.text(atlas, batch, &l, tx, sy, 12.0, color);
            sy += 16.0;
        }
        // The switch, or why there is none.
        let sw = [x + w - 150.0, y + (h - 32.0) / 2.0, 60.0, 32.0];
        let switch = if c.status == Status::BuiltIn {
            c.can_switch_built_in()
        } else {
            c.on || c.can_turn_on()
        };
        if switch {
            let label = format!("{} {}", c.name, if c.on { "on" } else { "off" });
            let hit_rect = [sw[0] - 10.0, y, 160.0, h];
            let hovered = self.control(
                f,
                Hit::Toggle(i),
                &label,
                hit_rect,
                WidgetKind::Button,
                cursor,
            );
            if hovered {
                f.outline(atlas, batch, row, 2.0, CYAN);
            }
            f.fill(atlas, batch, sw, if c.on { SUN } else { GRID });
            let knob = if c.on {
                sw[0] + sw[2] - 28.0
            } else {
                sw[0] + 4.0
            };
            f.fill(
                atlas,
                batch,
                [knob, sw[1] + 4.0, 24.0, 24.0],
                if c.on { NIGHT } else { MUTED },
            );
            f.text(
                atlas,
                batch,
                if c.on { "ON" } else { "OFF" },
                sw[0] + 72.0,
                sw[1] + 10.0,
                13.0,
                TEXT,
            );
        } else if c.status == Status::BuiltIn {
            f.text(
                atlas,
                batch,
                "ON IN EVERY",
                sw[0] - 30.0,
                sw[1] + 2.0,
                13.0,
                GOOD,
            );
            f.text(
                atlas,
                batch,
                "INSTANCE",
                sw[0] - 30.0,
                sw[1] + 18.0,
                13.0,
                GOOD,
            );
        } else {
            f.text(atlas, batch, "CAN'T RUN", sw[0], sw[1] + 10.0, 13.0, DUSK);
        }
    }

    /// A button with its label centred: `solid` ones are the sun's gradient.
    #[allow(clippy::too_many_arguments)]
    fn button(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        hit: Hit,
        label: &str,
        rect: [f32; 4],
        style: ButtonStyle,
    ) {
        let hovered = self.control(f, hit, label, rect, WidgetKind::Button, cursor);
        let color = match style {
            ButtonStyle::Solid => {
                f.fill_gradient(atlas, batch, rect, SUN, DUSK);
                NIGHT
            }
            ButtonStyle::Outline => {
                f.fill(atlas, batch, rect, PANEL);
                f.outline(atlas, batch, rect, 2.0, NEON);
                TEXT
            }
            ButtonStyle::Danger => {
                f.fill(atlas, batch, rect, PANEL);
                f.outline(atlas, batch, rect, 2.0, DUSK);
                DUSK
            }
        };
        if hovered {
            f.outline(atlas, batch, rect, 3.0, CYAN);
        }
        let size = 14.0;
        let tw = f.text_w(atlas, label, size);
        f.text(
            atlas,
            batch,
            label,
            rect[0] + (rect[2] - tw) / 2.0,
            rect[1] + (rect[3] - size) / 2.0 + 1.0,
            size,
            color,
        );
    }

    /// The selected instance's packs in `folder`, each with REMOVE.
    #[allow(clippy::too_many_arguments)]
    fn packs_list(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        folder: Folder,
        mut y: f32,
    ) {
        let names = ::sunset_launcher::packs::installed(&self.dir(), folder);
        if names.is_empty() {
            let kind = match folder {
                Folder::Resource => "resource packs",
                Folder::Shader => "shader packs",
            };
            f.text(
                atlas,
                batch,
                &format!("No {kind} in this instance yet: BROWSE installs them."),
                76.0,
                y,
                16.0,
                MUTED,
            );
            return;
        }
        let confirm = self.confirm_remove.borrow().clone();
        for (i, name) in names
            .iter()
            .enumerate()
            .skip(self.page.get() * ROWS)
            .take(ROWS)
        {
            let row = [76.0, y, 1128.0, 56.0];
            let [x, _, w, _] = row;
            f.fill(atlas, batch, row, PANEL);
            f.text(atlas, batch, name, x + 20.0, y + 20.0, 16.0, TEXT);
            let label = if confirm.as_deref() == Some(name.as_str()) {
                "SURE? PRESS AGAIN"
            } else {
                "REMOVE"
            };
            let rect = [x + w - 196.0, y + 10.0, 180.0, 36.0];
            self.button(
                f,
                atlas,
                batch,
                cursor,
                Hit::RemovePack(i),
                label,
                rect,
                ButtonStyle::Danger,
            );
            y += 64.0;
        }
        self.pager(f, atlas, batch, cursor, self.page.get(), names.len());
    }

    /// The sub-tabs of MODS and BROWSE, under the sheet's title.
    fn subtabs(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        sections: &[Section],
    ) {
        let mut x = 76.0;
        for &section in sections {
            let label = section.label();
            let w = f.text_w(atlas, label, 13.0) + 28.0;
            let rect = [x, 164.0, w, 32.0];
            let active = self.section.get() == section;
            let hovered = self.control(
                f,
                Hit::Section(section),
                label,
                rect,
                WidgetKind::Button,
                cursor,
            );
            if active {
                f.fill(atlas, batch, rect, CYAN);
            } else {
                f.fill(atlas, batch, rect, PANEL);
                f.outline(atlas, batch, rect, 2.0, GRID);
            }
            if hovered {
                f.outline(atlas, batch, rect, 2.0, SUN);
            }
            let color = if active { NIGHT } else { TEXT };
            f.text(atlas, batch, label, x + 14.0, 174.0, 13.0, color);
            x += w + 8.0;
        }
    }

    /// The tab's sheet, its title and the line beside it.
    fn sheet(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        title: &str,
        line: &str,
    ) {
        let panel = [48.0, 104.0, 1184.0, 516.0];
        f.fill(atlas, batch, panel, SHEET);
        f.outline(atlas, batch, panel, 2.0, rgba(0xe0, 0x6b, 0xff, 102));
        f.text(atlas, batch, title, 76.0, 128.0, 24.0, TEXT);
        let x = 76.0 + f.text_w(atlas, title, 24.0) + 24.0;
        f.text(atlas, batch, line, x, 134.0, 14.0, MUTED);
    }

    /// PREV and NEXT under the rows, when there is more than one page.
    fn pager(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
        page: usize,
        len: usize,
    ) {
        let pages = len.div_ceil(ROWS);
        if pages <= 1 {
            return;
        }
        let label = format!("PAGE {} OF {pages}", page + 1);
        f.text(atlas, batch, &label, 560.0, 586.0, 13.0, MUTED);
        for (hit, label, x) in [
            (Hit::PrevPage, "< PREV", 420.0),
            (Hit::NextPage, "NEXT >", 720.0),
        ] {
            self.button(
                f,
                atlas,
                batch,
                cursor,
                hit,
                label,
                [x, 578.0, 120.0, 30.0],
                ButtonStyle::Outline,
            );
        }
    }

    fn instances_tab(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
    ) {
        self.sheet(
            f,
            atlas,
            batch,
            "INSTANCES",
            "Each has its own mods, worlds, resource packs and shader packs.",
        );
        self.button(
            f,
            atlas,
            batch,
            cursor,
            Hit::NewInstance,
            "+ NEW INSTANCE",
            [944.0, 120.0, 260.0, 36.0],
            ButtonStyle::Solid,
        );
        let mut y = 172.0;
        if let Some(note) = self.note.borrow().as_deref() {
            f.text(atlas, batch, note, 76.0, y, 13.0, SUN);
        }
        y += 28.0;
        let list = self.instances.borrow();
        let first = self.page.get() * ROWS;
        for (i, instance) in list.iter().enumerate().skip(first).take(ROWS) {
            let row = [76.0, y, 1128.0, 64.0];
            let [x, _, w, _] = row;
            f.fill(atlas, batch, row, PANEL);
            if instance.selected {
                f.outline(atlas, batch, row, 2.0, CYAN);
            }
            f.text(atlas, batch, &instance.name, x + 20.0, y + 12.0, 17.0, TEXT);
            let detail = format!(
                "{} mod{} · {} world{}",
                instance.mods,
                if instance.mods == 1 { "" } else { "s" },
                instance.worlds,
                if instance.worlds == 1 { "" } else { "s" },
            );
            f.text(atlas, batch, &detail, x + 20.0, y + 38.0, 13.0, MUTED);
            if instance.selected {
                f.text(
                    atlas,
                    batch,
                    "SELECTED",
                    x + w - 320.0,
                    y + 25.0,
                    14.0,
                    CYAN,
                );
            } else {
                let launch = [x + w - 340.0, y + 14.0, 150.0, 36.0];
                self.button(
                    f,
                    atlas,
                    batch,
                    cursor,
                    Hit::Select(i),
                    "SELECT",
                    launch,
                    ButtonStyle::Solid,
                );
            }
            if instance.name != instances::MAIN {
                let label = if self.confirm_delete.get() == Some(i) {
                    "SURE? PRESS AGAIN"
                } else {
                    "DELETE"
                };
                let rect = [x + w - 176.0, y + 14.0, 160.0, 36.0];
                self.button(
                    f,
                    atlas,
                    batch,
                    cursor,
                    Hit::Delete(i),
                    label,
                    rect,
                    ButtonStyle::Danger,
                );
            }
            y += 72.0;
        }
        self.pager(f, atlas, batch, cursor, self.page.get(), list.len());
    }

    fn browse_tab(
        &self,
        f: &mut Frame,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        cursor: (f32, f32),
    ) {
        // The QR code alone, so the controller reaches only CLOSE.
        if let Some(request) = &*self.request.borrow() {
            self.request_card(f, atlas, batch, cursor, request);
            return;
        }
        let browse = self.browse.borrow();
        // The code mod question alone, so the controller reaches only its two buttons.
        if let Some(pending) = &browse.confirm {
            self.confirm_card(f, atlas, batch, cursor, pending);
            return;
        }
        let section = self.section.get();
        let line = if browse.index.is_some() {
            format!(
                "{} from the mod registry · installs into {}",
                browse.listings.len(),
                self.instance_name()
            )
        } else {
            format!("the mod registry · installs into {}", self.instance_name())
        };
        self.sheet(f, atlas, batch, "BROWSE", &line);
        self.subtabs(f, atlas, batch, cursor, &Section::BROWSE);
        let busy = browse.loading.is_some() || browse.installing.is_some();
        if !busy {
            self.button(
                f,
                atlas,
                batch,
                cursor,
                Hit::Reload,
                "RELOAD",
                [1054.0, 120.0, 150.0, 36.0],
                ButtonStyle::Outline,
            );
        }
        let mut y = 212.0;
        // Always there, above any status: a native mod needs a new Sunset build.
        if section == Section::Native {
            for l in [
                "Native mods have to be built into Sunset. INSTALL shows a QR code: send the",
                "request from your phone, then install the new build (about an hour).",
            ] {
                f.text(atlas, batch, l, 76.0, y, 13.0, CYAN);
                y += 18.0;
            }
        }
        if let Some((status, failed)) = &browse.status {
            for l in f.wrap(atlas, status, 13.0, 760.0, 2) {
                f.text(
                    atlas,
                    batch,
                    &l,
                    76.0,
                    y,
                    13.0,
                    if *failed { DUSK } else { SUN },
                );
                y += 18.0;
            }
        } else if browse.index.is_some() {
            let about = match section {
                Section::Mods => "Content and code mods. A code mod asks you before it installs.",
                Section::Native => "",
                Section::ResourcePacks => {
                    "After PLAY, turn them on in the game's options (Resource Packs)."
                }
                Section::ShaderPacks => "After PLAY, pick one in the game's video options.",
                Section::Modpacks => "",
            };
            f.text(atlas, batch, about, 76.0, y, 12.0, MUTED);
            y += 17.0;
        }
        if section == Section::Modpacks && browse.index.is_some() {
            for (i, l) in [
                "The mod registry has no modpacks yet.",
                "When it has, a modpack will install as a new instance with its mods.",
            ]
            .into_iter()
            .enumerate()
            {
                f.text(
                    atlas,
                    batch,
                    l,
                    76.0,
                    y + 20.0 + i as f32 * 28.0,
                    16.0,
                    MUTED,
                );
            }
            return;
        }
        let y = 240.0f32.max(y + 6.0);
        let installing = browse.installing.as_ref().map(|(name, _)| name.as_str());
        let row_h = ((570.0 - y) / ROWS as f32).min(76.0);
        let mut ry = y;
        for (i, l) in browse
            .listings
            .iter()
            .enumerate()
            .skip(browse.page * ROWS)
            .take(ROWS)
        {
            let row = [76.0, ry, 1128.0, row_h - 6.0];
            let [x, _, w, h] = row;
            f.fill(atlas, batch, row, PANEL);
            f.text(atlas, batch, &l.name, x + 16.0, ry + 8.0, 16.0, TEXT);
            let native = browse.native.get(i) == Some(&true);
            // What kind it is, beside the name: native mods need a new build.
            let mut mx = x + 16.0 + f.text_w(atlas, &l.name, 16.0) + 14.0;
            let tag = if native {
                Some(("Native", DUSK))
            } else if browse.code.get(i) == Some(&true) {
                Some(("Code mod", CYAN))
            } else {
                None
            };
            if let Some((tag, color)) = tag {
                let tw = f.text_w(atlas, tag, 12.0) + 16.0;
                let r = [mx, ry + 7.0, tw, 20.0];
                f.outline(atlas, batch, r, 2.0, color);
                f.text(atlas, batch, tag, mx + 8.0, ry + 11.0, 12.0, color);
                mx += tw + 12.0;
            }
            let meta = format!(
                "v{} · by {} · {} downloads",
                l.version,
                if l.authors.is_empty() {
                    "unknown".to_owned()
                } else {
                    l.authors.join(", ")
                },
                l.downloads
            );
            // Not under the button: a long name leaves the details out.
            if mx + f.text_w(atlas, &meta, 12.0) < x + w - 210.0 {
                f.text(atlas, batch, &meta, mx, ry + 10.0, 12.0, MUTED);
            }
            if let Some(summary) = f.wrap(atlas, &l.summary, 12.0, w - 240.0, 2).first() {
                f.text(atlas, batch, summary, x + 16.0, ry + 34.0, 12.0, MUTED);
            }
            let rect = [x + w - 196.0, ry + (h - 36.0) / 2.0, 180.0, 36.0];
            if native && browse.built_in.get(i) == Some(&true) {
                f.text(
                    atlas,
                    batch,
                    "BUILT IN",
                    rect[0] + 44.0,
                    rect[1] + 11.0,
                    14.0,
                    GOOD,
                );
            } else if native {
                if !busy {
                    let hit = Hit::RequestBuild(i);
                    self.button(
                        f,
                        atlas,
                        batch,
                        cursor,
                        hit,
                        "INSTALL",
                        rect,
                        ButtonStyle::Solid,
                    );
                }
            } else if installing == Some(l.name.as_str()) {
                f.text(
                    atlas,
                    batch,
                    "INSTALLING…",
                    rect[0] + 20.0,
                    rect[1] + 11.0,
                    14.0,
                    SUN,
                );
            } else if l.installed.as_deref() == Some(l.version.as_str()) {
                f.text(
                    atlas,
                    batch,
                    "INSTALLED",
                    rect[0] + 36.0,
                    rect[1] + 11.0,
                    14.0,
                    GOOD,
                );
            } else if !busy {
                let label = if l.installed.is_some() {
                    "UPDATE"
                } else {
                    "INSTALL"
                };
                self.button(
                    f,
                    atlas,
                    batch,
                    cursor,
                    Hit::Install(i),
                    label,
                    rect,
                    ButtonStyle::Solid,
                );
            }
            ry += row_h;
        }
        self.pager(f, atlas, batch, cursor, browse.page, browse.listings.len());
    }
}

#[derive(Clone, Copy)]
enum ButtonStyle {
    Solid,
    Outline,
    Danger,
}

/// The ids of the native mods built into this build, from `checks`; with `switchable`, only
/// those an instance can switch off.
fn built_ids(checks: &[ModCheck], switchable: bool) -> Vec<String> {
    checks
        .iter()
        .filter(|c| c.status == Status::BuiltIn && (!switchable || c.can_switch_built_in()))
        .map(|c| c.id.clone())
        .collect()
}

fn worker(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::warn!("Sunset launcher: {name} did not start: {e}");
    }
}

fn inside((x, y): (f32, f32), [rx, ry, rw, rh]: [f32; 4]) -> bool {
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

/// The 1280x720 design frame, scaled and centred on the screen (GUI pixels).
struct Frame {
    k: f32,
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    /// GUI pixels to screen pixels, so text lands on whole screen pixels.
    gui_scale: f32,
}

impl Frame {
    fn new(batch: &HudBatch) -> Self {
        let (w, h) = (batch.width.ceil(), batch.height.ceil());
        let k = (w / 1280.0).min(h / 720.0);
        Self {
            k,
            ox: (w - 1280.0 * k) / 2.0,
            oy: (h - 720.0 * k) / 2.0,
            w,
            h,
            gui_scale: batch.scale.max(1.0),
        }
    }
    fn rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        [
            self.ox + x * self.k,
            self.oy + y * self.k,
            w * self.k,
            h * self.k,
        ]
    }
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [self.ox + x * self.k, self.oy + y * self.k]
    }
    fn fill(&self, atlas: &HudAtlas, batch: &mut HudBatch, r: [f32; 4], color: u32) {
        let [x, y, w, h] = self.rect(r);
        batch.fill(atlas, x, y, w, h, color);
    }
    fn fill_gradient(
        &self,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        r: [f32; 4],
        top: u32,
        bottom: u32,
    ) {
        let [x, y, w, h] = self.rect(r);
        batch.fill_gradient(atlas, (x, y, w, h), top, bottom);
    }
    fn outline(
        &self,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        [x, y, w, h]: [f32; 4],
        t: f32,
        color: u32,
    ) {
        self.fill(atlas, batch, [x, y, w, t], color);
        self.fill(atlas, batch, [x, y + h - t, w, t], color);
        self.fill(atlas, batch, [x, y + t, t, h - 2.0 * t], color);
        self.fill(atlas, batch, [x + w - t, y + t, t, h - 2.0 * t], color);
    }
    /// The font's scale for a design size in px: whole screen pixels per font pixel.
    fn text_scale(&self, size: f32) -> f32 {
        let screen_px = (size * self.k * self.gui_scale / 8.0).round().max(1.0);
        screen_px / self.gui_scale
    }
    fn text_w(&self, atlas: &HudAtlas, s: &str, size: f32) -> f32 {
        HudBatch::text_width(atlas, s) * self.text_scale(size) / self.k
    }
    /// `s` with its top left at design `(x, y)`, its capitals about `size` px tall.
    fn text(
        &self,
        atlas: &HudAtlas,
        batch: &mut HudBatch,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        color: u32,
    ) {
        let [gx, gy] = self.point(x, y);
        let (gx, gy) = (
            (gx * self.gui_scale).round() / self.gui_scale,
            (gy * self.gui_scale).round() / self.gui_scale,
        );
        let start = batch.vertices.len();
        batch.text(atlas, s, gx, gy, color, false);
        let s = self.text_scale(size);
        batch.scale_since(start, gx, gy, s, s);
    }
    /// `s` cut into lines no wider than `width` design px, at most `max` (the last one ends in …).
    fn wrap(&self, atlas: &HudAtlas, s: &str, size: f32, width: f32, max: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        for word in s.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && self.text_w(atlas, &candidate, size) > width {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        if lines.len() > max {
            lines.truncate(max);
            if let Some(last) = lines.last_mut() {
                while !last.is_empty() && self.text_w(atlas, &format!("{last}…"), size) > width {
                    last.pop();
                }
                last.push('…');
            }
        }
        lines
    }

    /// The square, striped sun of the logo: solid on top, bands thinning downward (32 units).
    fn sun_logo(&self, atlas: &HudAtlas, batch: &mut HudBatch, x: f32, y: f32, size: f32) {
        let u = size / 32.0;
        for (top, h) in [
            (0.0, 14.0),
            (16.0, 4.0),
            (22.0, 3.0),
            (27.0, 2.0),
            (31.0, 1.0),
        ] {
            let t = (top + h / 2.0) / 32.0;
            self.fill(atlas, batch, [x, y + top * u, size, h * u], sun_color(t));
        }
    }

    /// The design's background: starry dusk, the striped sun on the horizon, block hills and a
    /// neon grid floor with the sun's reflection.
    fn background(&self, atlas: &HudAtlas, batch: &mut HudBatch) {
        batch.fill(atlas, 0.0, 0.0, self.w, self.h, NIGHT);
        let start = batch.vertices.len();
        let horizon = 432.0;
        self.fill_gradient(
            atlas,
            batch,
            [0.0, 0.0, 1280.0, 250.0],
            NIGHT,
            rgba(0x24, 0x06, 0x3a, 255),
        );
        self.fill_gradient(
            atlas,
            batch,
            [0.0, 250.0, 1280.0, horizon - 250.0],
            rgba(0x24, 0x06, 0x3a, 255),
            rgba(0x6a, 0x10, 0x3c, 255),
        );
        // Stars: the same scatter every frame.
        let mut seed = 0x5eed_u32;
        for _ in 0..90 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (seed >> 8) as f32 % 1280.0;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let y = (seed >> 8) as f32 % 300.0;
            let s = if seed & 7 == 0 { 3.0 } else { 2.0 };
            let alpha = 120 + (seed >> 24) as u8 % 120;
            self.fill(atlas, batch, [x, y, s, s], rgba(0xf5, 0xe9, 0xff, alpha));
        }
        // The sun, its lower bands cut by widening gaps.
        let (size, sx) = (256.0, 640.0 - 128.0);
        let sy = horizon - size + 24.0;
        let u = size / 32.0;
        for (top, h) in [
            (0.0, 14.0),
            (16.0, 4.0),
            (22.0, 3.0),
            (27.0, 2.0),
            (31.0, 1.0),
        ] {
            let t = (top + h / 2.0) / 32.0;
            let y0 = sy + top * u;
            let y1 = (y0 + h * u).min(horizon);
            if y1 > y0 {
                self.fill(atlas, batch, [sx, y0, size, y1 - y0], sun_color(t));
            }
        }
        // Block hills, left and right, in one-block steps.
        let block = 32.0;
        let left = [3, 5, 6, 6, 5, 4, 4, 3, 2, 1];
        let right = [1, 2, 2, 3, 4, 5, 5, 6, 7, 7];
        for (heights, x0) in [(&left, 0.0), (&right, 1280.0 - 10.0 * block)] {
            for (i, &n) in heights.iter().enumerate() {
                let x = x0 + i as f32 * block;
                let top = horizon - n as f32 * block;
                self.fill(
                    atlas,
                    batch,
                    [x, top, block, horizon - top],
                    rgba(0x1c, 0x07, 0x3a, 255),
                );
                self.fill(atlas, batch, [x, top, block, 2.0], CYAN);
                for j in 1..n {
                    let y = top + j as f32 * block;
                    self.fill(atlas, batch, [x, y, block, 1.0], rgba(0x4f, 0xd8, 0xff, 60));
                }
                self.fill(
                    atlas,
                    batch,
                    [x, top, 1.0, horizon - top],
                    rgba(0x4f, 0xd8, 0xff, 60),
                );
            }
        }
        // The floor and its grid.
        self.fill(atlas, batch, [0.0, horizon, 1280.0, 720.0 - horizon], NIGHT);
        self.fill(atlas, batch, [0.0, horizon, 1280.0, 2.0], NEON);
        for i in 1..14 {
            let d = (i * i) as f32 * 1.6;
            let y = horizon + d;
            if y > 720.0 {
                break;
            }
            let alpha = (60.0 + d * 0.9).min(220.0) as u8;
            self.fill(
                atlas,
                batch,
                [0.0, y, 1280.0, 2.0],
                rgba(0xe0, 0x6b, 0xff, alpha),
            );
        }
        for i in -12..=12 {
            let bottom = 640.0 + i as f32 * 150.0;
            let top = 640.0 + i as f32 * 14.0;
            let quad = [
                self.point(top - 0.5, horizon),
                self.point(top + 0.5, horizon),
                self.point(bottom + 1.5, 720.0),
                self.point(bottom - 1.5, 720.0),
            ];
            batch.fill_quad(atlas, quad, rgba(0xe0, 0x6b, 0xff, 150));
        }
        // The sun's reflection: short bars fading under it.
        for i in 0..6 {
            let y = horizon + 10.0 + i as f32 * 14.0;
            let w = 220.0 - i as f32 * 30.0;
            let alpha = 140 - i * 20;
            self.fill(
                atlas,
                batch,
                [640.0 - w / 2.0, y, w, 4.0],
                rgba(0xff, 0x8a, 0x4c, alpha as u8),
            );
        }
        // Nothing past the frame (a screen of another shape shows night there).
        let [x0, y0] = self.point(0.0, 0.0);
        let [x1, y1] = self.point(1280.0, 720.0);
        batch.clip_since(start, x0, y0, x1, y1);
    }
}

/// The sun's colour at `t` (0 top, 1 bottom): sun yellow, orange, then dusk.
fn sun_color(t: f32) -> u32 {
    let stops = [
        (0.0, (0xff, 0xe4, 0x5c)),
        (0.5, (0xff, 0xa6, 0x2b)),
        (1.0, (0xff, 0x3d, 0x6e)),
    ];
    let t = t.clamp(0.0, 1.0);
    let (a, b) = if t < 0.5 {
        (stops[0], stops[1])
    } else {
        (stops[1], stops[2])
    };
    let f = (t - a.0) / (b.0 - a.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    rgba(mix(a.1.0, b.1.0), mix(a.1.1, b.1.1), mix(a.1.2, b.1.2), 255)
}
