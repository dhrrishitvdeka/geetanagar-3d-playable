use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Stroke, Vec2};
use geet_data::{class_id, GeoData};
use geet_render::RenderStats;
use geet_sim::quests::ToastKind;
use geet_sim::state::QuestStatus;
use geet_sim::{CameraMode, Simulation};
use geet_world::QualityPreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuScreen {
    None,
    Title,
    Pause,
    Journal,
    Inventory,
    Map,
    Help,
}

#[derive(Debug, Default)]
pub struct UiActions {
    pub start_new_game: bool,
    pub continue_game: bool,
    pub resume_game: bool,
    pub save_game: bool,
    pub quit_game: bool,
    pub dialogue_advance: bool,
    pub dialogue_choice: Option<usize>,
    pub use_item: Option<String>,
    pub buy_item: Option<String>,
    pub close_shop: bool,
    pub quality_changed: Option<QualityPreset>,
    pub teleport_to: Option<(f32, f32)>,
    }

pub fn is_ui_blocking(menu: MenuScreen, sim: &Simulation) -> bool {
    menu != MenuScreen::None || sim.dialogue.is_some() || sim.shop_session.is_some()
}

fn format_clock(hour: f32) -> String {
    let total_mins = (hour * 60.0).round() as i32;
    let h24 = (total_mins / 60).clamp(0, 23);
    let m = total_mins % 60;
    let suffix = if h24 >= 12 { "pm" } else { "am" };
    let h12 = match h24 % 12 {
        0 => 12,
        v => v,
    };
    format!("{h12}:{m:02} {suffix}")
}

