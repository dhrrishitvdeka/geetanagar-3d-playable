mod ui;

use anyhow::Context;
use geet_audio::{AudioEngine, ListenerState, SfxKind};
use geet_data::GeoData;
use geet_render::{RenderStats, Renderer};
use geet_sim::state::has_save;
use geet_sim::{PlayerInput, Simulation};
use geet_world::{BuiltWorld, QualityPreset};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::{draw_ui, is_ui_blocking, MenuScreen};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowAttributes, WindowId};

fn find_data_dir() -> PathBuf {
    let mut candidates = vec![
        PathBuf::from("data"),
        PathBuf::from("../data"),
        PathBuf::from("../../data"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join("data"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.join("geo.json").exists())
        .unwrap_or_else(|| PathBuf::from("data"))
}

fn map_sfx(name: &str) -> Option<SfxKind> {
    match name {
        "footstep_grass" => Some(SfxKind::FootstepGrass),
        "footstep_road" => Some(SfxKind::FootstepRoad),
        "jump" => Some(SfxKind::Jump),
        "pickup" | "interact" => Some(SfxKind::Interact),
        "coin" => Some(SfxKind::Coin),
        "quest" | "quest_complete" => Some(SfxKind::QuestComplete),
        "shutter" | "photo" | "photo_shutter" => Some(SfxKind::PhotoShutter),
        "kick" | "kick_ball" => Some(SfxKind::KickBall),
        "horn" | "horn_car" => Some(SfxKind::HornCar),
        "horn_auto" => Some(SfxKind::HornAuto),
        "horn_bike" => Some(SfxKind::HornBike),
        "bell" | "temple_bell" => Some(SfxKind::TempleBell),
        "conch" | "conch_shell" => Some(SfxKind::ConchShell),
        "pressure_cooker" => Some(SfxKind::PressureCooker),
        "school_bell" => Some(SfxKind::SchoolBell),
        "dhol" | "dhol_beat" => Some(SfxKind::DholBeat),
        "bark" | "dog_bark" => Some(SfxKind::DogBark),
        "ui_click" => Some(SfxKind::UiClick),
        _ => None,
    }
}

struct App {
    geo: GeoData,
    world: BuiltWorld,
    sim: Simulation,
    audio: AudioEngine,
    quality: QualityPreset,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    egui_renderer: Option<egui_wgpu::Renderer>,
    menu: MenuScreen,
    started: bool,
    pointer_locked: bool,
    right_dragging: bool,
    show_perf: bool,
    keys: HashSet<KeyCode>,
    look_dx: f32,
    look_dy: f32,
    jump_queued: bool,
    mount_queued: bool,
    last_frame: Instant,
    start_time: Instant,
    fps_smooth: f32,
    last_stats: RenderStats,
}

impl App {
    fn new(geo: GeoData, world: BuiltWorld, sim: Simulation, quality: QualityPreset) -> Self {
        let now = Instant::now();
        Self {
            geo,
            world,
            sim,
            audio: AudioEngine::new(),
            quality,
            window: None,
            renderer: None,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            egui_renderer: None,
            menu: MenuScreen::Title,
            started: false,
            pointer_locked: false,
            right_dragging: false,
            show_perf: false,
            keys: HashSet::new(),
            look_dx: 0.0,
            look_dy: 0.0,
            jump_queued: false,
            mount_queued: false,
            last_frame: now,
            start_time: now,
            fps_smooth: 60.0,
            last_stats: RenderStats::default(),
        }
    }

    fn set_pointer_lock(&mut self, lock: bool) {
        let Some(ref win) = self.window else {
            return;
        };
        if win.inner_size().width == 0 || win.inner_size().height == 0 {
            return;
        }
        if lock == self.pointer_locked {
            return;
        }
        if lock {
            let ok = win
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok();
            if ok {
                win.set_cursor_visible(false);
                self.pointer_locked = true;
            }
        } else {
            let _ = win.set_cursor_grab(CursorGrabMode::None);
            win.set_cursor_visible(true);
            self.pointer_locked = false;
        }
    }

    fn rebuild_world(&mut self, q: QualityPreset) {
        if q == self.quality {
            return;
        }
        self.quality = q;
        self.sim.set_quality(q);
        self.world = BuiltWorld::build(&self.geo, q);
        if let Some(ref mut r) = self.renderer {
            r.set_quality(q);
            r.upload_world(&self.world);
        }
    }

    fn handle_key(&mut self, code: KeyCode, pressed: bool, repeat: bool, event_loop: &ActiveEventLoop) {
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
            return;
        }
        if repeat {
            return;
        }

        if code == KeyCode::F3 {
            self.show_perf = !self.show_perf;
            return;
        }

        if !self.started {
            if code == KeyCode::Escape {
                event_loop.exit();
            }
            return;
        }

        // Dialogue hotkeys
        if let Some(ref dlg) = self.sim.dialogue {
            let num = match code {
                KeyCode::Digit1 => Some(0),
                KeyCode::Digit2 => Some(1),
                KeyCode::Digit3 => Some(2),
                KeyCode::Digit4 => Some(3),
                _ => None,
            };
            if let Some(idx) = num {
                if dlg.line_idx + 1 >= dlg.lines.len() && idx < dlg.choices.len() {
                    self.sim.choose_dialogue(idx, &self.geo, &self.world);
                    return;
                }
            }
            if code == KeyCode::KeyE || code == KeyCode::Enter || code == KeyCode::Space {
                if dlg.line_idx + 1 < dlg.lines.len() || dlg.choices.is_empty() {
                    self.sim.advance_dialogue();
                } else {
                    self.sim.choose_dialogue(0, &self.geo, &self.world);
                }
                return;
            }
            if code == KeyCode::Escape {
                self.sim.close_dialogue();
                return;
            }
            return;
        }

        if self.sim.shop_session.is_some() {
            if code == KeyCode::Escape {
                self.sim.shop_session = None;
            }
            return;
        }

        match code {
            KeyCode::Escape => {
                if self.menu != MenuScreen::None {
                    self.menu = MenuScreen::None;
                } else {
                    self.menu = MenuScreen::Pause;
                    self.set_pointer_lock(false);
                }
            }
            KeyCode::KeyM => {
                self.menu = if self.menu == MenuScreen::Map {
                    MenuScreen::None
                } else {
                    self.set_pointer_lock(false);
                    MenuScreen::Map
                };
            }
            KeyCode::KeyJ => {
                self.menu = if self.menu == MenuScreen::Journal {
                    MenuScreen::None
                } else {
                    self.set_pointer_lock(false);
                    MenuScreen::Journal
                };
            }
            KeyCode::KeyI => {
                self.menu = if self.menu == MenuScreen::Inventory {
                    MenuScreen::None
                } else {
                    self.set_pointer_lock(false);
                    MenuScreen::Inventory
                };
            }
            KeyCode::KeyH => {
                self.menu = if self.menu == MenuScreen::Help {
                    MenuScreen::None
                } else {
                    self.set_pointer_lock(false);
                    MenuScreen::Help
                };
            }
            KeyCode::KeyE | KeyCode::KeyF if self.menu == MenuScreen::None => {
                if self.sim.player.riding.is_some() {
                    self.mount_queued = true;
                } else {
                    self.sim.try_interact(&self.geo, &self.world);
                }
                if is_ui_blocking(self.menu, &self.sim) {
                    self.set_pointer_lock(false);
                }
            }
            KeyCode::KeyV if self.menu == MenuScreen::None => {
                use geet_sim::CameraMode;
                let next_mode = match self.sim.player.camera_mode {
                    CameraMode::ThirdPerson => CameraMode::FirstPerson,
                    CameraMode::FirstPerson | CameraMode::Binocular => CameraMode::ThirdPerson,
                };
                self.sim.player.set_camera_mode(next_mode);
            }
            KeyCode::F2 if self.menu == MenuScreen::None => {
                self.sim.toggle_fly(&self.geo, &self.world);
            }
            KeyCode::KeyP if self.menu == MenuScreen::None => {
                self.sim.take_photo();
            }
            KeyCode::Space if self.menu == MenuScreen::None => {
                self.jump_queued = true;
            }
            _ => {}
        }
    }

    fn update_and_render(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame).as_secs_f32();
        let dt = raw_dt.clamp(0.0, 0.05);
        self.last_frame = now;
        if raw_dt > 1e-5 {
            self.fps_smooth += 0.08 * ((1.0 / raw_dt).clamp(1.0, 999.0) - self.fps_smooth);
        }

        let blocking = is_ui_blocking(self.menu, &self.sim);
        if blocking {
            self.keys.clear();
            self.right_dragging = false;
        }
        if self.started && !blocking {
            let mut fwd = 0.0f32;
            let mut right = 0.0f32;
            if self.keys.contains(&KeyCode::KeyW) || self.keys.contains(&KeyCode::ArrowUp) {
                fwd += 1.0;
            }
            if self.keys.contains(&KeyCode::KeyS) || self.keys.contains(&KeyCode::ArrowDown) {
                fwd -= 1.0;
            }
            if self.keys.contains(&KeyCode::KeyD) || self.keys.contains(&KeyCode::ArrowRight) {
                right += 1.0;
            }
            if self.keys.contains(&KeyCode::KeyA) || self.keys.contains(&KeyCode::ArrowLeft) {
                right -= 1.0;
            }

            // Clamp total frame mouse delta to prevent camera explosion after a stutter
            let clamped_dx = self.look_dx.clamp(-180.0, 180.0);
            let clamped_dy = self.look_dy.clamp(-180.0, 180.0);
            let jump_active = if self.sim.player.flying {
                self.keys.contains(&KeyCode::Space)
            } else {
                self.jump_queued
            };

            let input = PlayerInput {
                move_fwd: fwd,
                move_right: right,
                look_dx: clamped_dx * 0.0022,
                look_dy: clamped_dy * 0.0022,
                sprint: self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight),
                crouch: self.keys.contains(&KeyCode::KeyC)
                    || self.keys.contains(&KeyCode::ControlLeft),
                jump: jump_active,
                interact: false,
                mount_toggle: self.mount_queued,
            };
            self.sim.step(dt, &input, &self.geo, &self.world);
        }
        self.look_dx = 0.0;
        self.look_dy = 0.0;
        self.jump_queued = false;
        self.mount_queued = false;

        // Update audio listener & flush SFX queue
        self.audio.update_listener(ListenerState {
            x: self.sim.player.x,
            y: self.sim.player.y,
            heading: std::f32::consts::FRAC_PI_2 - self.sim.player.yaw,
            hour: self.sim.state.time,
            master_volume: self.sim.settings.volume,
            paused: !self.started || self.menu == MenuScreen::Pause,
        });
        for (name, pos, gain) in self.sim.pending_sfx.drain(..) {
            if let Some(kind) = map_sfx(&name) {
                self.audio.play_sfx(kind, pos, gain);
            }
        }

        let Some(ref win) = self.window else {
            return;
        };
        let win_size = win.inner_size();
        if win_size.width == 0 || win_size.height == 0 {
            // Avoid 100% CPU spin while minimized on Windows 11
            std::thread::sleep(Duration::from_millis(16));
            return;
        }
        let Some(ref mut renderer) = self.renderer else {
            return;
        };
        if renderer.surface_size() != (win_size.width, win_size.height) {
            renderer.resize(win_size.width, win_size.height);
        }
        let Some(ref mut egui_state) = self.egui_state else {
            return;
        };
        let Some(ref mut egui_renderer) = self.egui_renderer else {
            return;
        };

        let raw_input = egui_state.take_egui_input(win);
        let mut actions = ui::UiActions::default();
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            actions = draw_ui(
                ctx,
                &self.sim,
                &self.geo,
                &mut self.menu,
                has_save(),
                self.started,
                self.quality,
                &self.last_stats,
                self.fps_smooth,
                self.show_perf,
            );
        });
        egui_state.handle_platform_output(win, full_output.platform_output);
        let paint_jobs = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [win_size.width.max(1), win_size.height.max(1)],
            pixels_per_point: full_output.pixels_per_point,
        };

        let time_sec = (now - self.start_time).as_secs_f32();
        let res = renderer.render_frame(
            &self.sim,
            &self.geo,
            &self.world,
            time_sec,
            dt,
            |device, queue, encoder, view, _format| {
                for (id, delta) in &full_output.textures_delta.set {
                    egui_renderer.update_texture(device, queue, *id, delta);
                }
                egui_renderer.update_buffers(device, queue, encoder, &paint_jobs, &screen_desc);
                {
                    let mut rpass = encoder
                        .begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("egui_pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        })
                        .forget_lifetime();
                    egui_renderer.render(&mut rpass, &paint_jobs, &screen_desc);
                }
                for id in &full_output.textures_delta.free {
                    egui_renderer.free_texture(id);
                }
            },
        );
        if let Ok(stats) = res {
            self.last_stats = stats;
        }

        // Apply UI actions
        if actions.quit_game {
            if self.started {
                self.sim.save();
            }
            event_loop.exit();
            return;
        }
        if let Some(q) = actions.quality_changed {
            self.rebuild_world(q);
        }
        if actions.continue_game {
            self.sim.load(&self.geo, &self.world);
            self.started = true;
            self.menu = MenuScreen::None;
            self.set_pointer_lock(true);
        }
        if actions.start_new_game {
            self.sim.start_new_game(&self.geo, &self.world);
            self.started = true;
            self.menu = MenuScreen::None;
            self.set_pointer_lock(true);
        }
        if actions.resume_game {
            self.menu = MenuScreen::None;
            self.set_pointer_lock(true);
        }
        if actions.save_game {
            self.sim.save();
        }
        if actions.dialogue_advance {
            self.sim.advance_dialogue();
        }
        if let Some(idx) = actions.dialogue_choice {
            self.sim.choose_dialogue(idx, &self.geo, &self.world);
        }
        if let Some(id) = actions.use_item {
            let _ = self.sim.use_inventory_item(&id, &self.geo);
        }
        if let Some(id) = actions.buy_item {
            self.sim.buy_from_shop(&id, &self.geo);
        }
        if actions.close_shop {
            self.sim.shop_session = None;
        }
        if blocking && self.started && !is_ui_blocking(self.menu, &self.sim) {
            self.set_pointer_lock(true);
        }
        if let Some((tx, ty)) = actions.teleport_to {
            self.sim.fast_travel(&self.geo, &self.world, tx, ty);
            self.menu = MenuScreen::None;
            self.set_pointer_lock(true);
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title("Geetanagar 3D — Guwahati, Assam")
            .with_inner_size(LogicalSize::new(1600.0, 960.0));
        let win = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create window"),
        );

        let mut renderer =
            Renderer::new(Arc::clone(&win), self.quality).expect("failed to initialize wgpu");
        renderer.upload_world(&self.world);

        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &win,
            Some(win.scale_factor() as f32),
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            renderer.device(),
            renderer.surface_format(),
            None,
            1,
            false,
        );

        self.window = Some(win);
        self.renderer = Some(renderer);
        self.egui_state = Some(egui_state);
        self.egui_renderer = Some(egui_renderer);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // Always track key releases even if egui consumes the event to prevent stuck movement keys
        if let WindowEvent::KeyboardInput {
            event:
                KeyEvent {
                    physical_key: PhysicalKey::Code(code),
                    state: ElementState::Released,
                    ..
                },
            ..
        } = &event
        {
            self.keys.remove(code);
        }

        if let (Some(win), Some(es)) = (&self.window, &mut self.egui_state) {
            let resp = es.on_window_event(win, &event);
            if resp.consumed {
                return;
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                if self.started {
                    self.sim.save();
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(ref mut r) = self.renderer {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let (Some(win), Some(r)) = (&self.window, &mut self.renderer) {
                    let s = win.inner_size();
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::Focused(false) => {
                self.keys.clear();
                self.right_dragging = false;
                self.set_pointer_lock(false);
                if self.started && self.menu == MenuScreen::None {
                    self.menu = MenuScreen::Pause;
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if state == ElementState::Pressed
                    && self.started
                    && !is_ui_blocking(self.menu, &self.sim)
                    && !self.pointer_locked
                {
                    self.set_pointer_lock(true);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                self.right_dragging = state == ElementState::Pressed
                    && self.started
                    && !is_ui_blocking(self.menu, &self.sim);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.started && !is_ui_blocking(self.menu, &self.sim) {
                    let scroll = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(pos) => (pos.y as f32) / 40.0,
                    };
                    self.sim.player.camera_dist =
                        (self.sim.player.camera_dist - scroll * 0.65).clamp(2.4, 12.0);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                let was_blocking = is_ui_blocking(self.menu, &self.sim);
                self.handle_key(code, state == ElementState::Pressed, repeat, event_loop);
                if was_blocking && self.started && !is_ui_blocking(self.menu, &self.sim) {
                    self.set_pointer_lock(true);
                }
            }
            WindowEvent::RedrawRequested => {
                self.update_and_render(event_loop);
                if let Some(ref win) = self.window {
                    win.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if (self.pointer_locked || self.right_dragging)
                && self.started
                && !is_ui_blocking(self.menu, &self.sim)
            {
                self.look_dx += (dx as f32).clamp(-120.0, 120.0);
                self.look_dy += (dy as f32).clamp(-120.0, 120.0);
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(ref win) = self.window {
            win.request_redraw();
        }
    }
}

fn install_panic_log_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("geetanagar-3d.log")))
            .unwrap_or_else(|| PathBuf::from("geetanagar-3d.log"));
        let msg = format!("PANIC: {info}\n");
        let _ = std::fs::write(&log_path, &msg);
        default_hook(info);
    }));
}

fn main() -> anyhow::Result<()> {
    install_panic_log_hook();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let data_dir = find_data_dir();
    log::info!("Loading Geetanagar data from {}", data_dir.display());
    let t0 = Instant::now();
    let geo = GeoData::load_from_dir(&data_dir).context("loading Geetanagar data directory")?;
    let quality = QualityPreset::High;
    let world = BuiltWorld::build(&geo, quality);
    let sim = Simulation::new(&geo, &world, quality);
    log::info!(
        "Booted in {} ms ({} buildings, {} triangles, {} chunks, {} colliders)",
        t0.elapsed().as_millis(),
        world.stats.building_count,
        world.stats.total_triangles,
        world.stats.total_chunks,
        world.stats.collider_segments
    );

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(geo, world, sim, quality);
    event_loop.run_app(&mut app)?;
    Ok(())
}
