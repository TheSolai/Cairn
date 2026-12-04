//! Every screen in the app.

use egui::{Align, CornerRadius, Layout, RichText, ScrollArea, Stroke, TextEdit};

use cairn_core::model::{AtomKind, ExportTier, Sensitivity};

use crate::app::{mcp_url, CairnApp, Stage, Tab, QUESTIONS};
use crate::theme;

/// Copies text to the macOS clipboard.
pub fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    if let Ok(mut child) = std::process::Command::new("pbcopy").stdin(std::process::Stdio::piped()).spawn()
    {
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

/// Reads the macOS clipboard.
pub fn paste_from_clipboard() -> String {
    std::process::Command::new("pbpaste")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default()
}

// ---------------------------------------------------------------- welcome

pub fn welcome(app: &mut CairnApp, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::SLATE)
                .inner_margin(egui::Margin::same(40)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(RichText::new("◭").size(54.0).color(theme::AMBER));
                ui.add_space(10.0);
                ui.label(RichText::new("Cairn").size(34.0).color(theme::TEXT).strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new("A private, portable memory for your AI.")
                        .size(15.0)
                        .color(theme::TEXT_DIM),
                );
                ui.add_space(28.0);

                theme::card().show(ui, |ui| {
                    ui.set_width(460.0);
                    ui.label(theme::title("Keep the version of you that lives inside an AI."));
                    ui.add_space(6.0);
                    ui.label(theme::subtitle(
                        "Cairn runs entirely on this Mac. Nothing is uploaded, nothing is trained on, \
                         and the memories are yours to edit, export or delete at any time.",
                    ));
                    ui.add_space(16.0);
                    if ui
                        .button(
                            RichText::new("Name your Cairn").size(15.0).color(theme::SLATE),
                        )
                        .clicked()
                    {
                        app.stage = Stage::Onboarding { step: 0 };
                    }
                    ui.add_space(6.0);
                    if ui.button("Unlock an existing vault").clicked() {
                        app.stage = Stage::Unlock;
                    }
                });

                ui.add_space(26.0);
                ui.label(
                    RichText::new("A cairn is a hand-built stack of stones that marks where you have been.")
                        .size(12.0)
                        .color(theme::TEXT_FAINT)
                        .italics(),
                );
            });
        });
}

// ------------------------------------------------------------- onboarding

pub fn onboarding(app: &mut CairnApp, ctx: &egui::Context, step: usize) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::SLATE)
                .inner_margin(egui::Margin::same(40)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.label(theme::label("STEP 1 OF 1 · SETTING UP"));
                ui.add_space(10.0);

                theme::card().show(ui, |ui| {
                    ui.set_width(520.0);

                    if step == 0 {
                        ui.label(theme::title("Name your Cairn"));
                        ui.add_space(4.0);
                        ui.label(theme::subtitle(
                            "Pick something that means something to you — a person, a place, a memory.",
                        ));
                        ui.add_space(18.0);

                        ui.label(theme::label("THE NAME FOR YOUR COMPANION"));
                        ui.add_space(4.0);
                        ui.add(
                            TextEdit::singleline(&mut app.ob_companion_name)
                                .hint_text("Sam, Indigo, the Keeper…")
                                .desired_width(f32::INFINITY)
                                .font(egui::TextStyle::Body),
                        );

                        ui.add_space(16.0);
                        ui.label(theme::label("YOUR NAME"));
                        ui.add_space(4.0);
                        ui.add(
                            TextEdit::singleline(&mut app.ob_display_name)
                                .hint_text("What should we call you?")
                                .desired_width(f32::INFINITY)
                                .font(egui::TextStyle::Body),
                        );
                    } else {
                        let (question, hint, placeholder) = QUESTIONS[step];
                        ui.label(theme::title(question));
                        ui.add_space(4.0);
                        ui.label(theme::subtitle(hint));
                        ui.add_space(18.0);
                        ui.add(
                            TextEdit::multiline(&mut app.ob_answers[step])
                                .hint_text(placeholder)
                                .desired_width(f32::INFINITY)
                                .desired_rows(4)
                                .font(egui::TextStyle::Body),
                        );
                    }

                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        if step > 0 && ui.button("Back").clicked() {
                            app.stage = Stage::Onboarding { step: step - 1 };
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if step == 0 {
                                "Next"
                            } else if step == QUESTIONS.len() - 1 {
                                "Create my vault"
                            } else {
                                "Continue"
                            };
                            let can_advance = if step == 0 {
                                !app.ob_companion_name.trim().is_empty()
                                    && !app.ob_display_name.trim().is_empty()
                            } else {
                                !app.ob_answers[step].trim().is_empty()
                            };
                            let button = ui.add_enabled(
                                can_advance,
                                egui::Button::new(
                                    RichText::new(label).size(14.0).color(theme::SLATE),
                                )
                                .fill(theme::AMBER)
                                .stroke(Stroke::NONE),
                            );
                            if button.clicked() {
                                if step == 0 {
                                    app.stage = Stage::Onboarding { step: 1 };
                                } else if step == QUESTIONS.len() - 1 {
                                    app.create_vault();
                                } else {
                                    app.stage = Stage::Onboarding { step: step + 1 };
                                }
                            }
                        });
                    });
                });

                ui.add_space(18.0);
                // Progress dots.
                ui.horizontal(|ui| {
                    for i in 0..QUESTIONS.len() + 1 {
                        let filled = i <= step;
                        let colour = if filled { theme::AMBER } else { theme::TEXT_FAINT };
                        ui.label(RichText::new("●").size(if i == step { 11.0 } else { 8.0 }).color(colour));
                        ui.add_space(2.0);
                    }
                });
            });
        });
}

