//! O leitor de um capítulo da biblioteca, como o da versão em Electron: rolagem vertical ou uma
//! página por vez, largura das páginas de 30% a 100%, traduzido ou original, tela cheia, o capítulo
//! anterior e o próximo sempre à mão (no alto, numa pílula embaixo e no fim do capítulo) e a leitura
//! guardada enquanto se lê (volta de onde parou).
//!
//! Teclas: ↓/↑ e PageDown/PageUp/Espaço rolam (ou trocam a página), N e P trocam de capítulo, F
//! entra na tela cheia e Esc sai dela.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::{self, Color32, RichText, TextureHandle, Vec2};
use toon_core::jobs::number_text;
use toon_core::library::Entry;
use toon_core::reading::{self, Status as ReadStatus};
use toon_core::settings::{self, ReaderMode};

use super::{App, theme};
use crate::tasks::Pending;

/// Texturas guardadas ao mesmo tempo: as páginas perto da tela; as outras ficam em JPEG.
const KEPT_TEXTURES: usize = 14;
/// A largura máxima de uma página na tela; mais que isso não cabe numa textura sem ganhar nada.
const MAX_WIDTH: u32 = 1400;
pub const ZOOM_MIN: u32 = 30;
pub const ZOOM_MAX: u32 = 100;

/// Guarda até onde o capítulo foi lido; nada é gravado nas capturas de tela dos testes.
fn save_reading(entry_id: &str, progress: f64, at: Option<i64>) -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--screenshot") {
        return Ok(());
    }
    reading::read_in_app(entry_id, progress, at)
}

/// Uma página do capítulo, ainda comprimida.
pub(super) struct PageData {
    jpeg: Vec<u8>,
    size: Vec2,
}

pub(super) struct Reader {
    pub entry: Entry,
    /// Mostrando as páginas originais em vez das traduzidas.
    pub original: bool,
    loading: Pending<Result<Vec<PageData>, String>>,
    pages: Vec<PageData>,
    textures: HashMap<usize, (TextureHandle, u64)>,
    tick: u64,
    error: Option<String>,
    /// A página em vista (no modo por página, a mostrada).
    index: usize,
    /// Onde abrir: a página pedida (ao trocar traduzido/original) ou a fração em que a leitura parou.
    start: usize,
    want: Option<usize>,
    resume: Option<f64>,
    started: bool,
    finished: bool,
    saved: (usize, Instant),
}

impl Reader {
    fn ready(&self) -> bool {
        !self.pages.is_empty()
    }

    fn texture(&mut self, ctx: &egui::Context, i: usize) -> Option<TextureHandle> {
        self.tick += 1;
        if let Some((t, used)) = self.textures.get_mut(&i) {
            *used = self.tick;
            return Some(t.clone());
        }
        let page = self.pages.get(i)?;
        let image = image::load_from_memory(&page.jpeg).ok()?;
        let image = if image.width() > MAX_WIDTH {
            image.resize(MAX_WIDTH, u32::MAX, image::imageops::FilterType::Triangle)
        } else {
            image
        };
        let t = super::texture(ctx, &format!("{}-{i}", self.entry.id), &image.to_rgba8());
        self.textures.insert(i, (t.clone(), self.tick));
        while self.textures.len() > KEPT_TEXTURES {
            let oldest = self
                .textures
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| *k);
            match oldest {
                Some(k) => self.textures.remove(&k),
                None => break,
            };
        }
        Some(t)
    }

    fn progress(&self) -> f64 {
        if self.pages.len() <= 1 {
            1.0
        } else {
            self.index as f64 / (self.pages.len() - 1) as f64
        }
    }
}

/// As páginas do PDF do capítulo, em JPEG (as que já eram JPEG vão como estão).
fn load_pages(path: std::path::PathBuf) -> Result<Vec<PageData>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let pages = toon_page::pdf::read_pages(&bytes).map_err(|e| e.to_string())?;
    pages
        .into_iter()
        .map(|p| {
            let size = Vec2::new(p.image.width() as f32, p.image.height() as f32);
            let jpeg = match p.jpeg {
                Some(j) => j,
                None => {
                    let mut out = std::io::Cursor::new(Vec::new());
                    p.image
                        .to_rgb8()
                        .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                            &mut out, 90,
                        ))
                        .map_err(|e| e.to_string())?;
                    out.into_inner()
                }
            };
            Ok(PageData { jpeg, size })
        })
        .collect()
}

