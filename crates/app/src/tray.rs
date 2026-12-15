use std::sync::{Arc, Mutex};

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::Language;
use crate::icon::build_tray_icon;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TrayCommand {
    OpenWindow,
    ToggleMuteMic,
    ToggleMuteVirtual,
    QuitApp,
}

/// Pengelola System Tray Rizuka:
/// Open/Buka, Mute Mic, Mute Virtual Mic, Quit/Keluar.
pub struct TrayService {
    _tray_icon: TrayIcon,
    open_item: MenuItem,
    mute_mic_item: CheckMenuItem,
    mute_virt_item: CheckMenuItem,
    quit_item: MenuItem,
    queue: Arc<Mutex<Vec<TrayCommand>>>,
    last_mic_muted: bool,
    last_virt_muted: bool,
    last_lang: Language,
}

impl TrayService {
    pub fn start(
        egui_ctx: egui::Context,
        initial_mic_muted: bool,
        initial_virt_muted: bool,
        initial_lang: Language,
    ) -> Result<Self, String> {
        let queue: Arc<Mutex<Vec<TrayCommand>>> = Arc::new(Mutex::new(Vec::new()));

        let open_id = MenuId::new("rizuka_open");
        let mute_mic_id = MenuId::new("rizuka_mute_mic");
        let mute_virt_id = MenuId::new("rizuka_mute_virt");
        let quit_id = MenuId::new("rizuka_quit");

        let open_item =
            MenuItem::with_id(open_id.clone(), initial_lang.t("Open", "Buka"), true, None);
        let mute_mic_item = CheckMenuItem::with_id(
            mute_mic_id.clone(),
            "Mute Mic",
            true,
            initial_mic_muted,
            None,
        );
        let mute_virt_item = CheckMenuItem::with_id(
            mute_virt_id.clone(),
            initial_lang.t("Mute Virtual Mic", "Mute Mic Virtual"),
            true,
            initial_virt_muted,
            None,
        );
        let quit_item =
            MenuItem::with_id(quit_id.clone(), initial_lang.t("Quit", "Keluar"), true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &open_item,
            &PredefinedMenuItem::separator(),
            &mute_mic_item,
            &mute_virt_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])
        .map_err(|e| format!("Failed to build tray menu: {e}"))?;

        let icon = build_tray_icon()?;
        let tray_icon = TrayIconBuilder::new()
            .with_tooltip("Rizuka — Audio Mixer & Voice Changer")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_icon(icon)
            .build()
            .map_err(|e| format!("Failed to create System Tray icon: {e}"))?;

        let q_menu = Arc::clone(&queue);
        let ctx_menu = egui_ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let cmd = if ev.id == open_id {
                Some(TrayCommand::OpenWindow)
            } else if ev.id == mute_mic_id {
                Some(TrayCommand::ToggleMuteMic)
            } else if ev.id == mute_virt_id {
                Some(TrayCommand::ToggleMuteVirtual)
            } else if ev.id == quit_id {
                Some(TrayCommand::QuitApp)
            } else {
                None
            };
            if let Some(c) = cmd {
                if let Ok(mut guard) = q_menu.lock() {
                    guard.push(c);
                }
                ctx_menu.request_repaint();
            }
        })));

        let q_tray = Arc::clone(&queue);
        let ctx_tray = egui_ctx;
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            let open = matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if open {
                if let Ok(mut guard) = q_tray.lock() {
                    guard.push(TrayCommand::OpenWindow);
                }
                ctx_tray.request_repaint();
            }
        }));

        Ok(Self {
            _tray_icon: tray_icon,
            open_item,
            mute_mic_item,
            mute_virt_item,
            quit_item,
            queue,
            last_mic_muted: initial_mic_muted,
            last_virt_muted: initial_virt_muted,
            last_lang: initial_lang,
        })
    }

    pub fn drain_commands(&self) -> Vec<TrayCommand> {
        if let Ok(mut guard) = self.queue.lock() {
            guard.drain(..).collect()
        } else {
            Vec::new()
        }
    }

    pub fn sync_checks(&mut self, mic_muted: bool, virt_muted: bool) {
        if mic_muted != self.last_mic_muted {
            self.mute_mic_item.set_checked(mic_muted);
            self.last_mic_muted = mic_muted;
        }
        if virt_muted != self.last_virt_muted {
            self.mute_virt_item.set_checked(virt_muted);
            self.last_virt_muted = virt_muted;
        }
    }

    pub fn sync_language(&mut self, lang: Language) {
        if lang != self.last_lang {
            self.open_item.set_text(lang.t("Open", "Buka"));
            self.mute_virt_item
                .set_text(lang.t("Mute Virtual Mic", "Mute Mic Virtual"));
            self.quit_item.set_text(lang.t("Quit", "Keluar"));
            self.last_lang = lang;
        }
    }
}