pub fn draw_ui(
    ctx: &egui::Context,
    sim: &Simulation,
    geo: &GeoData,
    menu: &mut MenuScreen,
    has_save: bool,
    started: bool,
    quality: QualityPreset,
    stats: &RenderStats,
    fps: f32,
    show_perf: bool,
) -> UiActions {
    let mut actions = UiActions::default();

    // Title screen overlay
    if *menu == MenuScreen::Title {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgba_unmultiplied(10, 14, 18, 170)))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.22);
                    ui.label(
                        RichText::new("GEETANAGAR 3D")
                            .font(FontId::proportional(44.0))
                            .strong()
                            .color(Color32::from_rgb(245, 224, 165)),
                    );
                    ui.label(
                        RichText::new("Geetanagar  |  Narikalbari  |  Zoo Road, Guwahati")
                            .font(FontId::proportional(16.0))
                            .color(Color32::from_rgb(200, 210, 220)),
                    );
                    ui.add_space(28.0);

                    if has_save
                        && ui
                            .add_sized([220.0, 40.0], egui::Button::new("Continue"))
                            .clicked()
                    {
                        actions.continue_game = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add_sized([220.0, 40.0], egui::Button::new("New Game"))
                        .clicked()
                    {
                        actions.start_new_game = true;
                    }
                    ui.add_space(14.0);

                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 240.0).max(0.0) * 0.5);
                        ui.label("Quality:");
                        for (q, label) in [
                            (QualityPreset::Low, "Low"),
                            (QualityPreset::Medium, "Medium"),
                            (QualityPreset::High, "High"),
                        ] {
                            if ui.selectable_label(quality == q, label).clicked() && quality != q {
                                actions.quality_changed = Some(q);
                            }
                        }
                    });

                    ui.add_space(16.0);
                    if ui
                        .add_sized([220.0, 34.0], egui::Button::new("Quit"))
                        .clicked()
                    {
                        actions.quit_game = true;
                    }
                });
            });
        return actions;
    }

    // In-game HUD (always visible when started)
    if started {
        // Top-left status bar
        egui::Area::new(egui::Id::new("hud_top_left"))
            .anchor(egui::Align2::LEFT_TOP, Vec2::new(14.0, 14.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(15, 18, 22, 185))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Day {}  |  {}",
                                    sim.state.day,
                                    format_clock(sim.state.time)
                                ))
                                .strong()
                                .color(Color32::from_rgb(240, 235, 220)),
                            );
                            ui.separator();
                            ui.label(
                                RichText::new(format!("Rs. {}", sim.state.money))
                                    .strong()
                                    .color(Color32::from_rgb(130, 225, 145)),
                            );
                        });
                        if let Some(ref wear) = sim.state.wear {
                            ui.label(
                                RichText::new(format!("Wearing: {wear}"))
                                    .size(12.0)
                                    .color(Color32::from_rgb(220, 195, 140)),
                            );
                        }
                        if show_perf {
                            ui.label(
                                RichText::new(format!(
                                    "{fps:.0} FPS  |  draws {}  |  chunks {}/{}  |  inst {}",
                                    stats.draw_calls,
                                    stats.visible_chunks,
                                    stats.visible_chunks + stats.culled_chunks,
                                    stats.visible_instances
                                ))
                                .size(11.0)
                                .monospace()
                                .color(Color32::from_rgb(150, 210, 255)),
                            );
                        }
                    });
            });

        // Bottom-left stamina bar
        egui::Area::new(egui::Id::new("hud_stamina"))
            .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(14.0, -14.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(15, 18, 22, 175))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let st = sim.player.stamina.clamp(0.0, 1.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Stamina").size(12.0));
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(130.0, 10.0),
                                egui::Sense::hover(),
                            );
                            ui.painter()
                                .rect_filled(rect, 4.0, Color32::from_rgb(40, 44, 52));
                            let fill = Rect::from_min_size(
                                rect.min,
                                Vec2::new(rect.width() * st, rect.height()),
                            );
                            let col = if st < 0.25 {
                                Color32::from_rgb(225, 90, 75)
                            } else {
                                Color32::from_rgb(110, 215, 130)
                            };
                            ui.painter().rect_filled(fill, 4.0, col);
                        });
                        let mode_txt = if sim.player.flying {
                            "Fly Mode [F2]  (Space/Ctrl)"
                        } else {
                            match sim.player.camera_mode {
                                CameraMode::ThirdPerson => "3rd Person [V]",
                                CameraMode::FirstPerson => "1st Person [V]",
                                CameraMode::Binocular => "Binoculars [E/Esc]",
                            }
                        };
                        ui.label(
                            RichText::new(format!("{mode_txt}  |  [M] Map  [J] Journal  [I] Bag  [H] Help"))
                                .size(11.0)
                                .color(Color32::from_rgb(185, 192, 202)),
                        );
                    });
            });

        // Center crosshair in 1st person / binocular
        if sim.player.camera_mode != CameraMode::ThirdPerson && !is_ui_blocking(*menu, sim) {
            egui::Area::new(egui::Id::new("crosshair"))
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                    let c = rect.center();
                    let p = ui.painter();
                    let stroke = Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
                    p.line_segment([Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x + 6.0, c.y)], stroke);
                    p.line_segment([Pos2::new(c.x, c.y - 6.0), Pos2::new(c.x, c.y + 6.0)], stroke);
                });
        }

        // Interaction prompt
        if *menu == MenuScreen::None && sim.dialogue.is_none() && sim.shop_session.is_none() {
            if let Some(prompt) = sim.nearest_interact_prompt(geo) {
                egui::Area::new(egui::Id::new("interact_prompt"))
                    .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -48.0))
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(15, 18, 22, 210))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("[E] {prompt}"))
                                        .strong()
                                        .size(15.0)
                                        .color(Color32::from_rgb(245, 225, 160)),
                                );
                            });
                    });
            }
        }

        // Toasts (top-right)
        if !sim.toasts.is_empty() {
            egui::Area::new(egui::Id::new("hud_toasts"))
                .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-14.0, 14.0))
                .show(ctx, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        for t in sim.toasts.iter().rev().take(4) {
                            let accent = match t.kind {
                                ToastKind::Quest => Color32::from_rgb(245, 210, 110),
                                ToastKind::Good => Color32::from_rgb(130, 225, 145),
                                ToastKind::Warn => Color32::from_rgb(240, 130, 100),
                                ToastKind::Info => Color32::from_rgb(175, 210, 245),
                            };
                            egui::Frame::NONE
                                .fill(Color32::from_rgba_unmultiplied(18, 22, 28, 215))
                                .stroke(Stroke::new(1.0_f32, accent))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(&t.text).strong().color(accent));
                                });
                            ui.add_space(4.0);
                        }
                    });
                });
        }
    }

    // Dialogue box
    if let Some(ref dlg) = sim.dialogue {
        egui::Area::new(egui::Id::new("dialogue_box"))
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -28.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(16, 20, 26, 235))
                    .stroke(Stroke::new(1.5_f32, Color32::from_rgb(220, 185, 110)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(560.0);
                        ui.label(
                            RichText::new(&dlg.speaker)
                                .strong()
                                .size(17.0)
                                .color(Color32::from_rgb(245, 215, 140)),
                        );
                        ui.add_space(6.0);
                        let line = dlg.lines.get(dlg.line_idx).map(|s| s.as_str()).unwrap_or("");
                        ui.label(RichText::new(line).size(15.0));
                        ui.add_space(10.0);
                        if dlg.choices.is_empty() {
                            if ui.button("Continue [E / Enter]").clicked() {
                                actions.dialogue_advance = true;
                            }
                        } else {
                            if dlg.line_idx + 1 >= dlg.lines.len() {
                            for (i, ch) in dlg.choices.iter().enumerate() {
                                if ui
                                    .add_enabled(!ch.disabled, egui::Button::new(format!("[{}] {}", i + 1, ch.text)))
                                    .clicked()
                                {
                                    actions.dialogue_choice = Some(i);
                                }
                            }
                            } else if ui.button("Continue [E / Enter]").clicked() {
                                actions.dialogue_advance = true;
                            }
                        }
                    });
            });
        return actions;
    }

    // Shop modal
    if let Some(ref shop) = sim.shop_session {
        egui::Window::new(&shop.title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("Your money: Rs. {}", sim.state.money));
                ui.separator();
                for item in &shop.items {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} (Rs. {})", item.name, item.price));
                        if ui.button("Buy").clicked() {
                            actions.buy_item = Some(item.id.clone());
                        }
                    });
                }
                ui.separator();
                if ui.button("Close [Esc]").clicked() {
                    actions.close_shop = true;
                }
            });
        return actions;
    }

    // Sub-menus
    match *menu {
        MenuScreen::Pause => {
            egui::Window::new("Paused")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(300.0);
                    if ui.add_sized([280.0, 32.0], egui::Button::new("Resume")).clicked() {
                        actions.resume_game = true;
                    }
                    if ui.add_sized([280.0, 32.0], egui::Button::new("Save Game")).clicked() {
                        actions.save_game = true;
                    }
                    ui.separator();
                    ui.label("Settings (saved automatically):");
                    // Note: actual mutation happens in main.rs via a small helper or we return flags;
                    // for immediate responsiveness, display current values here.
                    ui.label(format!("Mouse Sensitivity: {:.2}", sim.settings.sens));
                    ui.label(format!("Master Volume: {:.0}%", sim.settings.volume * 100.0));
                    ui.label(format!("FOV: {:.0} deg", sim.settings.fov));
                    ui.separator();
                    if ui.add_sized([280.0, 32.0], egui::Button::new("New Game")).clicked() {
                        actions.start_new_game = true;
                    }
                    if ui.add_sized([280.0, 32.0], egui::Button::new("Quit to Desktop")).clicked() {
                        actions.quit_game = true;
                    }
                });
        }
        MenuScreen::Journal => {
            egui::Window::new("Journal [J]")
                .collapsible(false)
                .default_size([520.0, 420.0])
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.heading("Quests");
                        for (id, q) in &sim.state.quests {
                            let badge = match q.status {
                                QuestStatus::Active => "[ACTIVE]",
                                QuestStatus::Done => "[DONE]",
                            };
                            ui.label(format!("{badge} {id} (step {})", q.step));
                        }
                        ui.separator();
                        ui.heading(format!("Friends ({})", sim.state.friends.len()));
                        for (_id, f) in &sim.state.friends {
                            ui.label(format!("{}: {} pts", f.name, f.points));
                        }
                        ui.separator();
                        ui.heading(format!("Discovered Places ({})", sim.state.discovered.len()));
                        for p in &sim.state.discovered {
                            ui.label(format!("- {p}"));
                        }
                    });
                    if ui.button("Close [J / Esc]").clicked() {
                        *menu = MenuScreen::None;
                    }
                });
        }
        MenuScreen::Inventory => {
            egui::Window::new("Inventory [I]")
                .collapsible(false)
                .default_size([400.0, 340.0])
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    if sim.state.inv.is_empty() {
                        ui.label("Your bag is empty. Visit shops along Mother Teresa Rd!");
                    } else {
                        for (id, qty) in &sim.state.inv {
                            ui.horizontal(|ui| {
                                ui.label(format!("{id} x{qty}"));
                                if ui.button("Use / Wear").clicked() {
                                    actions.use_item = Some(id.clone());
                                }
                            });
                        }
                    }
                    ui.separator();
                    if ui.button("Close [I / Esc]").clicked() {
                        *menu = MenuScreen::None;
                    }
                });
        }
        MenuScreen::Map => {
            egui::Window::new("Geetanagar - Narikalbari - Zoo Road Map [M]")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let size = Vec2::new(720.0, 520.0);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 6.0, Color32::from_rgb(24, 30, 34));

                    let [bx0, bx1, by0, by1] = geo.bounds;
                    let to_screen = |mx: f32, my: f32| -> Pos2 {
                        let u = (mx - bx0) / (bx1 - bx0);
                        let v = 1.0 - (my - by0) / (by1 - by0);
                        Pos2::new(rect.left() + u * rect.width(), rect.top() + v * rect.height())
                    };

                    // Sample terrain class grid
                    let cols = 96;
                    let rows = 72;
                    let cw = rect.width() / cols as f32;
                    let ch = rect.height() / rows as f32;
                    for j in 0..rows {
                        for i in 0..cols {
                            let mx = bx0 + (i as f32 + 0.5) / cols as f32 * (bx1 - bx0);
                            let my = by1 - (j as f32 + 0.5) / rows as f32 * (by1 - by0);
                            let c = match geo.cls_at(mx, my) {
                                class_id::ROAD => Color32::from_rgb(76, 80, 88),
                                class_id::BUILDING | class_id::SHOP => Color32::from_rgb(138, 122, 108),
                                class_id::PARK => Color32::from_rgb(56, 126, 66),
                                class_id::FIELD => Color32::from_rgb(156, 132, 92),
                                _ => Color32::from_rgb(42, 66, 46),
                            };
                            let r = Rect::from_min_size(
                                Pos2::new(rect.left() + i as f32 * cw, rect.top() + j as f32 * ch),
                                Vec2::new(cw + 0.6, ch + 0.6),
                            );
                            p.rect_filled(r, 0.0, c);
                        }
                    }

                    // Landmarks
                    for lm in &geo.labels {
                        let pt = to_screen(lm.x, lm.y);
                        p.circle_filled(pt, 2.3, Color32::from_rgb(250, 215, 120));
                    }

                    // Key district & landmark labels
                    let map_labels = [
                        ("Geetanagar", 120.0, 20.0),
                        ("Geeta Mandir", 49.5, -18.0),
                        ("Hatigarh", -860.0, -105.0),
                        ("Narikalbari", -960.0, -320.0),
                        ("Ambikagiri Nagar", -722.0, -485.0),
                        ("Zoo Rd Tiniali", -1253.0, 209.0),
                        ("RG Baruah Rd", -1135.0, -440.0),
                        ("Central Mall", -1058.0, -893.0),
                        ("Shraddhanjali Kanan", -1085.0, -1005.0),
                        ("Assam State Zoo", -760.0, -1090.0),
                    ];
                    for (txt, lx, ly) in map_labels {
                        let pt = to_screen(lx, ly);
                        p.text(
                            Pos2::new(pt.x + 5.0, pt.y - 6.0),
                            egui::Align2::LEFT_CENTER,
                            txt,
                            FontId::proportional(11.5),
                            Color32::from_rgb(250, 245, 225),
                        );
                    }

                    // Player marker
                    let pp = to_screen(sim.player.x, sim.player.y);
                    p.circle_filled(pp, 5.5, Color32::from_rgb(90, 210, 255));
                    p.circle_stroke(pp, 6.5, Stroke::new(1.5_f32, Color32::WHITE));

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Fast Travel:").strong());
                        let spots = [
                            ("Geetanagar Field", -24.5f32, -39.0f32),
                            ("Geeta Mandir", 49.5, -36.0),
                            ("Viewpoint", geo.viewpoint[0], geo.viewpoint[1] - 6.0),
                            ("Hatigarh Chariali", -860.0, -95.0),
                            ("Narikalbari", -960.0, -320.0),
                            ("Zoo Rd Tiniali", -1253.7, 198.0),
                            ("Central Mall", -1085.0, -893.0),
                            ("Shraddhanjali Kanan", -1085.0, -990.0),
                            ("Assam State Zoo Gate", -935.0, -1138.0),
                        ];
                        for (name, tx, ty) in spots {
                            if ui.small_button(name).clicked() {
                                actions.teleport_to = Some((tx, ty));
                            }
                        }
                    });
                    ui.add_space(4.0);
                    if ui.button("Close [M / Esc]").clicked() {
                        *menu = MenuScreen::None;
                    }
                });
        }
        MenuScreen::Help => {
            egui::Window::new("Controls [H]")
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("WASD / Arrows: Move");
                    ui.label("Mouse: Look (click view to lock pointer)");
                    ui.label("Shift: Sprint  |  C / Ctrl: Crouch  |  Space: Jump");
                    ui.label("E / F: Talk, Interact, Mount / Dismount");
                    ui.label("V: Toggle 1st / 3rd Person  |  F2: Toggle Fly / Walk");
                    ui.label("M: Map  |  J: Journal  |  I: Inventory  |  P: Photo");
                    ui.label("F3: Toggle FPS / GPU Stats  |  Esc: Pause");
                    if ui.button("Close [H / Esc]").clicked() {
                        *menu = MenuScreen::None;
                    }
                });
        }
        MenuScreen::None | MenuScreen::Title => {}
    }

    actions
}
