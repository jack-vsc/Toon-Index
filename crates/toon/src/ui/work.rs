//! A página de uma obra, como na versão em Electron: a ficha (capa, nomes, situação, sinopse,
//! gêneros, progresso) com as ações, e embaixo todos os capítulos — os lidos nos sites, os que
//! estão neste PC e os que já saíram até o mais novo —, com busca pelo número, a ordem, lido/não
//! lido, "lidos até aqui", ler, abrir no site e as versões de um mesmo capítulo.
//!
//! A página inteira rola junto; só as linhas perto da tela são desenhadas, para obras com milhares
//! de capítulos.

use eframe::egui::{self, Color32, RichText, Vec2};
use toon_core::jobs::{self, BatchChapter, number_text};
use toon_core::library::{self, Entry};
use toon_core::names::display_name;
use toon_core::reading::{self, Record, Status as ReadStatus};
use toon_core::updates;
use toon_core::works::{Auto, Shelf, Work};
use toon_web::catalog::{self, Site};

use super::{App, cover_uv, theme};
use crate::tasks::Pending;

/// Capítulos listados no máximo (de 1 até o mais novo), como na versão em Electron.
const MAX_LISTED: f64 = 3000.0;
const ROW_HEIGHT: f32 = 58.0;

/// Uma linha da lista: o número, a leitura dele e as versões guardadas (a mais nova primeiro).
struct Row {
    chapter: f64,
    record: Option<Record>,
    versions: Vec<Entry>,
}

fn rows_of(records: &[Record], entries: &[Entry], newest: Option<f64>) -> Vec<Row> {
    let mut rows: std::collections::BTreeMap<i64, Row> = std::collections::BTreeMap::new();
    let key = |c: f64| (c * 1000.0).round() as i64;
    if let Some(n) = newest {
        let mut c = 1.0;
        while c <= n.min(MAX_LISTED) {
            rows.insert(
                key(c),
                Row {
                    chapter: c,
                    record: None,
                    versions: Vec::new(),
                },
            );
            c += 1.0;
        }
    }
    for r in records {
        rows.insert(
            key(r.chapter),
            Row {
                chapter: r.chapter,
                record: Some(r.clone()),
                versions: Vec::new(),
            },
        );
    }
    let mut sorted: Vec<&Entry> = entries.iter().filter(|e| e.chapter.is_some()).collect();
    sorted.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    for e in sorted {
        let c = e.chapter.unwrap_or(0.0);
        rows.entry(key(c))
            .or_insert(Row {
                chapter: c,
                record: None,
                versions: Vec::new(),
            })
            .versions
            .push(e.clone());
    }
    rows.into_values().rev().collect()
}

fn site_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default()
}

/// "agora", "há 5 min", "há 3 dias"…
pub(super) fn ago(ms: i64) -> String {
    let secs = (toon_core::now_ms() - ms).max(0) / 1000;
    match secs {
        0..60 => "agora".into(),
        60..3600 => format!("há {} min", secs / 60),
        3600..86_400 => format!("há {} h", secs / 3600),
        86_400..2_592_000 => {
            let d = secs / 86_400;
            format!("há {d} {}", if d == 1 { "dia" } else { "dias" })
        }
        2_592_000..31_536_000 => {
            let m = secs / 2_592_000;
            format!("há {m} {}", if m == 1 { "mês" } else { "meses" })
        }
        _ => {
            let y = secs / 31_536_000;
            format!("há {y} {}", if y == 1 { "ano" } else { "anos" })
        }
    }
}

fn version_label(e: &Entry) -> String {
    let site = e.source.as_deref().map(site_of).filter(|s| !s.is_empty());
    format!(
        "{} · {}",
        site.unwrap_or_else(|| "arquivo".into()),
        if e.downloaded() {
            "baixado"
        } else {
            "traduzido"
        }
    )
}

/// Um selo pequeno ao lado do nome do capítulo.
fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

enum Action {
    Open(Entry),
    Delete(Entry),
    Toggle(f64, bool),
    UpTo(f64),
    Site(String),
    /// Traduzir (ou baixar, se o site for em português) um capítulo que não está neste PC.
    Fetch(f64),
}