// --------------------------------------------------------------- recovery

pub fn recovery(app: &mut CairnApp, ctx: &egui::Context) {
    let Stage::Recovery { phrase } = app.stage.clone() else {
        return;
    };

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::SLATE)
                .inner_margin(egui::Margin::same(40)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                theme::card().show(ui, |ui| {
                    ui.set_width(560.0);
                    ui.label(theme::title("Write this down"));
                    ui.add_space(4.0);
                    ui.label(theme::subtitle(
                        "These 24 words are the only way back into your vault. They are shown once and \
                         are never stored — not by us, not anywhere. Lose them and the memories are gone.",
                    ));
                    ui.add_space(16.0);

                    theme::inner_card().show(ui, |ui| {
                        ui.set_width(f32::INFINITY);
                        let mut words = phrase.split(' ').collect::<Vec<_>>();
                        for chunk in words.chunks(6) {
                            ui.horizontal(|ui| {
                                for w in chunk {
                                    ui.label(
                                        RichText::new(*w)
                                            .size(14.0)
                                            .color(theme::AMBER)
                                            .monospace(),
                                    );
                                }
                            });
                        }
                    });

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.button("Copy the phrase").clicked() {
                            copy_to_clipboard(&phrase);
                            app.notice = Some("Phrase copied to the clipboard.".into());
                        }
                        ui.add_space(6.0);
                        ui.label(theme::label("Keep it offline. A password manager is ideal."));
                    });

                    ui.add_space(16.0);
                    ui.checkbox(
                        &mut app.phrase_confirmed,
                        RichText::new("I have written these words down somewhere safe.")
                            .color(theme::TEXT),
                    );

                    ui.add_space(14.0);
                    let button = ui.add_enabled(
                        app.phrase_confirmed,
                        egui::Button::new(
                            RichText::new("Open my vault").size(14.0).color(theme::SLATE),
                        )
                        .fill(theme::AMBER)
                        .stroke(Stroke::NONE),
                    );
                    if button.clicked() {
                        app.seed_starter_memories();
                        app.stage = Stage::Main;
                        app.refresh();
                        app.start_mcp();
                    }
                });
            });
        });
}

// ----------------------------------------------------------------- unlock