/// Os capítulos da obra na biblioteca, um por número (a versão mais nova de cada).
fn work_chapters(entries: &[Entry], work_id: &str) -> Vec<Entry> {
    let mut list: Vec<Entry> = entries
        .iter()
        .filter(|e| e.work_id == work_id && e.chapter.is_some())
        .cloned()
        .collect();
    list.sort_by(|a, b| {
        a.chapter
            .unwrap_or(0.0)
            .total_cmp(&b.chapter.unwrap_or(0.0))
            .then(b.created_at.cmp(&a.created_at))
    });
    list.dedup_by(|a, b| a.chapter == b.chapter);
    list
}

enum Go {
    Entry(Entry),
    Work,
}

impl App {
    pub(super) fn open_reader(&mut self, ctx: &egui::Context, e: &Entry) {
        self.open_reader_as(ctx, e, false, None);
    }

    fn open_reader_as(
        &mut self,
        ctx: &egui::Context,
        e: &Entry,
        original: bool,
        want: Option<usize>,
    ) {
        let path = e.pdf(!original);
        let loading = Pending::spawn(&self.runtime, ctx, async move {
            tokio::task::spawn_blocking(move || load_pages(path))
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
        });
        // Volta de onde parou: a leitura guardada do capítulo, se ficou no meio.
        let resume = e.chapter.and_then(|c| {
            reading::list()
                .into_iter()
                .find(|r| r.work_id == e.work_id && r.chapter == c)
                .filter(|r| r.status == ReadStatus::Reading)
                .and_then(|r| r.progress)
        });
        if want.is_none() && !original {
            let _ = save_reading(&e.id, resume.unwrap_or(0.0), None);
        }
        self.reader = Some(Reader {
            entry: e.clone(),
            original,
            loading,
            pages: Vec::new(),
            textures: HashMap::new(),
            tick: 0,
            error: None,
            index: 0,
            start: 0,
            want,
            resume,
            started: false,
            finished: false,
            saved: (usize::MAX, Instant::now()),
        });
        self.selected_entry = Some(e.id.clone());
    }

    fn set_reader_mode(&mut self, mode: ReaderMode) {
        if self.settings.reader_mode == mode {
            return;
        }
        self.settings.reader_mode = mode;
        if let Ok(saved) = settings::save(self.settings.clone(), &Default::default()) {
            self.settings = saved;
        }
        if let Some(r) = self.reader.as_mut() {
            r.start = r.index;
            r.started = false;
        }
    }

