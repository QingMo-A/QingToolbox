#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod engine;
mod library;
mod media;
mod thumbnail;
use library::{Entry, Scan, FORMATS};
use media::Files;
use std::{path::PathBuf, sync::Mutex};
use tauri::{Emitter, Manager, State};

type Pending = Mutex<Vec<PathBuf>>;

fn enqueue(app: &tauri::AppHandle, paths: Vec<PathBuf>) {
    app.state::<Pending>().lock().unwrap().extend(paths);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = w.emit("open-files", ());
    }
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
            d.add_filter("媒体文件", &ext)
                .pick_files()
                .unwrap_or_default()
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
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let uri: Vec<u16> = "ms-settings:defaultapps?registeredAppUser=QingPlayer"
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
        Err("无法打开默认应用设置".into())
    }
}

fn main() {
    let thumbs = thumbnail::worker();
    tauri::Builder::default()
        .setup(|app| {
            let window = app.get_webview_window("main").unwrap();
            app.manage(engine::Engine::create(window.hwnd()?.0 as usize)?);
            Ok(())
        })
        .manage(Files::default())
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
            library,
            pick,
            resolve,
            sources,
            defaults,
            engine::control,
            engine::status,
            engine::place
        ])
        .run(tauri::generate_context!())
        .expect("Qing Player failed to start");
}
