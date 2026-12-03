//! Tray icon: shows the status by colour, toggles suppression on left click, menu on right click.

use crate::audio::{self, Engine};
use crate::autostart;
use crate::config::{self, Config};
use crate::log;
use std::error::Error;
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::process::Command;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage,
};

/// How often the tray checks the audio threads for errors.
const STATUS_POLL_MS: u32 = 500;
/// While something is wrong (e.g. the headset is unplugged), how often to try starting again.
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
const ICON_SIZE: u32 = 32;
const SETTINGS_EDITOR: &str = "notepad.exe";
const DEFAULT_MIC_LABEL: &str = "Windows varsayılanı";
/// Windows cuts tray tooltips at 128 characters.
const TOOLTIP_MAX_CHARS: usize = 120;

const COLOR_ON: [u8; 3] = [0x2E, 0xA0, 0x43];
const COLOR_OFF: [u8; 3] = [0xD2, 0x99, 0x22];
const COLOR_ERROR: [u8; 3] = [0xDA, 0x36, 0x33];

#[derive(Clone, PartialEq)]
enum Status {
    On(String),
    Off(String),
    Error(String),
}

impl Status {
    fn color(&self) -> [u8; 3] {
        match self {
            Status::On(_) => COLOR_ON,
            Status::Off(_) => COLOR_OFF,
            Status::Error(_) => COLOR_ERROR,
        }
    }

    fn text(&self) -> String {
        match self {
            Status::On(mic) => format!("Usul: açık\n{mic}"),
            Status::Off(mic) => format!("Usul: kapalı, ses temizlenmeden geçiyor\n{mic}"),
            Status::Error(reason) => format!("Usul: sorun var, yeniden deneniyor\n{reason}"),
        }
    }

    fn tooltip(&self) -> String {
        self.text().chars().take(TOOLTIP_MAX_CHARS).collect()
    }
}

/// A microphone choice in the menu. An empty name means the Windows default microphone.
struct MicChoice {
    item: CheckMenuItem,
    name: String,
}

struct App {
    tray: TrayIcon,
    toggle: CheckMenuItem,
    mic_menu: Submenu,
    autostart: CheckMenuItem,
    mics: Vec<MicChoice>,
    /// The microphone names and the selection the menu was last built from; `None` forces a rebuild.
    mic_menu_state: Option<(Vec<String>, String)>,
    restart_id: MenuId,
    settings_id: MenuId,
    log_id: MenuId,
    quit_id: MenuId,
    denoise: Arc<AtomicBool>,
    engine: Result<Engine, String>,
    last_start: Instant,
    shown: Option<Status>,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let toggle = CheckMenuItem::new("Gürültü bastırma", true, true, None);
    let mic_menu = Submenu::new("Mikrofon", true);
    let autostart = CheckMenuItem::new(
        "Windows açılışında başlat",
        true,
        autostart::is_enabled(),
        None,
    );
    let restart = MenuItem::new("Yeniden başlat", true, None);
    let settings = MenuItem::new("Ayarları aç", true, None);
    let log_item = MenuItem::new("Günlüğü aç", true, None);
    let quit = MenuItem::new("Çıkış", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &toggle,
        &mic_menu,
        &PredefinedMenuItem::separator(),
        &autostart,
        &restart,
        &settings,
        &log_item,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let denoise = Arc::new(AtomicBool::new(true));
    let mut app = App {
        tray,
        restart_id: restart.id().clone(),
        settings_id: settings.id().clone(),
        log_id: log_item.id().clone(),
        quit_id: quit.id().clone(),
        toggle,
        mic_menu,
        autostart,
        mics: Vec::new(),
        mic_menu_state: None,
        engine: start_engine(&denoise),
        last_start: Instant::now(),
        denoise,
        shown: None,
    };
    app.rebuild_mic_menu();
    app.refresh();

    // SAFETY: a thread timer with no window posts WM_TIMER to this thread's queue, which keeps
    // the loop below waking up to check on the audio threads.
    unsafe { SetTimer(ptr::null_mut(), 0, STATUS_POLL_MS, None) };
    let mut msg = MaybeUninit::<MSG>::zeroed();
    // SAFETY: standard Win32 message loop on the thread that owns the tray icon.
    while unsafe { GetMessageW(msg.as_mut_ptr(), ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(msg.as_ptr());
            DispatchMessageW(msg.as_ptr());
        }
        if !app.handle_events() {
            break;
        }
    }
    Ok(())
}

impl App {
    /// Handles pending clicks and menu choices; returns false when the user quits.
    fn handle_events(&mut self) -> bool {
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                self.set_denoise(!self.denoise.load(Ordering::Relaxed));
            }
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == *self.toggle.id() {
                self.set_denoise(self.toggle.is_checked());
            } else if event.id == *self.autostart.id() {
                self.set_autostart(self.autostart.is_checked());
            } else if event.id == self.restart_id {
                self.restart();
            } else if let Some(name) = self.mic_named_by(&event.id) {
                self.choose_mic(name);
            } else if event.id == self.settings_id {
                open_settings();
            } else if event.id == self.log_id {
                open_log();
            } else if event.id == self.quit_id {
                return false;
            }
        }