pub fn unlock(app: &mut CairnApp, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::SLATE)
                .inner_margin(egui::Margin::same(40)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(70.0);
                ui.label(RichText::new("◭").size(44.0).color(theme::AMBER));
                ui.add_space(14.0);
                ui.label(theme::title("Unlock your vault"));
                ui.add_space(4.0);
                ui.label(theme::subtitle(
                    "Enter your 24-word recovery phrase. It is used to derive the key and is never stored.",
                ));
                ui.add_space(20.0);

                theme::card().show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.add(
                        TextEdit::multiline(&mut app.unlock_input)
                            .hint_text("twenty four words, separated by spaces")
                            .desired_width(f32::INFINITY)
                            .desired_rows(3)
                            .font(egui::TextStyle::Body),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Paste from clipboard").clicked() {
                            app.unlock_input = paste_from_clipboard();
                        }
                        ui.add_space(6.0);
                        if ui.button("Start again").clicked() {
                            app.stage = Stage::Welcome;
                            app.unlock_error = None;
                        }
                    });

                    if let Some(e) = &app.unlock_error {
                        ui.add_space(10.0);
                        ui.label(RichText::new(e).color(theme::DANGER));
                    }

                    ui.add_space(14.0);
                    let button = ui.add_enabled(
                        !app.unlock_input.trim().is_empty(),
                        egui::Button::new(
                            RichText::new("Unlock").size(14.0).color(theme::SLATE),
                        )
                        .fill(theme::AMBER)
                        .stroke(Stroke::NONE),
                    );
                    if button.clicked() {
                        app.unlock();
                    }
                });
            });
        });
}

// ------------------------------------------------------------------- chat

pub fn chat(app: &mut CairnApp, ui: &mut egui::Ui) {
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if app.messages.is_empty() && app.streaming.is_none() {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("◭").size(40.0).color(theme::AMBER));
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("Ask {} anything.", app.companion_name))
                            .size(19.0)
                            .color(theme::TEXT),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Answers are grounded in your own memories, and every answer shows you \
                             exactly which memories it used.",
                        )
                        .size(13.0)
                        .color(theme::TEXT_DIM),
                    );
                });
                ui.add_space(30.0);
            }

            let history = app.messages.clone();
            for msg in &history {
                message_bubble(app, ui, msg);
            }

            if let Some(stream) = &app.streaming {
                message_bubble(app, ui, &cairn_core::model::ChatMessage {
                    id: "streaming".into(),
                    role: "assistant".into(),
                    text: stream.clone(),
                    atom_refs: Vec::new(),
                    created_at: String::new(),
                });
            }

            ui.add_space(8.0);
        });

    ui.add_space(6.0);

    // The composer.
    theme::card().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::multiline(&mut app.chat_input)
                    .hint_text("Say something…")
                    .desired_width(f32::INFINITY)
                    .desired_rows(2)
                    .font(egui::TextStyle::Body),
            );
            let button = ui.add_enabled(
                !app.chat_busy && !app.chat_input.trim().is_empty(),
                egui::Button::new(
                    RichText::new(if app.chat_busy { "…" } else { "Send" })
                        .size(13.5)
                        .color(theme::SLATE),
                )
                .fill(theme::AMBER)
                .stroke(Stroke::NONE),
            );
            if button.clicked() {
                app.send_question();
            }
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Your memories are read on-device to answer. Nothing is sent anywhere.",
            )
            .size(11.0)
            .color(theme::TEXT_FAINT),
        );
    });
}

fn message_bubble(app: &mut CairnApp, ui: &mut egui::Ui, msg: &cairn_core::model::ChatMessage) {
    let is_user = msg.role == "user";
    ui.add_space(6.0);

    let frame = if is_user {
        egui::Frame::new()
            .fill(theme::SLATE_CARD)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 10))
    } else {
        egui::Frame::new()
            .fill(amber_tinted())
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 10))
    };

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width() - 28.0);
        if !is_user {
            ui.label(RichText::new(&app.companion_name).size(11.5).color(theme::AMBER).strong());
        }
        ui.label(RichText::new(&msg.text).size(14.0).color(theme::TEXT));
    });

    // Provenance: the atoms this answer leaned on. The closure only runs when the
    // header is expanded, so the panel is drawn exactly when it is open.
    if !is_user && !msg.atom_refs.is_empty() {
        let label = format!("Why I know this · {} memories", msg.atom_refs.len());
        let refs = msg.atom_refs.clone();
        let atoms: Vec<cairn_core::model::Atom> = app
            .atoms
            .iter()
            .filter(|a| refs.contains(&a.atom_id))
            .cloned()
            .collect();

        egui::CollapsingHeader::new(RichText::new(label).size(11.5).color(theme::TEXT_FAINT))
            .default_open(false)
            .show(ui, |ui| {
                for atom in atoms {
                    theme::inner_card().show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("[{}]", atom.atom_id))
                                .size(11.0)
                                .color(theme::AMBER)
                                .monospace(),
                        );
                        ui.label(RichText::new(&atom.text).size(12.5).color(theme::TEXT_DIM));
                        if !atom.provenance.artifact_ids.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "from {}",
                                    atom.provenance.artifact_ids.join(", ")
                                ))
                                .size(10.5)
                                .color(theme::TEXT_FAINT),
                            );
                        }
                    });
                    ui.add_space(4.0);
                }
            });
    }
}