    pub(super) fn set_immersive(&mut self, ctx: &egui::Context, on: bool) {
        if self.immersive != on {
            self.immersive = on;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
    }

    pub(super) fn reader_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let entries = self.entries.clone();
        let work_name = self
            .works
            .iter()
            .find(|w| {
                self.reader
                    .as_ref()
                    .is_some_and(|r| r.entry.work_id == w.id)
            })
            .map(|w| toon_core::names::display_name(w.name()));
        let mode = self.settings.reader_mode;
        let mut zoom = self.zoom;
        let immersive = self.immersive;
        let Some(reader) = self.reader.as_mut() else {
            return;
        };
        if let Some(result) = reader.loading.take() {
            match result {
                Ok(pages) => {
                    let last = pages.len().saturating_sub(1);
                    reader.start = reader
                        .want
                        .or_else(|| reader.resume.map(|p| (p * last as f64).round() as usize))
                        .unwrap_or(0)
                        .min(last);
                    reader.pages = pages;
                    reader.index = reader.start;
                    reader.saved.0 = reader.index;
                }
                Err(e) => reader.error = Some(e),
            }
        }
        let chapters = work_chapters(&entries, &reader.entry.work_id);
        let now = reader.entry.chapter;
        let prev = now.and_then(|c| {
            chapters
                .iter()
                .rev()
                .find(|e| e.chapter.is_some_and(|x| x < c))
                .cloned()
        });
        let next = now.and_then(|c| {
            chapters
                .iter()
                .find(|e| e.chapter.is_some_and(|x| x > c))
                .cloned()
        });
        let unit = if self
            .works
            .iter()
            .find(|w| w.id == reader.entry.work_id)
            .is_some_and(|w| w.is_volumes())
        {
            "Vol."
        } else {
            "Cap."
        };
        let number = now.map(number_text).unwrap_or_else(|| "?".into());
        let mut go: Option<Go> = None;
        let mut toggle_original: Option<bool> = None;
        let mut new_mode = mode;
        let mut full = immersive;

        // Teclas do leitor (fora de campos de texto).
        if !ctx.wants_keyboard_input() {
            ctx.input(|i| {
                if i.key_pressed(egui::Key::N)
                    && let Some(n) = &next
                {
                    go = Some(Go::Entry(n.clone()));
                }
                if i.key_pressed(egui::Key::P)
                    && let Some(p) = &prev
                {
                    go = Some(Go::Entry(p.clone()));
                }
                if i.key_pressed(egui::Key::F) {
                    full = !full;
                }
                if i.key_pressed(egui::Key::Escape) {
                    full = false;
                }
            });
        }

        // A barra do leitor: a obra, os capítulos em volta e as ferramentas de leitura.
        if !immersive {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui
                    .button(format!("☰ {}", work_name.clone().unwrap_or("Obra".into())))
                    .on_hover_text("A página da obra")
                    .clicked()
                {
                    go = Some(Go::Work);
                }
                if ui
                    .add_enabled(
                        prev.is_some(),
                        egui::Button::new(match &prev {
                            Some(p) => {
                                format!("‹ {unit} {}", number_text(p.chapter.unwrap_or(0.0)))
                            }
                            None => "‹ Anterior".into(),
                        }),
                    )
                    .on_hover_text("Capítulo anterior (P)")
                    .clicked()
                {
                    go = prev.clone().map(Go::Entry);
                }
                ui.label(theme::heading(format!("{unit} {number}"), 16.0));
                if ui
                    .add_enabled(
                        next.is_some(),
                        egui::Button::new(match &next {
                            Some(n) => {
                                format!("{unit} {} ›", number_text(n.chapter.unwrap_or(0.0)))
                            }
                            None => "Próximo ›".into(),
                        }),
                    )
                    .on_hover_text("Próximo capítulo (N)")
                    .clicked()
                {
                    go = next.clone().map(Go::Entry);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .button("⛶")
                        .on_hover_text("Tela cheia (F; Esc para sair)")
                        .clicked()
                    {
                        full = true;
                    }
                    if ui
                        .button("⬇ PDF")
                        .on_hover_text("Abrir o PDF do capítulo")
                        .clicked()
                    {
                        let _ = open::that(reader.entry.pdf(!reader.original));
                    }
                    if ui
                        .add_enabled(zoom < ZOOM_MAX, egui::Button::new("+"))
                        .on_hover_text("Páginas mais largas")
                        .clicked()
                    {
                        zoom = (zoom + 10).min(ZOOM_MAX);
                    }
                    ui.label(
                        RichText::new(format!("{zoom}%"))
                            .family(egui::FontFamily::Monospace)
                            .color(theme::MUTED),
                    )
                    .on_hover_text("Largura das páginas");
                    if ui
                        .add_enabled(zoom > ZOOM_MIN, egui::Button::new("−"))
                        .on_hover_text("Páginas mais estreitas")
                        .clicked()
                    {
                        zoom = zoom.saturating_sub(10).max(ZOOM_MIN);
                    }
                    ui.add_space(8.0);
                    if theme::chip(ui, "Por página", mode == ReaderMode::Paged) {
                        new_mode = ReaderMode::Paged;
                    }
                    if theme::chip(ui, "Vertical", mode == ReaderMode::Scroll) {
                        new_mode = ReaderMode::Scroll;
                    }
                    if !reader.entry.downloaded() {
                        ui.add_space(8.0);
                        if theme::chip(ui, "Original", reader.original) {
                            toggle_original = Some(true);
                        }
                        if theme::chip(ui, "Traduzido", !reader.original) {
                            toggle_original = Some(false);
                        }
                    }
                });
            });
            ui.add_space(8.0);
        }

        if let Some(e) = &reader.error {
            ui.colored_label(theme::ERR, e);
        } else if !reader.ready() {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.spinner();
                ui.label(RichText::new("Abrindo o capítulo…").color(theme::MUTED));
            });
        } else {
            let end = |ui: &mut egui::Ui, go: &mut Option<Go>| {
                chapter_end(ui, unit, &number, next.as_ref(), go);
            };
            match mode {
                ReaderMode::Scroll => scroll_reader(ui, ctx, reader, zoom, &mut go, end),
                ReaderMode::Paged => paged_reader(ui, ctx, reader, zoom, &mut go, end),
            }
        }

        // A pílula com os capítulos em volta, sempre embaixo.
        egui::Area::new(egui::Id::new("reader-pill"))
            .anchor(
                egui::Align2::CENTER_BOTTOM,
                Vec2::new(
                    0.0,
                    match (mode, immersive) {
                        (ReaderMode::Paged, true) => -60.0,
                        (ReaderMode::Paged, false) => -94.0,
                        (_, true) => -18.0,
                        _ => -52.0,
                    },
                ),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x1e, 0x1e, 0x22, 235))
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(255))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(prev.is_some(), egui::Button::new("‹").frame(false))
                                .on_hover_text("Capítulo anterior (P)")
                                .clicked()
                            {
                                go = prev.clone().map(Go::Entry);
                            }
                            let total = reader.pages.len();
                            let label = if total > 0 {
                                format!("☰ {unit} {number} · {}/{total}", reader.index + 1)
                            } else {
                                format!("☰ {unit} {number}")
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(label).family(theme::bold()))
                                        .frame(false),
                                )
                                .on_hover_text("A página da obra")
                                .clicked()
                            {
                                go = Some(Go::Work);
                            }
                            if ui
                                .add_enabled(next.is_some(), egui::Button::new("›").frame(false))
                                .on_hover_text("Próximo capítulo (N)")
                                .clicked()
                            {
                                go = next.clone().map(Go::Entry);
                            }
                            if immersive
                                && ui
                                    .add(egui::Button::new("✕").frame(false))
                                    .on_hover_text("Sair da tela cheia (Esc)")
                                    .clicked()
                            {
                                full = false;
                            }
                        });
                    });
            });

        // A leitura guardada: a página em vista de tempos em tempos, e lido ao chegar ao fim.
        if reader.ready() && !reader.original {
            let last = reader.index + 1 >= reader.pages.len();
            if last && !reader.finished {
                reader.finished = true;
                let _ = save_reading(&reader.entry.id, 1.0, None);
            } else if !reader.finished
                && reader.saved.0 != reader.index
                && reader.saved.1.elapsed().as_secs_f32() > 2.0
            {
                reader.saved = (reader.index, Instant::now());
                let _ = save_reading(&reader.entry.id, reader.progress().min(0.99), None);
            }
        }

        self.zoom = zoom;
        if new_mode != mode {
            self.set_reader_mode(new_mode);
        }
        if full != immersive {
            self.set_immersive(ctx, full);
        }
        if let Some(original) = toggle_original {
            let index = self.reader.as_ref().map(|r| r.index).unwrap_or(0);
            if let Some(e) = self.reader.as_ref().map(|r| r.entry.clone()) {
                self.open_reader_as(ctx, &e, original, Some(index));
            }
        }
        match go {
            Some(Go::Entry(e)) => self.open_reader(ctx, &e),
            Some(Go::Work) => {
                self.set_immersive(ctx, false);
                self.selected = self.reader.as_ref().map(|r| r.entry.work_id.clone());
                self.reader = None;
                self.reload();
            }
            None => {}
        }
    }
}

