//! Interfaz gráfica nativa en Rust (`eframe` / `egui`) para GliphConverter.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Pos2, RichText, Stroke, Vec2,
};

use crate::dualsense::{ConnectionMode, DualSenseState};
use crate::env_check::{self, EnvStatus};
use crate::usbip::{attach_virtual_device, detach_virtual_device, BridgeState, SharedBridge};
use crate::{list_dualsense_devices, run_bridge_session, DeviceSummary};

const BG_DARK: Color32 = Color32::from_rgb(11, 16, 24);
const CARD_BG: Color32 = Color32::from_rgb(18, 26, 38);
const CARD_BORDER: Color32 = Color32::from_rgb(38, 52, 74);
const PS_BLUE: Color32 = Color32::from_rgb(0, 112, 209);
const OK_GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const WARN_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const ERR_RED: Color32 = Color32::from_rgb(239, 68, 68);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);

pub fn launch_gui() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GliphConverter — DualSense BT → USB")
            .with_inner_size([720.0, 620.0])
            .with_min_inner_size([640.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "GliphConverter",
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(GliphApp::new()))
        }),
    )
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_DARK;
    visuals.panel_fill = BG_DARK;
    visuals.widgets.noninteractive.bg_fill = CARD_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, CARD_BORDER);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 39, 56);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 54, 78);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.bg_fill = PS_BLUE;
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    ctx.set_visuals(visuals);
}

struct GliphApp {
    env: EnvStatus,
    devices: Vec<DeviceSummary>,
    shared: SharedBridge,
    stop_flag: Option<Arc<AtomicBool>>,
    bridge_thread: Option<JoinHandle<()>>,
    auto_attach: bool,
    last_refresh: Instant,
    local_logs: Vec<String>,
}

impl GliphApp {
    fn new() -> Self {
        let env = env_check::check_windows_env();
        let devices = list_dualsense_devices();
        Self {
            env,
            devices,
            shared: Arc::new((Mutex::new(BridgeState::default()), Condvar::new())),
            stop_flag: None,
            bridge_thread: None,
            auto_attach: true,
            last_refresh: Instant::now(),
            local_logs: vec!["[UI] Listo. Conecta tu DualSense y pulsa «Iniciar puente».".into()],
        }
    }

    fn is_running(&self) -> bool {
        self.bridge_thread
            .as_ref()
            .is_some_and(|h| !h.is_finished())
    }

    fn start_bridge(&mut self) {
        if self.is_running() {
            return;
        }
        let shared: SharedBridge = Arc::new((Mutex::new(BridgeState::default()), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let th_shared = Arc::clone(&shared);
        let th_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            run_bridge_session(th_shared, th_stop);
        });

        self.shared = shared;
        self.stop_flag = Some(stop);
        self.bridge_thread = Some(handle);
        self.local_logs.push("[UI] Puente iniciado.".into());

        if self.auto_attach {
            if let Some(usbip_cli) = self.env.usbip_cli.clone() {
                let st = Arc::clone(&self.shared);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(600));
                    let res = attach_virtual_device(&usbip_cli);
                    let (lock, _) = &*st;
                    let mut guard = lock.lock().unwrap();
                    match res {
                        Ok(msg) => guard.push_log(format!("[usbip] {msg}")),
                        Err(err) => guard.push_log(format!("[usbip] Error al acoplar: {err}")),
                    }
                });
            }
        }
    }

    fn stop_bridge(&mut self) {
        if let Some(usbip_cli) = &self.env.usbip_cli {
            let _ = detach_virtual_device(usbip_cli, 1);
        }
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        let (_, cvar) = &*self.shared;
        cvar.notify_all();
        if let Some(handle) = self.bridge_thread.take() {
            let _ = handle.join();
        }
        self.local_logs.push("[UI] Puente detenido.".into());
    }

    fn refresh(&mut self) {
        self.env = env_check::check_windows_env();
        self.devices = list_dualsense_devices();
        self.last_refresh = Instant::now();
    }

    fn card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(14))
    }
}

impl Drop for GliphApp {
    fn drop(&mut self) {
        if self.is_running() {
            self.stop_bridge();
        }
    }
}