fn amber_tinted() -> egui::Color32 {
    egui::Color32::from_rgb(0x1E, 0x1C, 0x18)
}

// ------------------------------------------------------------------ vault

pub fn vault(app: &mut CairnApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::title("Your sources"));
        ui.add_space(8.0);
        ui.label(theme::subtitle("Everything Cairn has read. Nothing leaves this Mac."));
    });
    ui.add_space(14.0);

    // Import controls.
    theme::card().show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui
                .button(
                    RichText::new("+  Import a file")
                        .size(13.5)
                        .color(theme::SLATE),
                )
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Everything", &["json", "zip", "txt", "md", "pdf", "docx", "csv", "html", "rtf"])
                    .add_filter("ChatGPT export", &["json", "zip"])
                    .add_filter("Claude export", &["json", "zip"])
                    .add_filter("Documents", &["txt", "md", "pdf", "docx", "csv", "html", "rtf"])
                    .pick_file()
                {
                    app.start_import(path);
                }
            }
            if ui.button("+  Paste text").clicked() {
                app.tab = Tab::Vault;
                app.notice = Some("Use the paste box below to add text directly.".into());
            }
            if ui.button("+  Watched folder").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.watched_folder = Some(dir);
                    app.notice = Some("Folder set. Use Import to bring files in from it.".into());
                }
            }
            if let Some(folder) = &app.watched_folder {
                ui.label(theme::label(&format!("watching {}", folder.display())));
            }
        });

        if let Some(label) = &app.import_label {
            ui.add_space(10.0);
            let (fraction, detail) = app.import_progress.clone();
            ui.label(
                RichText::new(format!("{label} — {detail}"))
                    .size(12.0)
                    .color(theme::AMBER),
            );
            ui.add(
                egui::ProgressBar::new(fraction as f32)
                    .desired_width(f32::INFINITY)
                    .fill(theme::AMBER),
            );
        }
    });

    ui.add_space(14.0);

    // The paste box.
    theme::card().show(ui, |ui| {
        ui.label(theme::label("PASTE OR TYPE SOMETHING WORTH KEEPING"));
        ui.add_space(6.0);
        let mut text = String::new();
        ui.add(
            TextEdit::multiline(&mut text)
                .hint_text("Paste a note, a journal entry, a message, a thought…")
                .desired_width(f32::INFINITY)
                .desired_rows(4),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Paste from clipboard").clicked() {
                text = paste_from_clipboard();
            }
            let enabled = !text.trim().is_empty();
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(
                        RichText::new("Keep this").size(13.0).color(theme::SLATE),
                    )
                    .fill(theme::AMBER)
                    .stroke(Stroke::NONE),
                )
                .clicked()
            {
                app.start_paste(text);
            }
        });
    });

    ui.add_space(14.0);

    // The artifact list.
    if app.artifacts.is_empty() {
        ui.label(
            RichText::new("No sources yet. Import a chat export, a document, or paste something above.")
                .size(13.0)
                .color(theme::TEXT_FAINT),
        );
        return;
    }

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let artifacts = app.artifacts.clone();
        for artifact in &artifacts {
            theme::card().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&artifact.title)
                            .size(13.5)
                            .color(theme::TEXT)
                            .strong(),
                    );
                    ui.label(theme::label(&format!("· {}", artifact.kind.as_str())));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut private = artifact.private;
                        if ui
                            .checkbox(
                                &mut private,
                                RichText::new("private").size(11.5).color(theme::TEXT_DIM),
                            )
                            .changed()
                        {
                            if let Some(vault) = app.vault.clone() {
                                let v = vault.lock();
                                let _ = v.set_artifact_private(&artifact.artifact_id, private);
                            }
                            app.refresh();
                        }
                        if ui.button("delete").clicked() {
                            if let Some(vault) = app.vault.clone() {
                                let v = vault.lock();
                                let _ = v.delete_artifact(&artifact.artifact_id);
                            }
                            app.refresh();
                        }
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {} bytes · {} memories",
                        artifact.source,
                        &artifact.captured_at[..artifact.captured_at.len().min(19)],
                        artifact.bytes,
                        artifact.atom_ids.len()
                    ))
                    .size(11.0)
                    .color(theme::TEXT_FAINT),
                );
            });
            ui.add_space(6.0);
        }
    });
}