/// Depois da última página: o próximo capítulo, ou a volta para a obra.
fn chapter_end(
    ui: &mut egui::Ui,
    unit: &str,
    number: &str,
    next: Option<&Entry>,
    go: &mut Option<Go>,
) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(format!("Fim do {unit} {number}")).color(theme::MUTED));
        ui.add_space(10.0);
        match next {
            Some(n) => {
                if ui
                    .add(theme::primary(&format!(
                        "Próximo: {} {} ›",
                        if unit == "Vol." {
                            "Volume"
                        } else {
                            "Capítulo"
                        },
                        number_text(n.chapter.unwrap_or(0.0))
                    )))
                    .clicked()
                {
                    *go = Some(Go::Entry(n.clone()));
                }
            }
            None => {
                ui.label(RichText::new("Esse é o último na biblioteca.").color(theme::MUTED));
                ui.add_space(6.0);
                if ui.button("☰ Voltar para a obra").clicked() {
                    *go = Some(Go::Work);
                }
            }
        }
        ui.add_space(90.0);
    });
}

/// As páginas uma embaixo da outra, cada uma do tamanho certo antes mesmo de aparecer (só as perto
/// da tela viram textura).
fn scroll_reader(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    reader: &mut Reader,
    zoom: u32,
    go: &mut Option<Go>,
    end: impl FnOnce(&mut egui::Ui, &mut Option<Go>),
) {
    let full = ui.available_width();
    let width = (full * zoom as f32 / 100.0).max(280.0).min(full);
    let heights: Vec<f32> = reader
        .pages
        .iter()
        .map(|p| p.size.y * width / p.size.x.max(1.0))
        .collect();
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("reader", reader.entry.id.clone(), reader.original))
        .auto_shrink(false)
        .wheel_scroll_multiplier(Vec2::splat(1.6));
    if !reader.started {
        reader.started = true;
        let top: f32 = heights.iter().take(reader.start).sum();
        area = area.vertical_scroll_offset(top);
    }
    // Teclas de página: uma tela a menos que um pedaço, para não perder a fala.
    let page_keys = !ctx.wants_keyboard_input()
        && ctx.input(|i| {
            if i.key_pressed(egui::Key::PageDown)
                || (i.key_pressed(egui::Key::Space) && !i.modifiers.shift)
            {
                1
            } else if i.key_pressed(egui::Key::PageUp)
                || (i.key_pressed(egui::Key::Space) && i.modifiers.shift)
            {
                -1
            } else {
                0
            }
        }) != 0;
    let step = ctx.input(|i| {
        if i.key_pressed(egui::Key::PageUp)
            || (i.key_pressed(egui::Key::Space) && i.modifiers.shift)
        {
            -1.0
        } else {
            1.0
        }
    });
    let output = area.show(ui, |ui| {
        let view = ui.clip_rect();
        if page_keys {
            ui.scroll_with_delta(Vec2::new(0.0, -step * (view.height() - 80.0)));
        }
        let middle = view.center().y;
        let mut current = 0;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, h) in heights.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, *h), egui::Sense::hover());
                if rect.top() <= middle {
                    current = i;
                }
                if rect.intersects(view.expand(view.height())) {
                    match reader.texture(ctx, i) {
                        Some(t) => {
                            egui::Image::new((t.id(), rect.size())).paint_at(ui, rect);
                        }
                        None => {
                            ui.painter().rect_filled(rect, 0.0, theme::PANEL);
                        }
                    }
                }
            }
            end(ui, go);
        });
        current
    });
    reader.index = output.inner;
}

