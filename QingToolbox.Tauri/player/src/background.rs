use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewWindow, Window,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetPropW, RegisterWindowMessageW, RemovePropW, SetPropW, WM_NCDESTROY,
        },
    },
};

const TRAY: &str = "background-audio";
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
static EXITING: AtomicBool = AtomicBool::new(false);
static UPDATE: AtomicU32 = AtomicU32::new(0);

pub fn quitting() -> bool {
    EXITING.load(Ordering::Acquire)
}

// All real exits converge here, including updates while playing in the tray.
pub fn shutdown(app: &AppHandle) {
    if EXITING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = app.emit_to("main", "player-shutdown", ());
    app.state::<crate::music::Transfers>().cancel_all();
    let handle = app.clone();
    std::thread::spawn(move || {
        handle.state::<crate::engine::Engine>().shutdown();
        let main = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            drop(main.remove_tray_by_id(TRAY));
            main.exit(0);
        });
    });
}

#[tauri::command]
pub fn quit_player(app: AppHandle) {
    shutdown(&app);
}

pub fn hide_tray(app: &AppHandle) {
    if let Some(icon) = app.tray_by_id(TRAY) {
        let _ = icon.set_visible(false);
    }
}

pub fn minimize(window: &Window) -> bool {
    let app = window.app_handle();
    let Some(icon) = app.tray_by_id(TRAY) else {
        return false;
    };
    if icon.set_visible(true).is_err() {
        return false;
    }
    if window.hide().is_err() {
        hide_tray(app);
        return false;
    }
    true
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = MenuBuilder::new(app)
        .text("home", "打开青影")
        .separator()
        .text("quit", "停止播放并退出青影")
        .build()?;
    let Some(icon) = app.default_window_icon() else {
        return Ok(());
    };
    TrayIconBuilder::with_id(TRAY)
        .icon(icon.clone())
        .tooltip("青影 · 后台音频")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "home" => super::enqueue(app, vec![]),
            "quit" => shutdown(app),
            _ => {}
        })
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                super::enqueue(icon.app_handle(), vec![]);
            }
        })
        .build(app)?
        .set_visible(false)
}

// Accept just a parameterless "home" message on our own audio window.
unsafe extern "system" fn home_proc(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    let key = windows_sys::w!("QingPlayer.Audio.v1");
    if msg != 0 && msg == UPDATE.load(Ordering::Relaxed) && wp == 0 && lp == 0 {
        shutdown(&*(data as *const AppHandle));
        return 0;
    }
    if msg as usize == id && !GetPropW(hwnd, key).is_null() {
        let _ = (&*(data as *const AppHandle)).emit_to("main", "go-home", ());
        return 0;
    }
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, windows_sys::w!("QingPlayer.Upgrade.v1"));
        RemovePropW(hwnd, key);
        RemoveWindowSubclass(hwnd, Some(home_proc), id);
        drop(Box::from_raw(data as *mut AppHandle));
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub fn install(window: &WebviewWindow) {
    if let Err(e) = tray(window.app_handle()) {
        eprintln!("Background tray unavailable: {e}");
    }
    let Ok(hwnd) = window.hwnd() else { return };
    unsafe {
        let msg = RegisterWindowMessageW(windows_sys::w!("QingPlayer.RevealHome.v1"));
        let data = Box::into_raw(Box::new(window.app_handle().clone()));
        if msg == 0 || SetWindowSubclass(hwnd.0, Some(home_proc), msg as usize, data as usize) == 0
        {
            drop(Box::from_raw(data));
        } else {
            let update = RegisterWindowMessageW(windows_sys::w!("QingPlayer.Upgrade.v1"));
            if update != 0 {
                UPDATE.store(update, Ordering::Relaxed);
                SetPropW(hwnd.0, windows_sys::w!("QingPlayer.Upgrade.v1"), hwnd.0);
            }
        }
    }
}
