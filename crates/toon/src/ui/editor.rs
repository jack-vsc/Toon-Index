//! "Editar obra", como na versão em Electron: os nomes (o principal, a ordem, outros nomes), a
//! numeração (capítulos ou volumes), os sites que avisam de capítulo novo, a leitura feita em outro
//! lugar, juntar com outra obra e excluir.
//!
//! O que não dá para desfazer (juntar, excluir, apagar onde parou) pede uma segunda confirmação.

use eframe::egui::{self, RichText};
use toon_core::jobs::number_text;
use toon_core::library;
use toon_core::names::display_name;
use toon_core::reading;
use toon_core::updates;
use toon_core::works::{MAX_SOURCES, Work};

use super::{App, theme};

/// O que está sendo editado: guardado entre os quadros até salvar.
pub(super) struct Editor {
    pub work_id: String,
    names: Vec<String>,
    new_name: String,
    sources: Vec<String>,
    merge_id: Option<String>,
    read_up_to: String,
    confirm: Option<Confirm>,
    error: Option<String>,
    /// A página já rolou até o editor (uma vez, ao abrir).
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Merge,
    Forget,
    Delete,
}

impl Editor {
    pub fn new(work: &Work) -> Editor {
        Editor {
            work_id: work.id.clone(),
            names: work.names.clone(),
            new_name: String::new(),
            sources: work.sources().to_vec(),
            merge_id: None,
            read_up_to: String::new(),
            confirm: None,
            error: None,
            shown: false,
        }
    }
}

fn label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(text).family(theme::bold()).color(theme::TEXT));
    ui.add_space(4.0);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(theme::MUTED));
}

fn danger(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(egui::Color32::WHITE))
        .fill(theme::ERR.gamma_multiply(0.8))
}

/// O que o editor pede para a página fazer depois de desenhar.
pub(super) enum Done {
    /// Fechar o editor (e recarregar a biblioteca).
    Close,
    /// A obra foi excluída: volta para a biblioteca.
    Deleted,
    /// Algo mudou com o editor aberto: recarregar.
    Changed,
}

