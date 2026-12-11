#![windows_subsystem = "windows"]
//! Toon Index: traduz capítulos de mangá e webtoon com IA, guarda na biblioteca e acompanha a leitura,
//! no PC, no celular (pelo app Flutter em `mobile/`) e no navegador (pela extensão em `extension/`).

mod cloud;
mod engine;
mod notify;
mod tasks;
mod tray;
mod ui;

use std::sync::Arc;

/// O registro do app em `toon.log`, na pasta de dados: sem janela de console, é por ele que se sabe
/// por que o app não abriu (com o Windows, por exemplo). Passando de 2 MB, recomeça.
fn start_log() {
    let filter = || {
        // As mensagens do CDP que o chromiumoxide não conhece viram "erros" a cada evento: fora.
        tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| "info,chromiumoxide=off".into())
    };
    let dir = toon_core::paths::data_dir();
    let path = dir.join("toon.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2_000_000) {
        let _ = std::fs::remove_file(&path);
    }
    let file = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&path));
    match file {
        Ok(file) => tracing_subscriber::fmt()
            .with_env_filter(filter())
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .init(),
        Err(_) => tracing_subscriber::fmt().with_env_filter(filter()).init(),
    }
    std::panic::set_hook(Box::new(|info| tracing::error!("o app parou: {info}")));
}

fn main() -> eframe::Result {
    start_log();
    tracing::info!("abrindo ({})", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    // Uma cópia só: com o app já aberto (talvez escondido na bandeja), o atalho traz a janela dele.
    // As capturas de tela dos testes rodam ao lado do app aberto, com outra pasta de dados.
    let screenshot = std::env::args().any(|a| a == "--screenshot");
    if !screenshot && tray::focus_running_copy() {
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let engine = Arc::new(engine::Engine::default());
    engine::start(engine.clone(), &runtime);
    // Aberto com o Windows (--minimized): começa escondido na bandeja, como a versão em Electron.
    let hidden = tray::starts_hidden();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(tray::TITLE)
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([900.0, 600.0])
        .with_visible(!hidden);
    if let Some(icon) = tray::window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        // Escondida na bandeja, a janela tem tamanho zero: guardar isso a faria abrir minúscula.
        persist_window: false,
        ..Default::default()
    };
    // Aberto com o Windows logo depois de ligar, a placa de vídeo às vezes ainda não está pronta e a
    // janela não abre: tenta de novo algumas vezes antes de desistir (e o celular ficar sem o PC).
    // O motor e o runtime esperam aqui até a janela abrir: uma tentativa que falha antes não os gasta.
    let app = std::sync::Arc::new(std::sync::Mutex::new(Some((engine, runtime))));
    let mut result = Ok(());
    for attempt in 1..=6 {
        let waiting = app.clone();
        result = eframe::run_native(
            "Toon Index",
            options.clone(),
            Box::new(move |cc| {
                let (engine, runtime) = waiting.lock().unwrap().take().expect("app");
                Ok(Box::new(ui::App::new(cc, engine, runtime)))
            }),
        );
        let opened = app.lock().unwrap().is_none();
        match &result {
            Err(e) if !opened && attempt < 6 => {
                tracing::warn!("a janela não abriu (tentativa {attempt}): {e}");
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
            Err(e) => {
                tracing::error!("a janela não abriu: {e}");
                break;
            }
            Ok(()) => break,
        }
    }
    tracing::info!("fechando");
    // O modelo local não fica ocupando a placa de vídeo depois que a janela fecha.
    toon_ai::local::stop();
    toon_page::vision::stop();
    result
}
