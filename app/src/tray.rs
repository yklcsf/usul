//! Tray icon: shows the status by colour, toggles suppression on left click, menu on right click.

use crate::audio::Engine;
use crate::config::{self, Config};
use std::error::Error;
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::process::Command;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage,
};

/// How often the tray checks the audio threads for errors.
const STATUS_POLL_MS: u32 = 500;
const ICON_SIZE: u32 = 32;
const SETTINGS_EDITOR: &str = "notepad.exe";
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

    fn tooltip(&self) -> String {
        let text = match self {
            Status::On(mic) => format!("Usul: açık\n{mic}"),
            Status::Off(mic) => format!("Usul: kapalı, ses temizlenmeden geçiyor\n{mic}"),
            Status::Error(reason) => format!("Usul: sorun var\n{reason}"),
        };
        text.chars().take(TOOLTIP_MAX_CHARS).collect()
    }
}

struct App {
    tray: TrayIcon,
    toggle: CheckMenuItem,
    restart_id: MenuId,
    settings_id: MenuId,
    quit_id: MenuId,
    denoise: Arc<AtomicBool>,
    engine: Result<Engine, String>,
    shown: Option<Status>,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let toggle = CheckMenuItem::new("Gürültü bastırma", true, true, None);
    let restart = MenuItem::new("Yeniden başlat", true, None);
    let settings = MenuItem::new("Ayarları aç", true, None);
    let quit = MenuItem::new("Çıkış", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &toggle,
        &PredefinedMenuItem::separator(),
        &restart,
        &settings,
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
        quit_id: quit.id().clone(),
        toggle,
        engine: start_engine(&denoise),
        denoise,
        shown: None,
    };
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
            } else if event.id == self.restart_id {
                self.engine = Err(String::new()); // release the devices before reopening them
                self.engine = start_engine(&self.denoise);
            } else if event.id == self.settings_id {
                open_settings();
            } else if event.id == self.quit_id {
                return false;
            }
        }

        if let Ok(engine) = &self.engine
            && let Some(reason) = engine.failure()
        {
            self.engine = Err(reason);
        }
        self.refresh();
        true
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
