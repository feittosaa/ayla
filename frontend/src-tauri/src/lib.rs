// Funções de serviço recebem o núcleo, as preferências, o canal e o cancelamento juntos, e alguns
// resultados são tuplas aninhadas de banco: o estilo do projeto aceita os dois (clippy, 12/12/2026).
#![allow(clippy::too_many_arguments, clippy::type_complexity)]
#[macro_use]
mod commands;
mod core;
mod desktop;
mod seletor;
use core::services::Core;
use std::io;
use std::sync::Mutex;
use tauri::Manager;

/// O WebKitGTK nega mídia por padrão. Libera só áudio (microfone), pedido pela
/// própria interface da Ayla após clique; câmera e outras permissões seguem negadas.
#[cfg(target_os = "linux")]
fn allow_microphone(app: &tauri::App) {
    use webkit2gtk::{glib::Cast, PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(|webview| {
        let view = webview.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_media_stream(true);
        }
        view.connect_permission_request(|_, request| {
            match request.downcast_ref::<UserMediaPermissionRequest>() {
                Some(media) if media.is_for_audio_device() && !media.is_for_video_device() => request.allow(),
                _ => request.deny(),
            }
            true
        });
    });
}
#[cfg(not(target_os = "linux"))]
fn allow_microphone(_: &tauri::App) {}

/// `ayla --instalar-moneta`: baixa a Moneta junto da Ayla (opção do `install.sh`), sem abrir janela.
fn install_organ_cli() -> Option<i32> {
    if std::env::args().nth(1).as_deref() != Some("--instalar-moneta") {
        return None;
    }
    let organ = core::organs::Organ::moneta(&desktop::data_root());
    Some(match organ.install(&|step| println!("{step}…")) {
        Ok(()) => { println!("Moneta {} pronta. Ela aparece na lateral da Ayla.", organ.manifest.tag); 0 }
        Err(error) => { eprintln!("{error}"); 1 }
    })
}

/// Janelas abertas quando a Ayla foi encerrada por sinal (lido por quem a reinicia).
const OPEN_WINDOWS: &str = "janelas-abertas.json";

/// Anota as janelas abertas (ex.: a Athena separada) e onde estão, para a próxima abertura
/// (reinício pelo botão, instalação ou fim da sessão) reabri-las no lugar; o arquivo some ao abrir.
pub fn remember_windows(app: &tauri::AppHandle) {
    let open: Vec<&str> = ["main", desktop::ATHENA_WINDOW].into_iter()
        .filter(|label| app.get_webview_window(label).is_some_and(|w| w.is_visible().unwrap_or(false))).collect();
    let saved = serde_json::json!({"windows": open, "places": desktop::window_places()});
    if let Some(core) = app.try_state::<Core>() {
        let _ = std::fs::write(core.root.join(OPEN_WINDOWS), saved.to_string());
    }
}

/// Navegação dentro das janelas só no próprio app e nos protocolos da Ayla. Um link de fora (num
/// PDF, numa nota, numa página do Odin) abriria o site na própria janela, com acesso à ponte do
/// núcleo; ele vai para o navegador.
fn navigation_allowed(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" | "blob" | "data" | "about" | "athena-file" | "iris-file" | "biblioteca-file" => true,
        scheme if scheme == core::organs::SCHEME => true,
        "http" | "https" => url.host_str() == Some("tauri.localhost")
            || (cfg!(debug_assertions) && matches!(url.host_str(), Some("localhost" | "127.0.0.1")) && url.port() == Some(5173)),
        _ => false,
    }
}

fn navigation_guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("navegacao")
        .on_navigation(|webview, url| {
            if navigation_allowed(url) { return true; }
            // Janela oculta do leitor do Odin: lê páginas de resultado de fora (sem acesso ao núcleo).
            if core::leitor::e_do_leitor(webview.label()) { return url.scheme() != core::leitor::ESQUEMA; }
            if matches!(url.scheme(), "http" | "https") { let _ = core::cloud::open_url(url.as_str()); }
            false
        })
        .build()
}