        if let Ok(engine) = &self.engine
            && let Some(reason) = engine.failure()
        {
            self.engine = Err(reason);
        }
        if self.engine.is_err() && self.last_start.elapsed() >= RETRY_INTERVAL {
            self.restart();
        }
        self.refresh();
        true
    }

    /// Reopens the devices with the current settings and refreshes the microphone list.
    fn restart(&mut self) {
        self.engine = Err(String::new()); // release the devices before reopening them
        self.engine = start_engine(&self.denoise);
        self.last_start = Instant::now();
        self.rebuild_mic_menu();
    }

    fn mic_named_by(&self, id: &MenuId) -> Option<String> {
        self.mics
            .iter()
            .find(|mic| mic.item.id() == id)
            .map(|mic| mic.name.clone())
    }

    fn choose_mic(&mut self, name: String) {
        match Config::load_or_create() {
            Ok(mut config) => {
                config.input_device = name;
                if let Err(err) = config.save() {
                    self.engine = Err(format!("Ayar dosyası kaydedilemedi: {err}"));
                    return;
                }
                // Clicking flips the item's tick by itself, so the menu is always redrawn.
                self.mic_menu_state = None;
                self.restart();
            }
            Err(err) => self.engine = Err(format!("Ayar dosyası okunamadı: {err}")),
        }
    }

    /// Lists the microphones that are plugged in now and ticks the one in the settings.
    /// Left alone when nothing changed, so retries do not disturb a menu the user has open.
    fn rebuild_mic_menu(&mut self) {
        let selected = Config::load_or_create()
            .map(|config| config.input_device)
            .unwrap_or_default();
        let state = (audio::microphones(), selected);
        if self.mic_menu_state.as_ref() == Some(&state) {
            return;
        }
        for mic in self.mics.drain(..) {
            let _ = self.mic_menu.remove(&mic.item);
        }
        // Index 0 is the Windows default, then the microphones in list order.
        let ticked = if state.1.is_empty() {
            Some(0)
        } else {
            audio::matching_name(&state.0, &state.1).map(|index| index + 1)
        };
        let names = std::iter::once(String::new()).chain(state.0.iter().cloned());
        for (index, name) in names.enumerate() {
            let label = if name.is_empty() {
                DEFAULT_MIC_LABEL
            } else {
                &name
            };
            let item = CheckMenuItem::new(label, true, ticked == Some(index), None);
            let _ = self.mic_menu.append(&item);
            self.mics.push(MicChoice { item, name });
        }
        self.mic_menu_state = Some(state);
    }

    /// Clicking has already flipped the tick; it is put back if Windows refuses the change.
    fn set_autostart(&self, on: bool) {
        if let Err(err) = autostart::set(on) {
            log::write(&format!("start with Windows could not be changed: {err}"));
            self.autostart.set_checked(!on);
        }
    }

    fn set_denoise(&self, on: bool) {
        self.denoise.store(on, Ordering::Relaxed);
        self.toggle.set_checked(on);
    }

    fn status(&self) -> Status {
        match &self.engine {
            Err(reason) => Status::Error(reason.clone()),
            Ok(engine) if self.denoise.load(Ordering::Relaxed) => {
                Status::On(engine.input_name.clone())
            }
            Ok(engine) => Status::Off(engine.input_name.clone()),
        }
    }

    /// Redraws the icon and tooltip only when the status changed.
    fn refresh(&mut self) {
        let status = self.status();
        if self.shown.as_ref() == Some(&status) {
            return;
        }
        let _ = self.tray.set_icon(Some(dot_icon(status.color())));
        let _ = self.tray.set_tooltip(Some(status.tooltip()));
        log::write(&status.text().replace('\n', " | "));
        self.shown = Some(status);
    }
}

fn start_engine(denoise: &Arc<AtomicBool>) -> Result<Engine, String> {
    let config =
        Config::load_or_create().map_err(|err| format!("Ayar dosyası okunamadı: {err}"))?;
    Engine::start(&config, Arc::clone(denoise)).map_err(|err| err.to_string())
}

fn open_settings() {
    if let Ok(path) = config::path() {
        let _ = Config::load_or_create(); // make sure there is a file to open
        let _ = Command::new(SETTINGS_EDITOR).arg::<PathBuf>(path).spawn();
    }
}

fn open_log() {
    if let Ok(path) = log::path() {
        let _ = Command::new(SETTINGS_EDITOR).arg::<PathBuf>(path).spawn();
    }
}

/// A filled, anti-aliased circle in the given colour.
fn dot_icon([red, green, blue]: [u8; 3]) -> Icon {
    let center = ICON_SIZE as f32 / 2.0;
    let radius = center - 2.0;
    let mut rgba = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let distance =
                ((x as f32 + 0.5 - center).powi(2) + (y as f32 + 0.5 - center).powi(2)).sqrt();
            let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[red, green, blue, (coverage * 255.0) as u8]);
        }
    }
    Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE).expect("icon buffer matches its size")
}