// --------------------------------------------------------------- memories

pub fn memories(app: &mut CairnApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::title("Memories"));
        ui.add_space(8.0);
        ui.label(theme::subtitle("Each one is small, sourced, and yours to correct."));
    });
    ui.add_space(12.0);

    // Filters.
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut app.atom_search)
                .hint_text("Search memories…")
                .desired_width(260.0),
        );
        ui.checkbox(
            &mut app.show_review_only,
            RichText::new("needs review").size(12.0).color(theme::TEXT_DIM),
        );
        ui.add_space(6.0);
        if ui.button("clear").clicked() {
            app.atom_search.clear();
            app.atom_kind_filter = None;
            app.show_review_only = false;
        }
    });

    ui.horizontal(|ui| {
        for kind in [
            AtomKind::Fact,
            AtomKind::Preference,
            AtomKind::Relationship,
            AtomKind::Belief,
            AtomKind::Goal,
            AtomKind::Skill,
        ] {
            let selected = app.atom_kind_filter == Some(kind);
            let colour = theme::kind_colour(kind.as_str());
            let text = RichText::new(kind.as_str())
                .size(11.5)
                .color(if selected { theme::TEXT } else { colour });
            if ui.selectable_label(selected, text).clicked() {
                app.atom_kind_filter = if selected { None } else { Some(kind) };
            }
            ui.add_space(4.0);
        }
    });

    ui.add_space(10.0);

    let search = app.atom_search.to_lowercase();
    let filtered: Vec<cairn_core::model::Atom> = app
        .atoms
        .iter()
        .filter(|a| {
            if app.show_review_only && a.provenance.human_reviewed {
                return false;
            }
            if let Some(kind) = app.atom_kind_filter {
                if a.kind != kind {
                    return false;
                }
            }
            if !search.is_empty() && !a.text.to_lowercase().contains(&search) {
                return false;
            }
            true
        })
        .cloned()
        .collect();

    ui.horizontal_top(|ui| {
        // The list.
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(ui.available_height() - 8.0)
            .show(ui, |ui| {
                if filtered.is_empty() {
                    ui.label(
                        RichText::new("Nothing matches.")
                            .size(13.0)
                            .color(theme::TEXT_FAINT),
                    );
                }
                for atom in &filtered {
                    let selected = app.selected_atom.as_deref() == Some(atom.atom_id.as_str());
                    let frame = egui::Frame::new()
                        .fill(if selected {
                            theme::SLATE_CARD
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .stroke(if selected {
                            Stroke::new(1.0, theme::AMBER_DIM)
                        } else {
                            Stroke::NONE
                        });

                    let response = frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(atom.kind.as_str())
                                    .size(10.5)
                                    .color(theme::kind_colour(atom.kind.as_str())),
                            );
                            ui.label(
                                RichText::new(format!("{:.0}%", atom.confidence * 100.0))
                                    .size(10.5)
                                    .color(theme::TEXT_FAINT),
                            );
                            if atom.sensitivity != Sensitivity::Public {
                                ui.label(
                                    RichText::new(atom.sensitivity.as_str())
                                        .size(10.5)
                                        .color(theme::sensitivity_colour(atom.sensitivity.as_str())),
                                );
                            }
                            if !atom.provenance.human_reviewed {
                                ui.label(
                                    RichText::new("unreviewed")
                                        .size(10.0)
                                        .color(theme::AMBER_DIM),
                                );
                            }
                            if atom.hidden {
                                ui.label(
                                    RichText::new("hidden").size(10.0).color(theme::TEXT_FAINT),
                                );
                            }
                        });
                        ui.label(RichText::new(&atom.text).size(13.0).color(theme::TEXT));
                    });

                    if response.response.clicked() {
                        app.selected_atom = Some(atom.atom_id.clone());
                        app.edit_text = atom.text.clone();
                        app.edit_reason.clear();
                    }
                    ui.add_space(2.0);
                }
            });

        ui.add_space(10.0);

        // The detail panel — Brain Surgery.
        ui.vertical(|ui| {
            ui.set_width(320.0);
            let Some(atom) = app
                .atoms
                .iter()
                .find(|a| Some(a.atom_id.as_str()) == app.selected_atom.as_deref())
                .cloned()
            else {
                theme::inner_card().show(ui, |ui| {
                    ui.label(theme::label("SELECT A MEMORY"));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Then you can edit it, hide it, retire it, merge it with another, or \
                             split it in two. Every change keeps the history.",
                        )
                        .size(12.0)
                        .color(theme::TEXT_FAINT),
                    );
                });
                return;
            };

            theme::card().show(ui, |ui| {
                ui.label(theme::label(&atom.atom_id));
                ui.label(
                    RichText::new(atom.kind.as_str())
                        .size(11.5)
                        .color(theme::kind_colour(atom.kind.as_str())),
                );
                ui.add_space(8.0);

                ui.label(theme::label("TEXT"));
                ui.add(
                    TextEdit::multiline(&mut app.edit_text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(4),
                );
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut app.edit_reason)
                        .hint_text("why are you changing this? (kept in the history)")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);
                if ui
                    .button(
                        RichText::new("Save the correction").size(12.5).color(theme::SLATE),
                    )
                    .clicked()
                {
                    app.edit_atom(&atom.atom_id, &app.edit_text.clone(), &app.edit_reason.clone());
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if ui.button("Hide").clicked() {
                        app.toggle_hide(&atom.atom_id);
                    }
                    if ui.button("Retire").clicked() {
                        app.retire_atom(&atom.atom_id);
                    }
                    if ui.button("Accept").clicked() {
                        app.accept_atom(&atom.atom_id);
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        app.delete_atom(&atom.atom_id);
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(theme::label("HISTORY"));
                let revisions = app.revisions(&atom.atom_id);
                if revisions.is_empty() {
                    ui.label(
                        RichText::new("No edits yet.")
                            .size(11.5)
                            .color(theme::TEXT_FAINT),
                    );
                }
                for (rev, text, when, reason) in revisions {
                    theme::inner_card().show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("rev {rev} · {when}"))
                                .size(10.5)
                                .color(theme::TEXT_FAINT),
                        );
                        ui.label(RichText::new(text).size(12.0).color(theme::TEXT_DIM));
                        if !reason.is_empty() {
                            ui.label(
                                RichText::new(reason).size(10.5).color(theme::TEXT_FAINT).italics(),
                            );
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        });
    });
}