impl eframe::App for GliphApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let running = self.is_running();
        let (attached, state, bridge_logs) = {
            let (lock, _) = &*self.shared;
            let guard = lock.lock().unwrap();
            let parsed = DualSenseState::from_usb_report(&guard.latest_in).unwrap_or_default();
            (guard.attached, parsed, guard.logs.clone())
        };

        if !running && self.bridge_thread.is_some() {
            self.bridge_thread = None;
            self.stop_flag = None;
            self.local_logs.push("[UI] El hilo del puente finalizó.".into());
        }

        if running {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if self.last_refresh.elapsed() >= Duration::from_secs(3) {
            self.refresh();
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_DARK).inner_margin(Margin::same(18)))
            .show(ui, |ui| {
                // --- Cabecera ---
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("GliphConverter")
                                .size(24.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.label(
                            RichText::new("Puente DualSense Bluetooth → USB virtual (Steam / PS5 glyphs)")
                                .size(12.5)
                                .color(TEXT_MUTED),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, color) = if attached {
                            ("CONECTADO USB VIRTUAL", OK_GREEN)
                        } else if running {
                            ("ESPERANDO USB/IP", WARN_AMBER)
                        } else {
                            ("DETENIDO", Color32::from_rgb(100, 116, 139))
                        };
                        status_pill(ui, label, color);
                    });
                });

                ui.add_space(12.0);

                // --- Tarjeta de estado y controles ---
                Self::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let usbip_ok = self.env.usbip_cli.is_some();
                        status_badge(
                            ui,
                            "usbip-win2",
                            if usbip_ok { "OK" } else { "FALTA" },
                            if usbip_ok { OK_GREEN } else { ERR_RED },
                        );
                        ui.add_space(8.0);
                        let hidhide_ok = self.env.hidhide_cli.is_some();
                        status_badge(
                            ui,
                            "HidHide",
                            if hidhide_ok { "OK" } else { "OPCIONAL" },
                            if hidhide_ok { OK_GREEN } else { WARN_AMBER },
                        );
                        ui.add_space(8.0);
                        let bt_dev = self
                            .devices
                            .iter()
                            .find(|d| d.mode == ConnectionMode::Bluetooth);
                        match bt_dev {
                            Some(d) => status_badge(
                                ui,
                                "DualSense",
                                &format!("BT · {}", d.serial),
                                OK_GREEN,
                            ),
                            None if !self.devices.is_empty() => status_badge(
                                ui,
                                "DualSense",
                                &format!("{}", self.devices[0].mode),
                                WARN_AMBER,
                            ),
                            None => status_badge(ui, "DualSense", "NO DETECTADO", ERR_RED),
                        }
                    });

                    ui.add_space(12.0);

                    ui.horizontal(|ui| {
                        let btn_text = if running {
                            "Detener puente"
                        } else {
                            "Iniciar puente"
                        };
                        let btn_color = if running {
                            Color32::from_rgb(185, 28, 28)
                        } else {
                            PS_BLUE
                        };
                        if ui
                            .add_sized(
                                [150.0, 36.0],
                                egui::Button::new(
                                    RichText::new(btn_text).strong().color(Color32::WHITE),
                                )
                                .fill(btn_color)
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            if running {
                                self.stop_bridge();
                            } else {
                                self.start_bridge();
                            }
                        }

                        let can_attach = running && self.env.usbip_cli.is_some();
                        if ui
                            .add_enabled(
                                can_attach,
                                egui::Button::new(if attached {
                                    "Desacoplar USB"
                                } else {
                                    "Acoplar USB virtual"
                                })
                                .min_size(Vec2::new(140.0, 36.0)),
                            )
                            .clicked()
                        {
                            if let Some(usbip_cli) = self.env.usbip_cli.clone() {
                                let st = Arc::clone(&self.shared);
                                std::thread::spawn(move || {
                                    let res = if attached {
                                        detach_virtual_device(&usbip_cli, 1)
                                    } else {
                                        attach_virtual_device(&usbip_cli)
                                    };
                                    let (lock, _) = &*st;
                                    let mut guard = lock.lock().unwrap();
                                    match res {
                                        Ok(msg) => guard.push_log(format!("[usbip] {msg}")),
                                        Err(err) => guard.push_log(format!("[usbip] {err}")),
                                    }
                                });
                            }
                        }

                        if ui
                            .add(egui::Button::new("Refrescar").min_size(Vec2::new(86.0, 36.0)))
                            .clicked()
                        {
                            self.refresh();
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.auto_attach, "Auto-attach");
                        });
                    });
                });

                ui.add_space(12.0);

                // --- Visualizador en vivo del DualSense ---
                Self::card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Monitor en vivo")
                            .size(14.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.add_space(8.0);
                    draw_controller_visualizer(ui, &state);
                });

                ui.add_space(12.0);

                // --- Registro de eventos ---
                Self::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Registro")
                                .size(13.5)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Limpiar").clicked() {
                                self.local_logs.clear();
                                let (lock, _) = &*self.shared;
                                lock.lock().unwrap().logs.clear();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(130.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in self.local_logs.iter().chain(bridge_logs.iter()) {
                                ui.label(
                                    RichText::new(line)
                                        .monospace()
                                        .size(11.5)
                                        .color(Color32::from_rgb(203, 213, 225)),
                                );
                            }
                        });
                });
            });
    }
}

fn status_pill(ui: &mut egui::Ui, label: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 38);
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, color))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, color);
                ui.label(RichText::new(label).size(11.5).strong().color(color));
            });
        });
}

fn status_badge(ui: &mut egui::Ui, name: &str, value: &str, color: Color32) {
    egui::Frame::new()
        .fill(Color32::from_rgb(24, 34, 49))
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(12.0).color(TEXT_MUTED));
                ui.label(RichText::new(value).size(12.0).strong().color(color));
            });
        });
}