impl App {
    pub(super) fn work_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        work: &Work,
        records: &[Record],
    ) {
        let records: Vec<Record> = records
            .iter()
            .filter(|r| r.work_id == work.id)
            .cloned()
            .collect();
        let entries: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| e.work_id == work.id)
            .cloned()
            .collect();
        let stored = updates::load();
        let update =
            updates::work_updates(std::slice::from_ref(work), &stored.checks).remove(&work.id);
        let dates = updates::work_dates(work.sources(), &stored.checks);
        let newest = [
            update.as_ref().map(|u| u.latest),
            entries.iter().filter_map(|e| e.chapter).reduce(f64::max),
            records.iter().map(|r| r.chapter).reduce(f64::max),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::max);
        let up_to = records
            .iter()
            .filter(|r| r.status == ReadStatus::Read)
            .map(|r| r.chapter)
            .reduce(f64::max);
        let unit_one = if work.is_volumes() {
            "Volume"
        } else {
            "Capítulo"
        };
        let unit_many = if work.is_volumes() {
            "Volumes"
        } else {
            "Capítulos"
        };
        let unit_short = if work.is_volumes() { "Vol." } else { "Cap." };
        // Continuar: o capítulo parado no meio, ou o primeiro depois do último lido, neste PC.
        let continue_entry = {
            let after = up_to.unwrap_or(f64::MIN);
            let latest_of = |c: f64| {
                entries
                    .iter()
                    .filter(|e| e.chapter == Some(c))
                    .max_by_key(|e| e.created_at)
                    .cloned()
            };
            records
                .iter()
                .filter(|r| r.status == ReadStatus::Reading && r.chapter > after)
                .max_by_key(|r| r.updated_at)
                .and_then(|r| latest_of(r.chapter))
                .or_else(|| {
                    entries
                        .iter()
                        .filter(|e| e.chapter.is_some_and(|c| c > after))
                        .min_by(|a, b| {
                            a.chapter
                                .unwrap_or(0.0)
                                .total_cmp(&b.chapter.unwrap_or(0.0))
                        })
                        .cloned()
                })
        };
        let rows = rows_of(&records, &entries, newest);
        let mut action: Option<Action> = None;

        // O resultado de "Próximos capítulos" e de "Atualizar dados".
        if let Some(done) = self.next_chapters.as_ref().and_then(Pending::take) {
            self.next_chapters = None;
            self.notice = match done {
                Ok(text) => text,
                Err(e) => e,
            };
            self.reload();
        }
        if let Some(done) = self.refreshing.as_ref().and_then(Pending::take) {
            self.refreshing = None;
            self.notice = match done {
                Ok(()) => "Dados da obra atualizados.".into(),
                Err(e) => e,
            };
            self.covers.remove(&work.id);
            self.reload();
        }

        let cover = self.cover(ctx, work);
        let mut back = false;
        egui::ScrollArea::vertical()
            .id_salt(("work", work.id.clone()))
            .auto_shrink(false)
            .wheel_scroll_multiplier(Vec2::splat(1.6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("← Biblioteca").color(theme::MUTED)).frame(false))
                        .clicked()
                    {
                        back = true;
                    }
                    ui.label(RichText::new("/").color(theme::MUTED));
                    ui.label(RichText::new(display_name(work.name())).color(theme::TEXT));
                });
                ui.add_space(8.0);

                // A ficha da obra.
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(16))
                    .inner_margin(egui::Margin::same(26))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            let poster = Vec2::new(190.0, 285.0);
                            match &cover {
                                Some(t) => {
                                    ui.add(
                                        egui::Image::new((t.id(), poster))
                                            .uv(cover_uv(t.size_vec2(), poster))
                                            .corner_radius(egui::CornerRadius::same(8)),
                                    );
                                }
                                None => {
                                    let (rect, _) = ui.allocate_exact_size(poster, egui::Sense::hover());
                                    ui.painter().rect_filled(rect, egui::CornerRadius::same(8), theme::PANEL_2);
                                }
                            }
                            ui.add_space(18.0);
                            ui.vertical(|ui| {
                                self.hero_text(ui, ctx, work, &records, update.as_ref(), newest, up_to, entries.len(), continue_entry.as_ref(), unit_many, unit_short, &mut action);
                            });
                        });
                    });
                ui.add_space(22.0);

                if self.editor.as_ref().is_some_and(|e| e.work_id == work.id) {
                    match self.work_editor(ui, work, !records.is_empty()) {
                        Some(super::editor::Done::Close) => {
                            self.editor = None;
                            self.reload();
                        }
                        Some(super::editor::Done::Deleted) => {
                            self.editor = None;
                            back = true;
                            self.reload();
                        }
                        Some(super::editor::Done::Changed) => self.reload(),
                        None => {}
                    }
                    ui.add_space(22.0);
                }

                // Os capítulos.
                ui.horizontal(|ui| {
                    ui.label(theme::heading(unit_many, 20.0));
                    ui.label(
                        RichText::new(rows.len().to_string())
                            .family(egui::FontFamily::Monospace)
                            .color(theme::MUTED),
                    );
                    ui.add_space(12.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.chapter_query)
                            .hint_text(if work.is_volumes() { "Nº do volume" } else { "Nº do capítulo" })
                            .desired_width(150.0)
                            .margin(egui::Margin::symmetric(10, 6)),
                    );
                    if ui
                        .button(if self.oldest_first { "↑ Antigos" } else { "↓ Recentes" })
                        .clicked()
                    {
                        self.oldest_first = !self.oldest_first;
                    }
                });
                ui.add_space(8.0);
                if rows.is_empty() {
                    ui.label(
                        RichText::new(
                            "Nenhum capítulo lido ou traduzido ainda, e os sites da obra não disseram qual é o mais novo. \
                             Use \"Próximos capítulos\" ou \"Atualizar dados\".",
                        )
                        .color(theme::MUTED),
                    );
                }
                let query = self.chapter_query.trim().replace(',', ".");
                let mut shown: Vec<&Row> = rows
                    .iter()
                    .filter(|r| query.is_empty() || number_text(r.chapter).starts_with(&query))
                    .collect();
                if self.oldest_first {
                    shown.reverse();
                }
                let view = ui.clip_rect();
                let width = ui.available_width();
                for row in shown {
                    let tall = row.versions.len() > 1;
                    let height = if tall { ROW_HEIGHT + 22.0 } else { ROW_HEIGHT };
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
                    if !rect.intersects(view) {
                        continue;
                    }
                    let read = row.record.as_ref().is_some_and(|r| r.status == ReadStatus::Read);
                    let fill = if response.hovered() { theme::PANEL_2 } else { theme::PANEL };
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 2.0)), egui::CornerRadius::same(8), fill);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(Vec2::new(14.0, 6.0)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    self.chapter_row(&mut child, row, read, unit_one, &dates, &mut action);
                }
                ui.add_space(30.0);
            });

        if back {
            self.selected = None;
            self.chapter_query.clear();
        }
        match action {
            Some(Action::Open(e)) => self.open_reader(ctx, &e),
            Some(Action::Delete(e)) => {
                let _ = library::delete_from_library(&e.id);
                self.reload();
            }
            Some(Action::Toggle(c, read)) => {
                let _ = if read {
                    reading::forget(&work.id, Some(&[c]))
                } else {
                    reading::mark_read(&work.id, &[c])
                };
            }
            Some(Action::UpTo(c)) => {
                let unread: Vec<f64> = rows
                    .iter()
                    .filter(|r| {
                        r.chapter <= c
                            && !r
                                .record
                                .as_ref()
                                .is_some_and(|x| x.status == ReadStatus::Read)
                    })
                    .map(|r| r.chapter)
                    .collect();
                if !unread.is_empty() {
                    let _ = reading::mark_read(&work.id, &unread);
                }
            }
            Some(Action::Site(url)) => {
                let _ = open::that(url);
            }
            Some(Action::Fetch(c)) => {
                if self.next_chapters.is_none() {
                    self.queue_chapters(ctx, work, Wanted::One(c));
                }
            }
            None => {}
        }
    }

    /// O texto da ficha: selos, nome, outros nomes, números, ações, sinopse, gêneros e progresso.
    #[allow(clippy::too_many_arguments)]
    fn hero_text(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        work: &Work,
        records: &[Record],
        update: Option<&updates::WorkUpdate>,
        newest: Option<f64>,
        up_to: Option<f64>,
        saved: usize,
        continue_entry: Option<&Entry>,
        unit_many: &str,
        unit_short: &str,
        action: &mut Option<Action>,
    ) {
        let shelf = work.shelf_of(!records.is_empty());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let mut tags: Vec<String> = vec![if work.format.as_deref() == Some("novel") {
                "Novel".into()
            } else {
                "Mangá".into()
            }];
            tags.extend(shelf.map(|s| s.label().to_string()));
            for s in work.sources() {
                let site = site_of(s);
                if !site.is_empty() && !tags.contains(&site) {
                    tags.push(site);
                }
            }
            for (i, t) in tags.iter().enumerate() {
                egui::Frame::new()
                    .fill(if i == 1 && shelf.is_some() {
                        theme::ACCENT.gamma_multiply(0.25)
                    } else {
                        Color32::from_white_alpha(22)
                    })
                    .corner_radius(egui::CornerRadius::same(5))
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(t.to_uppercase())
                                .family(egui::FontFamily::Monospace)
                                .size(11.0)
                                .color(theme::TEXT),
                        );
                    });
            }
        });
        ui.add_space(4.0);
        ui.label(theme::heading(display_name(work.name()), 30.0));
        if work.names.len() > 1 {
            ui.label(
                RichText::new(
                    work.names[1..]
                        .iter()
                        .map(|n| display_name(n))
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
                .color(theme::MUTED),
            );
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if let Some(n) = newest {
                ui.label(
                    RichText::new(format!("{} {}", number_text(n), unit_many.to_lowercase()))
                        .strong(),
                );
            }
            if saved > 0 {
                ui.label(RichText::new(format!("{saved} neste PC")).strong());
            }
            if let Some(u) = up_to {
                ui.label(
                    RichText::new(format!("Lido até o {} {}", unit_short, number_text(u)))
                        .color(theme::MUTED),
                );
            }
        });
        ui.add_space(10.0);

        // As ações.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            if let Some(e) = continue_entry {
                let label = format!(
                    "▶ {} {} {}",
                    if up_to.is_some() || !records.is_empty() { "Continuar" } else { "Ler" },
                    unit_short,
                    number_text(e.chapter.unwrap_or(0.0))
                );
                if ui.add(theme::primary(&label)).clicked() {
                    *action = Some(Action::Open(e.clone()));
                }
            }
            if let Some(u) = update {
                let hover = format!(
                    "Saiu no {}{}",
                    u.site,
                    u.date.map(|d| format!(" · {}", ago(d))).unwrap_or_default()
                );
                if ui
                    .button(format!("Último · {unit_short} {}", number_text(u.latest)))
                    .on_hover_text(hover)
                    .clicked()
                {
                    *action = Some(Action::Site(u.url.clone()));
                }
            }
            if self.next_chapters.is_some() {
                ui.spinner();
                ui.label(RichText::new("Procurando nos sites…").color(theme::MUTED));
            } else if ui
                .button("Próximos capítulos")
                .on_hover_text("Traduzir ou baixar os capítulos depois do último lido (ou já neste PC), dos sites da obra")
                .clicked()
            {
                let after = [up_to, self.entries.iter().filter(|e| e.work_id == work.id).filter_map(|e| e.chapter).reduce(f64::max)]
                    .into_iter()
                    .flatten()
                    .reduce(f64::max)
                    .unwrap_or(0.0);
                self.queue_chapters(ctx, work, Wanted::After(after));
            }
            if ui
                .button(if work.favorite { "♥ Favorita" } else { "♡ Favoritar" })
                .clicked()
            {
                let _ = library::set_work_shelf(&work.id, None, Some(!work.favorite));
                self.reload();
            }
            let mut shelf_pick = work.shelf;
            egui::ComboBox::from_id_salt("shelf")
                .selected_text(shelf_pick.map_or(
                    if records.is_empty() { "Em nenhuma lista" } else { "Lendo (automático)" },
                    |s| s.label(),
                ))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut shelf_pick,
                        None,
                        if records.is_empty() { "Em nenhuma lista" } else { "Lendo (automático)" },
                    );
                    for s in Shelf::ALL {
                        ui.selectable_value(&mut shelf_pick, Some(s), s.label());
                    }
                });
            if shelf_pick != work.shelf {
                let _ = library::set_work_shelf(&work.id, Some(shelf_pick), None);
                self.reload();
            }
            let mut auto = work.auto;
            egui::ComboBox::from_id_salt("auto")
                .selected_text(match auto {
                    None => "Capítulo novo: só avisar",
                    Some(Auto::Translate) => "Capítulo novo: traduzir",
                    Some(Auto::Download) => "Capítulo novo: baixar",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut auto, None, "Só avisar");
                    ui.selectable_value(&mut auto, Some(Auto::Translate), "Traduzir sozinho");
                    ui.selectable_value(&mut auto, Some(Auto::Download), "Baixar sozinho");
                });
            if auto != work.auto {
                let _ = library::set_work_auto(&work.id, auto);
                self.reload();
            }
            let editing = self.editor.as_ref().is_some_and(|e| e.work_id == work.id);
            if ui.button(if editing { "Fechar edição" } else { "✎ Editar obra" }).clicked() {
                self.editor = if editing { None } else { Some(super::editor::Editor::new(work)) };
            }
            if self.refreshing.is_some() {
                ui.spinner();
                ui.label(RichText::new("Atualizando…").color(theme::MUTED));
            } else {
                // Por qual nome procurar no MangaDex: automático (como sempre) ou um nome escolhido,
                // quando o automático pegou outra obra (capa errada).
                let mut by: Option<Option<String>> = None;
                ui.menu_button("↻ Atualizar dados ▾", |ui| {
                    ui.set_min_width(280.0);
                    if ui
                        .button("Automático")
                        .on_hover_text("Capa, nome, sinopse, gêneros e situação do MangaDex, ou da página da obra no site dos capítulos")
                        .clicked()
                    {
                        by = Some(None);
                        ui.close();
                    }
                    ui.separator();
                    ui.label(RichText::new("Procurar no MangaDex por:").size(12.0).color(theme::MUTED));
                    for name in &work.names {
                        if ui.button(display_name(name)).clicked() {
                            by = Some(Some(name.clone()));
                            ui.close();
                        }
                    }
                });
                if let Some(name) = by {
                    let id = work.id.clone();
                    self.refreshing = Some(Pending::spawn(&self.runtime, ctx, async move {
                        toon_web::details::refresh_work_by(&id, name.as_deref())
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    }));
                }
            }
            if let Some(source) = work.sources().first()
                && ui.button("Abrir no site ↗").clicked()
            {
                *action = Some(Action::Site(source.clone()));
            }
        });

        if let Some(info) = &work.info {
            if let Some(synopsis) = &info.synopsis {
                ui.add_space(10.0);
                let full = self.full_synopsis;
                let text = if full || synopsis.chars().count() <= 420 {
                    synopsis.clone()
                } else {
                    format!("{}…", synopsis.chars().take(420).collect::<String>())
                };
                let response = ui.add(
                    egui::Label::new(RichText::new(text).color(Color32::from_gray(0xd6)))
                        .sense(egui::Sense::click()),
                );
                if synopsis.chars().count() > 420
                    && response
                        .on_hover_text(if full { "Ver menos" } else { "Ver tudo" })
                        .clicked()
                {
                    self.full_synopsis = !full;
                }
            }
            let mut details: Vec<String> = Vec::new();
            details.extend(info.status.clone());
            details.extend(info.year.map(|y| y.to_string()));
            details.extend(info.tags.clone().unwrap_or_default());
            if !details.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for t in &details {
                        egui::Frame::new()
                            .fill(theme::PANEL_2)
                            .corner_radius(egui::CornerRadius::same(255))
                            .inner_margin(egui::Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(t).size(12.0).color(theme::MUTED));
                            });
                    }
                });
            }
        }
        if let (Some(u), Some(n)) = (up_to, newest)
            && n > 0.0
        {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let share = (u / n).clamp(0.0, 1.0) as f32;
                ui.add(
                    egui::ProgressBar::new(share)
                        .desired_width(260.0)
                        .fill(theme::ACCENT),
                );
                ui.label(
                    RichText::new(format!("{} de {} lidos", number_text(u), number_text(n)))
                        .color(theme::MUTED),
                );
            });
        }
    }

    fn chapter_row(
        &mut self,
        ui: &mut egui::Ui,
        row: &Row,
        read: bool,
        unit_one: &str,
        dates: &std::collections::BTreeMap<String, i64>,
        action: &mut Option<Action>,
    ) {
        let entry = row.versions.first();
        ui.add_sized(
            Vec2::new(54.0, 30.0),
            egui::Label::new(
                RichText::new(number_text(row.chapter))
                    .family(egui::FontFamily::Monospace)
                    .size(15.0)
                    .color(if read { theme::MUTED } else { theme::ACCENT_2 }),
            ),
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                let title = RichText::new(format!("{unit_one} {}", number_text(row.chapter)))
                    .family(theme::bold());
                ui.label(if read {
                    title.color(theme::MUTED)
                } else {
                    title.color(theme::TEXT)
                });
                if read {
                    badge(ui, "lido", theme::OK);
                }
                if let Some(r) = &row.record
                    && r.status == ReadStatus::Reading
                {
                    badge(
                        ui,
                        &r.progress
                            .map(|p| format!("{}%", (p * 100.0).round()))
                            .unwrap_or("lendo".into()),
                        theme::ACCENT_2,
                    );
                }
                match row.versions.len() {
                    0 => {}
                    1 => badge(
                        ui,
                        if row.versions[0].downloaded() {
                            "baixado"
                        } else {
                            "traduzido"
                        },
                        theme::TEXT,
                    ),
                    n => badge(ui, &format!("{n} versões"), theme::TEXT),
                }
            });
            let mut where_: Vec<String> = Vec::new();
            if let Some(d) = dates.get(&number_text(row.chapter)) {
                where_.push(format!("saiu {}", ago(*d)));
            }
            if let Some(r) = &row.record {
                let site = site_of(&r.url);
                where_.push(format!(
                    "{} · {}",
                    if site.is_empty() {
                        "neste app".into()
                    } else {
                        site
                    },
                    ago(r.updated_at)
                ));
            } else if let Some(e) = entry {
                where_.push(format!(
                    "{} · {}",
                    version_label(e).split(" · ").next().unwrap_or(""),
                    ago(e.created_at)
                ));
            }
            if !where_.is_empty() {
                ui.label(
                    RichText::new(where_.join(" · "))
                        .size(12.0)
                        .color(theme::MUTED),
                );
            }
            if row.versions.len() > 1 {
                ui.horizontal(|ui| {
                    for v in &row.versions {
                        if ui
                            .link(RichText::new(version_label(v)).size(12.0))
                            .on_hover_text(format!("Ler esta versão ({})", ago(v.created_at)))
                            .clicked()
                        {
                            *action = Some(Action::Open(v.clone()));
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("✕").size(11.0).color(theme::ERR))
                                    .frame(false),
                            )
                            .on_hover_text("Apagar esta versão")
                            .clicked()
                        {
                            *action = Some(Action::Delete(v.clone()));
                        }
                    }
                });
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // Por último na linha, para ficar no mesmo lugar em todas.
            let check = egui::Button::new(RichText::new("✓").color(if read {
                Color32::WHITE
            } else {
                theme::MUTED
            }))
            .fill(if read {
                theme::OK.gamma_multiply(0.7)
            } else {
                theme::PANEL_2
            });
            if ui
                .add(check)
                .on_hover_text(if read {
                    "Marcar como não lido"
                } else {
                    "Marcar como lido"
                })
                .clicked()
            {
                *action = Some(Action::Toggle(row.chapter, read));
            }
            if let Some(r) = &row.record
                && !r.url.is_empty()
                && ui.button("Site ↗").clicked()
            {
                *action = Some(Action::Site(r.url.clone()));
            }
            if let Some(e) = entry
                && ui.add(theme::primary("Ler")).clicked()
            {
                *action = Some(Action::Open(e.clone()));
            }
            if entry.is_none()
                && ui
                    .add_enabled(self.next_chapters.is_none(), egui::Button::new("Traduzir"))
                    .on_hover_text("Procurar este capítulo nos sites da obra e pôr na fila (só baixa, se o site já for em português)")
                    .clicked()
            {
                *action = Some(Action::Fetch(row.chapter));
            }
            if ui
                .button("Lidos até aqui")
                .on_hover_text("Marcar este e todos os anteriores como lidos")
                .clicked()
            {
                *action = Some(Action::UpTo(row.chapter));
            }
        });
    }

    /// "Próximos capítulos" (os depois de `after`) ou um capítulo só: procura em todos os sites da
    /// obra, cada capítulo do primeiro site que o tiver, e põe na fila com o perfil de tradução ativo
    /// (os de site em português são só baixados).
    fn queue_chapters(&mut self, ctx: &egui::Context, work: &Work, wanted: Wanted) {
        let sources: Vec<String> = work.sources().to_vec();
        let name = display_name(work.name());
        let profile = self.settings.active_profile_id.clone();
        self.next_chapters = Some(Pending::spawn(&self.runtime, ctx, async move {
            if sources.is_empty() {
                return Err("A obra não tem site ligado: busque por ela e escolha o site.".into());
            }
            let key = |c: f64| (c * 1000.0).round() as i64;
            let mut taken: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
            let mut errors: Vec<String> = Vec::new();
            let mut listed = false;
            let mut queued: Vec<String> = Vec::new();
            for source in sources {
                let list = match catalog::chapter_list(Site::of_url(&source), &source).await {
                    Ok(list) => list,
                    Err(e) => {
                        errors.push(format!("{}: {e}", site_of(&source)));
                        continue;
                    }
                };
                let source = list.moved_to.clone().unwrap_or(source);
                listed |= !list.chapters.is_empty();
                let mut chapters: Vec<BatchChapter> = Vec::new();
                for c in &list.chapters {
                    if wanted.wants(c.chapter) && taken.insert(key(c.chapter)) {
                        chapters.push(BatchChapter {
                            chapter: c.chapter,
                            url: c.url.clone(),
                        });
                    }
                }
                if chapters.is_empty() {
                    continue;
                }
                chapters.sort_by(|a, b| a.chapter.total_cmp(&b.chapter));
                let download = list.language.as_deref().is_some_and(|l| l.starts_with("pt"));
                let mut options = serde_json::Map::new();
                options.insert("activeProfileId".into(), profile.clone().into());
                jobs::add_batch(&name, &site_of(&source), &chapters, download, "PC", Some(options))
                    .map_err(|e| e.to_string())?;
                let numbers = match chapters.as_slice() {
                    [one] => number_text(one.chapter),
                    [first, .., last] => format!("{} a {}", number_text(first.chapter), number_text(last.chapter)),
                    [] => String::new(),
                };
                queued.push(format!(
                    "{} de {} ({numbers})",
                    if download { "baixar" } else { "traduzir" },
                    site_of(&source)
                ));
                if matches!(wanted, Wanted::One(_)) {
                    break;
                }
            }
            if !queued.is_empty() {
                return Ok(format!("Na fila: {}.", queued.join("; ")));
            }
            if !listed && !errors.is_empty() {
                return Err(errors.join(" · "));
            }
            Ok(match wanted {
                Wanted::After(after) => format!(
                    "Nenhum site da obra tem capítulo depois do {}.",
                    number_text(after)
                ),
                Wanted::One(c) => format!("Nenhum site da obra tem o capítulo {}.", number_text(c)),
            })
        }));
    }
}

/// Quais capítulos procurar nos sites.
#[derive(Clone, Copy)]
enum Wanted {
    After(f64),
    One(f64),
}

impl Wanted {
    fn wants(self, c: f64) -> bool {
        match self {
            Wanted::After(after) => c > after,
            Wanted::One(n) => (c - n).abs() < 1e-6,
        }
    }
}