// --------------------------------------------------------------- patterns

pub fn patterns(app: &mut CairnApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::title("Patterns"));
        ui.add_space(8.0);
        ui.label(theme::subtitle("The themes that keep coming back."));
    });
    ui.add_space(14.0);

    if app.patterns.is_empty() {
        theme::card().show(ui, |ui| {
            ui.label(
                RichText::new("No patterns yet.")
                    .size(14.0)
                    .color(theme::TEXT),
            );
            ui.label(
                RichText::new(
                    "Import some sources and distil them. Cairn groups the memories that belong \
                     together and names each group.",
                )
                .size(12.5)
                .color(theme::TEXT_DIM),
            );
        });
        return;
    }

    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for pattern in &app.patterns {
            theme::card().show(ui, |ui| {
                ui.label(
                    RichText::new(&pattern.title)
                        .size(16.0)
                        .color(theme::TEXT)
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(&pattern.summary).size(13.0).color(theme::TEXT_DIM));
                if !pattern.atom_ids.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "{} memories: {}",
                            pattern.atom_ids.len(),
                            pattern.atom_ids.join(", ")
                        ))
                        .size(10.5)
                        .color(theme::TEXT_FAINT),
                    );
                }
            });
            ui.add_space(8.0);
        }
    });
}

// ---------------------------------------------------------------- exports