impl App {
    pub(super) fn work_editor(
        &mut self,
        ui: &mut egui::Ui,
        work: &Work,
        has_reading: bool,
    ) -> Option<Done> {
        let others: Vec<(String, String)> = self
            .works
            .iter()
            .filter(|w| w.id != work.id)
            .map(|w| (w.id.clone(), display_name(w.name())))
            .collect();
        let suggested: Vec<String> = {
            let mut list: Vec<String> = reading::list()
                .into_iter()
                .filter(|r| r.work_id == work.id)
                .filter_map(|r| toon_web::details::source_from_chapter(&r.url))
                .collect();
            list.sort();
            list.dedup();
            list
        };
        let checks = updates::load().checks;
        let Some(ed) = self.editor.as_mut().filter(|e| e.work_id == work.id) else {
            return None;
        };
        let mut done: Option<Done> = None;
        let save_names = |names: &[String]| {
            library::set_work_names(&work.id, names, true)
                .map(|_| ())
                .map_err(|e| e.to_string())
        };

        let frame = egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(egui::Margin::same(22))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::heading("Editar obra", 20.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Fechar edição").clicked() {
                            done = Some(Done::Close);
                        }
                    });
                });

                // Os nomes: mexer na ordem ou tirar um nome é gravado na hora.
                label(ui, "Nomes da obra (o primeiro é o que aparece)");
                let mut order: Option<Vec<String>> = None;
                let count = ed.names.len();
                for i in 0..count {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut ed.names[i]).desired_width(420.0));
                        if i == 0 {
                            ui.label(RichText::new("Principal").color(theme::ACCENT_2));
                        } else if ui.button("★ Principal").on_hover_text("Mostrar a obra com este nome").clicked() {
                            let mut next = ed.names.clone();
                            let name = next.remove(i);
                            next.insert(0, name);
                            order = Some(next);
                        }
                        if i > 0 && ui.button("↑").on_hover_text("Subir").clicked() {
                            let mut next = ed.names.clone();
                            next.swap(i, i - 1);
                            order = Some(next);
                        }
                        if i + 1 < count && ui.button("↓").on_hover_text("Descer").clicked() {
                            let mut next = ed.names.clone();
                            next.swap(i, i + 1);
                            order = Some(next);
                        }
                        if count > 1 && ui.button("✕").on_hover_text("Tirar este nome").clicked() {
                            let mut next = ed.names.clone();
                            next.remove(i);
                            order = Some(next);
                        }
                    });
                }
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut ed.new_name)
                            .hint_text("Outro nome (de outro site ou idioma)")
                            .desired_width(420.0),
                    );
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled(!ed.new_name.trim().is_empty(), egui::Button::new("Adicionar")).clicked() || enter)
                        && !ed.new_name.trim().is_empty()
                    {
                        ed.names.push(ed.new_name.trim().to_string());
                        ed.new_name.clear();
                    }
                });
                hint(
                    ui,
                    "Capítulos novos com qualquer um desses nomes, ou com o começo deles (nomes cortados), entram nesta obra, \
                     no app ou lidos no navegador. Adicione os nomes usados em outros sites e idiomas.",
                );
                if let Some(next) = order {
                    ed.names = next;
                    match save_names(&ed.names) {
                        Ok(()) => done = Some(Done::Changed),
                        Err(e) => ed.error = Some(e),
                    }
                }
                ui.add_space(6.0);
                if ui.add(theme::primary("Salvar nomes")).clicked() {
                    let mut all = ed.names.clone();
                    all.push(ed.new_name.clone());
                    match save_names(&all) {
                        Ok(()) => done = Some(Done::Close),
                        Err(e) => ed.error = Some(e),
                    }
                }

                // A numeração.
                label(ui, "Numeração");
                let mut volumes = work.is_volumes();
                ui.horizontal(|ui| {
                    if theme::chip(ui, "Capítulos", !volumes) {
                        volumes = false;
                    }
                    if theme::chip(ui, "Volumes", volumes) {
                        volumes = true;
                    }
                });
                if volumes != work.is_volumes() {
                    let _ = library::set_work_volumes(&work.id, volumes);
                    done = Some(Done::Changed);
                }
                hint(ui, "Volumes para quem traduz uma light novel um volume inteiro por vez: a obra mostra \"Vol. 8\" em vez de \"Capítulo 8\".");

                // Os sites que avisam de capítulo novo.
                label(
                    ui,
                    &format!("Sites para avisar de capítulo novo (até {MAX_SOURCES}): a página da obra, a que lista os capítulos"),
                );
                let mut save_sources: Option<Vec<String>> = None;
                let total = ed.sources.len();
                for i in 0..total {
                    ui.horizontal(|ui| {
                        let response = ui.add(egui::TextEdit::singleline(&mut ed.sources[i]).desired_width(420.0));
                        if response.lost_focus() {
                            save_sources = Some(ed.sources.clone());
                        }
                        if ui.button("Tirar").clicked() {
                            let mut next = ed.sources.clone();
                            next.remove(i);
                            save_sources = Some(next);
                        }
                        if let Some(check) = checks.get(&ed.sources[i]) {
                            let when = super::work::ago(check.checked_at);
                            match &check.error {
                                Some(e) => {
                                    ui.label(RichText::new(format!("falhou · {when}")).size(12.0).color(theme::ERR)).on_hover_text(e);
                                }
                                None => {
                                    ui.label(
                                        RichText::new(format!(
                                            "cap. {} · {when}",
                                            check.latest.map(number_text).unwrap_or("?".into())
                                        ))
                                        .size(12.0)
                                        .color(theme::MUTED),
                                    );
                                }
                            }
                        }
                    });
                }
                if ed.sources.len() < MAX_SOURCES {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Adicionar site").clicked() {
                            ed.sources.push(String::new());
                        }
                        for s in suggested.iter().filter(|s| !ed.sources.contains(s)).take(MAX_SOURCES - ed.sources.len()) {
                            let host = url::Url::parse(s)
                                .ok()
                                .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
                                .unwrap_or_default();
                            if ui.button(format!("+ {host}")).on_hover_text(s).clicked() {
                                let mut next = ed.sources.clone();
                                next.push(s.clone());
                                save_sources = Some(next);
                            }
                        }
                    });
                }
                if let Some(next) = save_sources {
                    let clean: Vec<String> = next.iter().map(|s| s.trim().to_string()).filter(|s| s.starts_with("http")).collect();
                    match library::save_work_sources(&work.id, clean.clone()) {
                        Ok(_) => {
                            ed.sources = next.into_iter().filter(|s| s.trim().is_empty() || clean.contains(&s.trim().to_string())).collect();
                            done = Some(Done::Changed);
                        }
                        Err(e) => ed.error = Some(e.to_string()),
                    }
                }

                // A leitura feita em outro lugar.
                label(ui, "Leu em outro lugar (no celular, por exemplo)?");
                ui.horizontal(|ui| {
                    let response = ui.add(egui::TextEdit::singleline(&mut ed.read_up_to).hint_text("Capítulo").desired_width(110.0));
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let number = ed.read_up_to.trim().replace(',', ".").parse::<f64>().ok().filter(|n| *n > 0.0);
                    if (ui.add_enabled(number.is_some(), egui::Button::new("Marcar como lido até ele")).clicked() || enter)
                        && let Some(n) = number
                    {
                        let mut chapters: Vec<f64> = (1..=n.floor() as i64).map(|c| c as f64).collect();
                        if n.fract() != 0.0 {
                            chapters.push(n);
                        }
                        match reading::mark_read(&work.id, &chapters) {
                            Ok(()) => {
                                ed.read_up_to.clear();
                                done = Some(Done::Changed);
                            }
                            Err(e) => ed.error = Some(e.to_string()),
                        }
                    }
                    if has_reading {
                        if ed.confirm == Some(Confirm::Forget) {
                            ui.label(RichText::new("Apagar onde você parou? Os capítulos traduzidos ficam.").color(theme::ERR));
                            if ui.add(danger("Sim, apagar")).clicked() {
                                let _ = reading::forget(&work.id, None);
                                ed.confirm = None;
                                done = Some(Done::Changed);
                            }
                            if ui.button("Cancelar").clicked() {
                                ed.confirm = None;
                            }
                        } else if ui.button("Apagar onde parei").clicked() {
                            ed.confirm = Some(Confirm::Forget);
                        }
                    }
                });

                // Juntar com outra obra.
                if !others.is_empty() {
                    label(ui, "É a mesma obra com outro nome?");
                    ui.horizontal(|ui| {
                        let shown = ed
                            .merge_id
                            .as_ref()
                            .and_then(|id| others.iter().find(|(o, _)| o == id))
                            .map(|(_, n)| n.clone())
                            .unwrap_or("Escolha a obra para juntar com esta…".into());
                        egui::ComboBox::from_id_salt("merge")
                            .selected_text(shown)
                            .width(420.0)
                            .height(360.0)
                            .show_ui(ui, |ui| {
                                for (id, name) in &others {
                                    ui.selectable_value(&mut ed.merge_id, Some(id.clone()), name);
                                }
                            });
                        if ed.confirm == Some(Confirm::Merge) {
                            ui.label(RichText::new("Os capítulos e os nomes dela passam para esta.").color(theme::ERR));
                            if ui.add(danger("Sim, juntar")).clicked()
                                && let Some(other) = ed.merge_id.clone()
                            {
                                match library::merge_works(&work.id, &other) {
                                    Ok(_) => done = Some(Done::Close),
                                    Err(e) => ed.error = Some(e.to_string()),
                                }
                                ed.confirm = None;
                            }
                            if ui.button("Cancelar").clicked() {
                                ed.confirm = None;
                            }
                        } else if ui.add_enabled(ed.merge_id.is_some(), egui::Button::new("Juntar")).clicked() {
                            ed.confirm = Some(Confirm::Merge);
                        }
                    });
                }

                if let Some(e) = &ed.error {
                    ui.add_space(8.0);
                    ui.colored_label(theme::ERR, e);
                }

                // Excluir.
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if ed.confirm == Some(Confirm::Delete) {
                        ui.label(
                            RichText::new(format!(
                                "Excluir \"{}\"? Os capítulos dela no PC, onde você parou e a capa somem. Não dá para desfazer.",
                                display_name(work.name())
                            ))
                            .color(theme::ERR),
                        );
                        if ui.add(danger("Sim, excluir")).clicked() {
                            match library::delete_work(&work.id) {
                                Ok(_) => done = Some(Done::Deleted),
                                Err(e) => ed.error = Some(e.to_string()),
                            }
                            ed.confirm = None;
                        }
                        if ui.button("Cancelar").clicked() {
                            ed.confirm = None;
                        }
                    } else if ui.add(danger("Excluir obra")).clicked() {
                        ed.confirm = Some(Confirm::Delete);
                    }
                });
                ui.add_space(4.0);
            });
        if !ed.shown {
            ed.shown = true;
            frame.response.scroll_to_me(Some(egui::Align::TOP));
        }
        done
    }
}