pub fn run() {
    if let Some(code) = install_organ_cli() {
        std::process::exit(code);
    }
    // Ponte do servidor MCP (decisão do usuário, 12/12/2026): o cliente fala pela entrada e saída padrão.
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        std::process::exit(core::mcp::ponte(&desktop::data_root()));
    }
    let initial = desktop::Launch::from_args();
    let (instance, requests) = match desktop::register(initial, desktop::OpenRequest::from_args()) {
        Ok(Some(primary)) => primary,
        Ok(None) => return,
        Err(error) => { eprintln!("Falha ao registrar a Ayla na sessão: {error}"); return; }
    };
    let exit_code = tauri::Builder::default()
        .plugin(navigation_guard())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Camada de compatibilidade da Moneta: a página dela aparece dentro da Ayla e cada pedido
        // segue para o servidor local da Moneta com a chave de acesso, sem expô-la à página.
        .register_asynchronous_uri_scheme_protocol(core::organs::SCHEME, |context, request, responder| {
            use tauri::http::{Response, StatusCode};
            let label = context.webview_label();
            if label != "main" && label != core::organs::SEPARATE_WINDOW {
                responder.respond(Response::builder().status(StatusCode::FORBIDDEN).body(Vec::new()).unwrap_or_default());
                return;
            }
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let organ = app.state::<core::organs::Organ>();
                responder.respond(organ.forward(request).await);
            });
        })
        // Anexos das notas da Athena (imagens e PDFs), lidos da pasta de cada raiz.
        .register_asynchronous_uri_scheme_protocol("athena-file", |context, request, responder| {
            use tauri::http::{Response, StatusCode};
            if context.webview_label() != "main" {
                responder.respond(Response::builder().status(StatusCode::FORBIDDEN).body(Vec::new()).unwrap_or_default());
                return;
            }
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let response = match app.try_state::<Core>() {
                    Some(core) => core::services::athena_file(&core, &request),
                    None => Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(Vec::new()).unwrap_or_default(),
                };
                responder.respond(response);
            });
        })
        // Biblioteca da Athena: livros (EPUB) e mangás (CBZ) das fontes, por trechos.
        .register_asynchronous_uri_scheme_protocol("biblioteca-file", |context, request, responder| {
            use tauri::http::{Response, StatusCode};
            if context.webview_label() != "main" {
                responder.respond(Response::builder().status(StatusCode::FORBIDDEN).body(Vec::new()).unwrap_or_default());
                return;
            }
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let response = match app.try_state::<Core>() {
                    Some(core) => core::services::library_file(&core, &request),
                    None => Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(Vec::new()).unwrap_or_default(),
                };
                responder.respond(response);
            });
        })
        // Iris: imagens, vídeos e PDFs guardados na Ayla (anexos do chat e imagens geradas).
        .register_asynchronous_uri_scheme_protocol("iris-file", |context, request, responder| {
            use tauri::http::{Response, StatusCode};
            if context.webview_label() != "main" {
                responder.respond(Response::builder().status(StatusCode::FORBIDDEN).body(Vec::new()).unwrap_or_default());
                return;
            }
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let response = match app.try_state::<Core>() {
                    Some(core) => core::services::iris_file(&core, &request),
                    None => Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(Vec::new()).unwrap_or_default(),
                };
                responder.respond(response);
            });
        })
        .setup(move |app| {
            let directory = std::env::var_os("AYLA_DATA_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or(app.path().app_data_dir()?);
            let core = Core::open(directory.clone()).map_err(io::Error::other)?;
            // Reinício: as janelas voltam ao workspace e ao monitor em que estavam (Hyprland), e a
            // Athena separada, se estava aberta, abre de novo (exceto no login em segundo plano).
            let mut reopen_athena = false;
            if let Some(saved) = std::fs::read_to_string(directory.join(OPEN_WINDOWS)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
                desktop::restore_places(saved["places"].clone());
                reopen_athena = saved["windows"].as_array().is_some_and(|w| w.iter().any(|l| l == desktop::ATHENA_WINDOW));
            }
            let _ = std::fs::remove_file(directory.join(OPEN_WINDOWS));
            // Workers de uma Ayla que caiu sem encerrar continuariam ocupando RAM e VRAM.
            let reaped = core.runtime.reap_orphans();
            if reaped > 0 { eprintln!("Ayla: {reaped} modelo(s) local(is) de uma execução anterior encerrado(s)."); }
            // SIGTERM (pkill, fim da sessão), SIGHUP e SIGINT saem pelo caminho normal, que encerra
            // os modelos locais e o contêiner da Moneta.
            #[cfg(unix)]
            {
                let exit = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    use tokio::signal::unix::{signal, SignalKind};
                    let (Ok(mut term), Ok(mut hup), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup()), signal(SignalKind::interrupt())) else { return };
                    tokio::select! { _ = term.recv() => {}, _ = hup.recv() => {}, _ = int.recv() => {} }
                    remember_windows(&exit);
                    exit.exit(0);
                });
            }
            let weak = std::sync::Arc::downgrade(&core.runtime);
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    match weak.upgrade() {
                        Some(runtime) => runtime.idle_check(),
                        None => break,
                    }
                }
            });
            allow_microphone(app);
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    core::services::memory_tick(&handle).await;
                }
            });
            // Athena: Git das notas (puxar ao abrir e intervalo do obsidian-git), conferido a cada minuto.
            let notes = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let mut boot = true;
                loop {
                    core::services::athena_git_tick(&notes, boot).await;
                    boot = false;
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            });
            // Lembretes: confere ao abrir (os perdidos avisam como atrasados) e a cada 2 s
            // (consulta barata ao índice por horário), para avisos de segundos chegarem na hora.
            let reminders = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    core::services::reminder_tick(&reminders).await;
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            });
            // Rotinas (Hand › Rotinas): conferidas a cada 20 s; a primeira volta, logo depois de
            // entrar na sessão, dispara as de "ao ligar o PC".
            let routines = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                loop {
                    core::services::rotinas::rotinas_tick(&routines).await;
                    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                }
            });
            app.manage(core::organs::Organ::moneta(&directory));
            app.manage(core);
            // Servidor MCP (só depois de o núcleo estar registrado).
            tauri::async_runtime::spawn(core::services::mcp::servir(app.handle().clone()));
            core::services::mcp_uso::atualizar_dica(&directory);
            app.manage(core::pad::Pad::default());
            app.manage(Mutex::new(desktop::View::default()));
            desktop::launch(app.handle(), initial).map_err(io::Error::other)?;
            // No login (segundo plano) nenhuma janela aparece, nem a Athena anotada no fim da sessão.
            if reopen_athena && !matches!(initial, desktop::Launch::Athena | desktop::Launch::Login) {
                let _ = desktop::show_athena(app.handle());
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for request in requests {
                    let app = handle.clone();
                    let _ = handle.run_on_main_thread(move || {
                        if let Err(error) = desktop::launch(&app, request) {
                            use tauri::Emitter;
                            let _ = app.emit("desktop-warning", error);
                        }
                    });
                }
            });
            Ok(())
        })
        .invoke_handler(ayla_commands!(tauri::generate_handler))
        .build(tauri::generate_context!())
        .expect("Não foi possível iniciar a Ayla")
        .run_return(|app, event| {
            if let tauri::RunEvent::WindowEvent { ref label, event: tauri::WindowEvent::CloseRequested { ref api, .. }, .. } = event {
                if let Some(win) = app.get_webview_window(label) {
                    if app.state::<Core>().prefs().is_ok_and(|p| p.desktop.background) && win.hide().is_ok() {
                        api.prevent_close();
                        app.state::<Mutex<desktop::View>>().lock().map(|mut v| v.cancel_placement()).ok();
                    }
                }
            }
            // Athena aberta sozinha: fechar a janela dela encerra a Ayla se a conversa não estiver
            // aberta e o segundo plano estiver desligado (senão o processo ficaria invisível).
            if let tauri::RunEvent::WindowEvent { ref label, event: tauri::WindowEvent::Destroyed, .. } = event {
                if label == desktop::ATHENA_WINDOW {
                    let main_hidden = app.get_webview_window("main").is_none_or(|w| !w.is_visible().unwrap_or(false));
                    let background = app.state::<Core>().prefs().is_ok_and(|p| p.desktop.background);
                    if main_hidden && !background { app.exit(0); }
                }
            }
            if let tauri::RunEvent::Exit = event {
                desktop::clear_rules();
                if let Some(core) = app.try_state::<Core>() {
                    core::services::hand::hand_encerrar(&core);
                    core.shutdown();
                }
                // O contêiner da Moneta acompanha a Ayla; a versão separada continua como está.
                if let Some(organ) = app.try_state::<core::organs::Organ>() {
                    // No reinício, espera a Moneta gravar e sair antes de a nova Ayla subi-la de novo.
                    organ.stop(desktop::restart_requested());
                }
            }
        });
    drop(instance);
    desktop::relaunch_if_requested();
    std::process::exit(exit_code);
}