pub fn exports(app: &mut CairnApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(theme::title("Exports"));
        ui.add_space(8.0);
        ui.label(theme::subtitle("Four versions of you, for four different audiences."));
    });
    ui.add_space(14.0);

    // Tier picker.
    ui.horizontal(|ui| {
        for tier in ExportTier::all() {
            let selected = app.export_tier == tier;
            let text = RichText::new(tier.title())
                .size(12.5)
                .color(if selected { theme::TEXT } else { theme::TEXT_DIM });
            if ui.selectable_label(selected, text).clicked() {
                app.export_tier = tier;
                app.export_text = None;
            }
            ui.add_space(4.0);
        }
    });

    ui.add_space(4.0);
    ui.label(theme::subtitle(app.export_tier.audience()));

    ui.add_space(12.0);

    theme::card().show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui
                .button(
                    RichText::new("Build this export")
                        .size(13.0)
                        .color(theme::SLATE),
                )
                .clicked()
            {
                app.build_export();
            }
            ui.checkbox(
                &mut app.export_include_private,
                RichText::new("include medical, financial and legal memories")
                    .size(12.0)
                    .color(theme::TEXT_DIM),
            );
        });

        let export_text = app.export_text.clone();
        if let Some(text) = &export_text {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    copy_to_clipboard(text);
                    app.notice = Some("Export copied to the clipboard.".into());
                }
                if ui.button("Save as text file…").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format!(
                            "cairn-{}.txt",
                            app.export_tier.title().to_lowercase().replace(' ', "-")
                        ))
                        .save_file()
                    {
                        app.save_export_text(&path);
                    }
                }
                if ui.button("Save portable JSON…").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("cairn-portable-memory.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                    {
                        app.save_portable_json(&path);
                    }
                }
                if !app.export_cited.is_empty() {
                    ui.label(theme::label(&format!(
                        "grounded in {} memories",
                        app.export_cited.len()
                    )));
                }
            });

            ui.add_space(10.0);
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width() - 16.0);
                    ui.label(RichText::new(text).size(13.0).color(theme::TEXT));
                });
        }
    });

    ui.add_space(14.0);

    theme::card().show(ui, |ui| {
        ui.label(theme::label("PORTABLE FORMAT"));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Cairn writes the AI Memory Portability Standard v0.1 — the open schema for \
                 portable AI memory — so your export can be read by other tools, not just this one.",
            )
            .size(12.5)
            .color(theme::TEXT_DIM),
        );
    });
}

// --------------------------------------------------------------- settings