fn draw_controller_visualizer(ui: &mut egui::Ui, s: &DualSenseState) {
    // Triggers L2 / R2
    ui.horizontal(|ui| {
        trigger_bar(ui, "L2", s.l2, 220.0);
        ui.add_space(16.0);
        trigger_bar(ui, "R2", s.r2, 220.0);
    });
    ui.add_space(10.0);

    // D-Pad | Sticks L/R | Botones PS
    ui.horizontal(|ui| {
        draw_dpad(ui, s.dpad);
        ui.add_space(24.0);
        draw_stick(ui, "L", s.lx, s.ly, s.l3);
        ui.add_space(18.0);
        draw_stick(ui, "R", s.rx, s.ry, s.r3);
        ui.add_space(24.0);
        draw_face_buttons(ui, s);
    });

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        for (label, active) in [
            ("L1", s.l1),
            ("R1", s.r1),
            ("Create", s.create),
            ("Options", s.options),
            ("L3", s.l3),
            ("R3", s.r3),
            ("PS", s.ps),
            ("Touch", s.touchpad),
            ("Mute", s.mute),
        ] {
            let bg = if active {
                PS_BLUE
            } else {
                Color32::from_rgb(28, 39, 56)
            };
            let fg = if active { Color32::WHITE } else { TEXT_MUTED };
            egui::Frame::new()
                .fill(bg)
                .stroke(Stroke::new(1.0, if active { PS_BLUE } else { CARD_BORDER }))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.label(RichText::new(label).size(11.5).strong().color(fg));
                });
        }
    });
}

fn trigger_bar(ui: &mut egui::Ui, label: &str, value: u8, width: f32) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(format!("{label}: {value:3} / 255"))
                .size(11.5)
                .monospace()
                .color(TEXT_MUTED),
        );
        let frac = value as f32 / 255.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 5.0, Color32::from_rgb(28, 39, 56));
        let mut fill_rect = rect;
        fill_rect.max.x = rect.min.x + rect.width() * frac;
        p.rect_filled(fill_rect, 5.0, PS_BLUE);
    });
}

fn draw_stick(ui: &mut egui::Ui, label: &str, x: u8, y: u8, pressed: bool) {
    let size = 96.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let p = ui.painter();
    let center = rect.center();
    let radius = size * 0.44;
    p.circle_filled(center, radius, Color32::from_rgb(24, 34, 49));
    p.circle_stroke(
        center,
        radius,
        Stroke::new(if pressed { 2.5 } else { 1.5 }, if pressed { PS_BLUE } else { CARD_BORDER }),
    );
    let nx = (x as f32 - 128.0) / 128.0;
    let ny = (y as f32 - 128.0) / 128.0;
    let dot = Pos2::new(center.x + nx * (radius - 10.0), center.y + ny * (radius - 10.0));
    p.circle_filled(dot, 9.0, if pressed { Color32::WHITE } else { PS_BLUE });
    p.text(
        Pos2::new(center.x, rect.max.y - 4.0),
        Align2::CENTER_BOTTOM,
        format!("{label} ({x},{y})"),
        FontId::monospace(10.0),
        TEXT_MUTED,
    );
}

fn draw_dpad(ui: &mut egui::Ui, dpad: u8) {
    let size = 96.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let up = matches!(dpad, 0 | 1 | 7);
    let right = matches!(dpad, 1 | 2 | 3);
    let down = matches!(dpad, 3 | 4 | 5);
    let left = matches!(dpad, 5 | 6 | 7);

    let btn = |dx: f32, dy: f32, active: bool| {
        let r = egui::Rect::from_center_size(Pos2::new(c.x + dx, c.y + dy), Vec2::splat(22.0));
        p.rect_filled(
            r,
            4.0,
            if active {
                PS_BLUE
            } else {
                Color32::from_rgb(28, 39, 56)
            },
        );
        p.rect_stroke(r, 4.0, Stroke::new(1.0, CARD_BORDER), egui::StrokeKind::Inside);
    };
    btn(0.0, -24.0, up);
    btn(24.0, 0.0, right);
    btn(0.0, 24.0, down);
    btn(-24.0, 0.0, left);
}

fn draw_face_buttons(ui: &mut egui::Ui, s: &DualSenseState) {
    let size = 96.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();

    let btn = |dx: f32, dy: f32, symbol: &str, color: Color32, active: bool| {
        let pos = Pos2::new(c.x + dx, c.y + dy);
        p.circle_filled(
            pos,
            13.0,
            if active {
                color
            } else {
                Color32::from_rgb(28, 39, 56)
            },
        );
        p.circle_stroke(pos, 13.0, Stroke::new(1.5, color));
        p.text(
            pos,
            Align2::CENTER_CENTER,
            symbol,
            FontId::proportional(13.0),
            if active { Color32::WHITE } else { color },
        );
    };

    btn(0.0, -26.0, "△", Color32::from_rgb(64, 210, 145), s.triangle);
    btn(26.0, 0.0, "○", Color32::from_rgb(248, 113, 113), s.circle);
    btn(0.0, 26.0, "×", Color32::from_rgb(96, 165, 250), s.cross);
    btn(-26.0, 0.0, "□", Color32::from_rgb(232, 121, 249), s.square);
}