#[cfg(test)]
mod ipc_tests {
    use super::{core, Core};
    use tauri::Manager;

    #[test]
    fn comandos_da_ayla_ficam_nas_janelas_autorizadas() {
        use tauri::{test, webview::InvokeRequest, WebviewUrl, WebviewWindowBuilder};
        let root = std::env::temp_dir().join(format!("ayla-ipc-{}", core::store::id()));
        let app = test::mock_builder()
            .invoke_handler(tauri::generate_handler![crate::core::services::conversations])
            .build(tauri::generate_context!()).unwrap();
        app.manage(Core::open(root.clone()).unwrap());

        let invoke = |label: &str| {
            let window = app.get_webview_window(label).unwrap_or_else(|| {
                WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into())).build().unwrap()
            });
            test::get_ipc_response(&window, InvokeRequest {
                cmd: "conversations".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: app.config().build.dev_url.clone().unwrap_or_else(|| "tauri://localhost".parse().unwrap()),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({})),
                headers: Default::default(),
                invoke_key: test::INVOKE_KEY.into(),
            })
        };

        assert!(invoke("main").is_ok());
        assert!(invoke("athena").is_ok());
        assert!(invoke(core::organs::SEPARATE_WINDOW).is_err());
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod navigation_tests {
    #[test]
    fn janelas_so_navegam_dentro_do_app() {
        let ok = |u: &str| super::navigation_allowed(&u.parse().unwrap());
        for dentro in ["tauri://localhost/index.html", "http://tauri.localhost/", "moneta://localhost/painel", "athena-file://localhost/a/b.png", "blob:tauri://localhost/x", "about:blank"] {
            assert!(ok(dentro), "{dentro}");
        }
        for fora in ["https://exemplo.com/", "http://tauri.localhost.exemplo.com/", "file:///etc/passwd", "javascript:alert(1)", "http://localhost:8080/"] {
            assert!(!ok(fora), "{fora}");
        }
    }
}