pub fn settings(app: &mut CairnApp, ui: &mut egui::Ui) {
    ui.label(theme::title("Settings"));
    ui.add_space(14.0);

    // MCP.
    theme::card().show(ui, |ui| {
        ui.label(theme::title("Connect an AI"));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Cairn runs an MCP server on this Mac only. Point any MCP client at it and it can \
                 read your memories — with your permission, and only the parts you grant.",
            )
            .size(12.5)
            .color(theme::TEXT_DIM),
        );
        ui.add_space(12.0);

        match mcp_url() {
            Some(url) => {
                theme::inner_card().show(ui, |ui| {
                    ui.set_width(f32::INFINITY);
                    ui.label(theme::label("SERVER ADDRESS"));
                    ui.label(RichText::new(&url).size(13.0).color(theme::AMBER).monospace());
                });
                ui.add_space(10.0);
            }
            None => {
                ui.label(
                    RichText::new("The server is starting…").size(12.5).color(theme::TEXT_FAINT),
                );
            }
        }

        ui.add_space(10.0);
        ui.label(theme::label("CREATE A TOKEN"));
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut app.new_token_label)
                .hint_text("What is this client called?")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for scope in [
                cairn_mcp::SCOPE_SUMMARY,
                cairn_mcp::SCOPE_RECALL,
                cairn_mcp::SCOPE_CAPTURE,
                cairn_mcp::SCOPE_FULL_MIRROR,
            ] {
                let mut on = app.new_token_scopes.iter().any(|s| s == scope);
                if ui.checkbox(&mut on, RichText::new(scope).size(11.5)).changed() {
                    if on {
                        app.new_token_scopes.push(scope.to_string());
                    } else {
                        app.new_token_scopes.retain(|s| s != scope);
                    }
                }
                ui.add_space(8.0);
            }
        });
        ui.add_space(8.0);
        if ui
            .button(
                RichText::new("Create token").size(13.0).color(theme::SLATE),
            )
            .clicked()
        {
            app.create_token();
        }

        if let Some(token) = &app.last_token {
            ui.add_space(10.0);
            theme::inner_card().show(ui, |ui| {
                ui.set_width(f32::INFINITY);
                ui.label(theme::label("YOUR TOKEN — COPY IT NOW"));
                ui.label(RichText::new(token).size(12.5).color(theme::AMBER).monospace());
                ui.add_space(6.0);
                if ui.button("Copy token").clicked() {
                    copy_to_clipboard(token);
                    app.notice = Some("Token copied.".into());
                }
                ui.label(
                    RichText::new("It is shown once and stored only as a hash.")
                        .size(10.5)
                        .color(theme::TEXT_FAINT),
                );
            });
        }

        ui.add_space(12.0);
        ui.label(theme::label("TOKENS"));
        ui.add_space(4.0);
        if app.mcp_tokens.is_empty() {
            ui.label(
                RichText::new("No tokens yet.").size(12.0).color(theme::TEXT_FAINT),
            );
        }
        let tokens = app.mcp_tokens.clone();
        for (id, label, scopes, created) in &tokens {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(13.0).color(theme::TEXT));
                ui.label(theme::label(&format!("· {}", scopes.join(", "))));
                ui.label(theme::label(&format!("· {}", &created[..created.len().min(10)])));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("revoke").clicked() {
                        app.revoke_token(id);
                    }
                });
            });
        }
    });

    ui.add_space(12.0);

    // Privacy.
    theme::card().show(ui, |ui| {
        ui.label(theme::title("Privacy"));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Cairn makes no outbound network connections. There is no analytics, no telemetry \
                 and no crash reporting. The only listener is the MCP server above, which binds \
                 to 127.0.0.1 and cannot be reached from the network.",
            )
            .size(12.5)
            .color(theme::TEXT_DIM),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(theme::label("VAULT LOCATION"));
            ui.label(
                RichText::new(
                    cairn_core::store::default_paths()
                        .root
                        .to_string_lossy()
                        .to_string(),
                )
                .size(11.5)
                .color(theme::TEXT_FAINT),
            );
        });
    });

    ui.add_space(12.0);

    // Danger zone.
    theme::card().show(ui, |ui| {
        ui.label(theme::title("Erase everything"));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Deletes every memory, every source, every embedding and every token on this \
                 machine. There is no soft delete and no recovery. Export first if you might \
                 want any of it back.",
            )
            .size(12.5)
            .color(theme::TEXT_DIM),
        );
        ui.add_space(10.0);
        let mut confirmed = false;
        ui.checkbox(
            &mut confirmed,
            RichText::new("I understand this cannot be undone.").color(theme::DANGER),
        );
        if ui
            .add_enabled(
                confirmed,
                egui::Button::new(
                    RichText::new("Erase the vault").size(13.0).color(theme::DANGER),
                )
                .fill(egui::Color32::from_rgb(0x3A, 0x1E, 0x1E))
                .stroke(Stroke::new(1.0, theme::DANGER)),
            )
            .clicked()
        {
            app.erase_everything();
        }
    });
}