/// Uma página por vez: clique na metade da esquerda ou da direita (ou as setas) troca a página; uma
/// página comprida rola dentro dela.
fn paged_reader(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    reader: &mut Reader,
    zoom: u32,
    go: &mut Option<Go>,
    end: impl FnOnce(&mut egui::Ui, &mut Option<Go>),
) {
    let total = reader.pages.len();
    if !reader.started {
        reader.started = true;
        reader.index = reader.start.min(total - 1);
    }
    let mut index = reader.index;
    if !ctx.wants_keyboard_input() {
        ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowRight)
                || i.key_pressed(egui::Key::PageDown)
                || i.key_pressed(egui::Key::Space)
            {
                index = (index + 1).min(total - 1);
            }
            if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::PageUp) {
                index = index.saturating_sub(1);
            }
        });
    }
    let last = index + 1 >= total;
    let bar_height = 44.0;
    let size = ui.available_size() - Vec2::new(0.0, bar_height);
    let page = &reader.pages[index];
    let aspect = page.size.y / page.size.x.max(1.0);
    let tall = aspect > 2.2;
    let (width, height) = if tall {
        let w = (size.x * zoom as f32 / 100.0).max(280.0).min(size.x);
        (w, w * aspect)
    } else {
        // Uma página comum inteira na tela.
        let h = size.y.max(200.0);
        let w = (h / aspect).min(size.x);
        (w, w * aspect)
    };
    let texture = reader.texture(ctx, index);
    let changed = index != reader.index;
    let (area_rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area_rect));
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("paged", reader.entry.id.clone(), index))
        .auto_shrink(false);
    if changed {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show(&mut child, |ui| {
        ui.vertical_centered(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
            match &texture {
                Some(t) => {
                    egui::Image::new((t.id(), rect.size())).paint_at(ui, rect);
                }
                None => {
                    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
                }
            }
            if response.clicked()
                && let Some(at) = response.interact_pointer_pos()
            {
                if at.x < rect.center().x {
                    index = index.saturating_sub(1);
                } else {
                    index = (index + 1).min(total - 1);
                }
            }
            if last {
                end(ui, go);
            }
        });
    });
    // A barra de baixo: anterior, a página, próxima.
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() / 2.0 - 220.0).max(0.0));
        if ui
            .add_enabled(index > 0, egui::Button::new("‹ Anterior"))
            .clicked()
        {
            index = index.saturating_sub(1);
        }
        egui::ComboBox::from_id_salt("page-pick")
            .selected_text(format!("Página {}", index + 1))
            .height(400.0)
            .show_ui(ui, |ui| {
                for i in 0..total {
                    ui.selectable_value(&mut index, i, format!("Página {}", i + 1));
                }
            });
        ui.label(RichText::new(format!("{} / {total}", index + 1)).color(theme::MUTED));
        if ui
            .add_enabled(!last, egui::Button::new("Próxima ›"))
            .clicked()
        {
            index = (index + 1).min(total - 1);
        }
    });
    reader.index = index;
}
