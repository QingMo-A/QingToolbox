#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod engine;
mod library;
mod lyrics;
mod media;
mod music;
mod stream;
mod thumbnail;
mod transport;
use library::{Entry, Scan, FORMATS};
use media::Files;
use std::{path::PathBuf, sync::Mutex};
use tauri::{Emitter, Manager, State};

type Pending = Mutex<Vec<PathBuf>>;

mod background;

fn enqueue(app: &tauri::AppHandle, paths: Vec<PathBuf>) {
    let home = paths.is_empty();
    let queue = app.state::<Pending>();
    let mut pending = queue.lock().unwrap();
    if home {
        pending.clear();
    } else {
        pending.extend(paths);
    }
    drop(pending);
    if let Some(w) = app.get_webview_window("main") {
        if home {
            // Only restore a minimized window after the WebView has removed
            // the previous gallery and the native video surface is hidden.
            let _ = w.emit("go-home", ());
            return;
        }
        let _ = w.unminimize();
        background::hide_tray(app);
        let _ = w.show();
        let _ = w.set_focus();
        let _ = w.emit("open-files", ());
    }
}

#[tauri::command]
fn reveal_home(window: tauri::WebviewWindow) {
    background::hide_tray(window.app_handle());
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
async fn library(
    files: State<'_, Files>,
    roots: Option<Vec<PathBuf>>,
    workshop: bool,
) -> Result<Scan, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        let roots = roots.unwrap_or_else(library::steam_roots);
        library::scan(roots, workshop)
    })
    .await
    .map_err(|e| e.to_string())?;
    files.remember(&result.items);
    Ok(result)
}
#[tauri::command]
async fn pick(directory: bool) -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let d = rfd::FileDialog::new();
        if directory {
            d.pick_folders()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|p| library::canonical(&p))
                .collect()
        } else {
            let ext: Vec<_> = FORMATS
                .iter()
                .flat_map(|(_, s)| s.split_ascii_whitespace())
                .collect();
            let mut picker = d.add_filter("媒体文件", &ext);
            for ((_, list), label) in FORMATS.iter().zip(["视频", "音频", "图片"]) {
                picker =
                    picker.add_filter(label, &list.split_ascii_whitespace().collect::<Vec<_>>());
            }
            picker.pick_files().unwrap_or_default()
        }
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
async fn resolve(
    files: State<'_, Files>,
    queue: State<'_, Pending>,
    paths: Option<Vec<PathBuf>>,
) -> Result<Vec<Entry>, String> {
    let paths = paths.unwrap_or_else(|| std::mem::take(&mut *queue.lock().unwrap()));
    let items = tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .filter_map(|p| Entry::new(p))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;
    files.remember(&items);
    Ok(items)
}
#[tauri::command]
fn sources(files: State<'_, Files>, paths: Vec<PathBuf>) -> Vec<Option<usize>> {
    paths.iter().map(|p| files.id(p)).collect()
}
#[tauri::command]
fn defaults() -> Result<(), String> {
    open_uri("ms-settings:defaultapps?registeredAppUser=QingPlayer")
}

#[tauri::command]
fn music_page(id: u64) -> Result<(), String> {
    open_uri(&format!("https://music.163.com/#/song?id={id}"))
}

fn open_uri(target: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let uri: Vec<u16> = target
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let status = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            uri.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if status as usize > 32 {
        Ok(())
    } else {
        Err("系统无法打开此页面".into())
    }
}

fn main() {
    let thumbs = thumbnail::worker();
    tauri::Builder::default()
        .setup(|app| {
            let window = app.get_webview_window("main").unwrap();
            background::install(&window);
            app.manage(engine::Engine::create(
                window.hwnd()?.0 as usize,
                app.handle(),
            )?);
            Ok(())
        })
        .manage(Files::default())
        .manage(music::Transfers::default())
        .manage(Mutex::new(
            std::env::args_os()
                .skip(1)
                .map(PathBuf::from)
                .collect::<Vec<_>>(),
        ))
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            enqueue(app, args.into_iter().skip(1).map(PathBuf::from).collect())
        }))
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                if !background::quitting()
                    && !(w.state::<engine::Engine>().playing_audio() && background::minimize(w))
                {
                    background::shutdown(w.app_handle());
                }
            }
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = e {
                enqueue(w.app_handle(), paths.clone());
            }
        })
        .register_asynchronous_uri_scheme_protocol("qingmedia", move |ctx, req, responder| {
            let resource = req.uri().path().trim_start_matches('/');
            let thumb = resource.strip_prefix("thumb-");
            let path = thumb
                .unwrap_or(resource)
                .parse()
                .ok()
                .and_then(|id| ctx.app_handle().state::<Files>().get(id));
            if thumb.is_some() {
                if let Some(file) = path {
                    thumbnail::submit(&thumbs, file, responder);
                } else {
                    responder.respond(
                        tauri::http::Response::builder()
                            .status(404)
                            .body(Vec::<u8>::new())
                            .unwrap(),
                    );
                }
                return;
            }
            tauri::async_runtime::spawn_blocking(move || {
                let res = path
                    .and_then(|p| media::response(&p, req))
                    .unwrap_or_else(|| {
                        tauri::http::Response::builder()
                            .status(404)
                            .body(Vec::new())
                            .unwrap()
                    });
                responder.respond(res);
            });
        })
        .register_asynchronous_uri_scheme_protocol("qingfont", |_, req, responder| {
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(appearance::font(req.uri().path()));
            });
        })
        .invoke_handler(tauri::generate_handler![
            appearance::toolbox_style,
            background::quit_player,
            music::music_source,
            music_page,
            music::lx_request,
            music::music_fetch,
            music::music_cancel,
            music::music_folder,
            music::clear_music_cache,
            reveal_home,
            lyrics::lyrics,
            lyrics::music_lyrics,
            library,
            pick,
            resolve,
            sources,
            defaults,
            engine::control,
            engine::tuning::playback_tracks,
            engine::tuning::subtitle_files,
            engine::tuning::set_picture,
            engine::tuning::set_track,
            engine::decode_info,
            engine::status,
            engine::place
        ])
        .run(tauri::generate_context!())
        .expect("Qing Player failed to start");
}
