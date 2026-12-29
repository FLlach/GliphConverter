mod dualsense;
mod env_check;
mod gui;
mod usbip;

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use hidapi::{HidApi, HidDevice};

use crate::dualsense::{
    detect_connection_mode, input_to_usb_report, is_dualsense, usb_output_to_bt_report,
    verify_bt_input_crc, ConnectionMode, DualSenseState, FEATURE_REPORT_CALIBRATION,
    FEATURE_REPORT_FIRMWARE_INFO, FEATURE_REPORT_PAIRING_INFO, REPORT_ID_BT_FULL,
};
use crate::usbip::{BridgeState, SharedBridge, USBIP_DEFAULT_ADDR};

#[derive(Debug, Clone)]
pub struct DeviceSummary {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub mode: ConnectionMode,
    pub interface_number: i32,
    pub serial: String,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("gui");

    match cmd {
        "gui" => {
            if let Err(e) = gui::launch_gui() {
                eprintln!("Error abriendo la interfaz gráfica: {e}");
            }
        }
        "list" => cmd_list(),
        "check" => cmd_check(),
        "monitor" => cmd_monitor(),
        "bridge" => cmd_bridge(),
        _ => print_help(),
    }
}

fn print_help() {
    println!("GliphConverter v0.1.0 - Puente Bluetooth -> DualSense USB virtual (Rust)");
    println!();
    println!("Uso:");
    println!("  gliph-converter          Abre la interfaz visual (equivalente a `gui`)");
    println!("  gliph-converter list     Lista mandos DualSense / Edge conectados (USB o BT)");
    println!("  gliph-converter check    Verifica si usbip-win2 y HidHide están instalados");
    println!("  gliph-converter monitor  Muestra en vivo los botones y ejes del mando");
    println!("  gliph-converter bridge   Inicia el puente HID BT -> servidor USB/IP ({USBIP_DEFAULT_ADDR})");
}

pub fn list_dualsense_devices() -> Vec<DeviceSummary> {
    let Ok(api) = HidApi::new() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in api.device_list() {
        if !is_dualsense(dev.vendor_id(), dev.product_id()) {
            continue;
        }
        let path = dev.path().to_string_lossy();
        let mode = detect_connection_mode(&path, dev.interface_number());
        out.push(DeviceSummary {
            name: dev.product_string().unwrap_or("DualSense").to_string(),
            vendor_id: dev.vendor_id(),
            product_id: dev.product_id(),
            mode,
            interface_number: dev.interface_number(),
            serial: dev.serial_number().unwrap_or("-").to_string(),
        });
    }
    out
}

fn cmd_check() {
    let status = env_check::check_windows_env();
    println!("=== Estado del entorno Windows ===");
    match status.usbip_cli {
        Some(path) => println!("[OK] usbip-win2: {path}"),
        None => println!(
            "[FALTA] usbip-win2 no encontrado (necesario para crear el DualSense USB virtual)"
        ),
    }
    match status.hidhide_cli {
        Some(path) => println!("[OK] HidHide: {path}"),
        None => println!(
            "[OPCIONAL] HidHide no encontrado (recomendado para ocultar el mando BT real)"
        ),
    }
}

fn cmd_list() {
    let devices = list_dualsense_devices();
    for (i, d) in devices.iter().enumerate() {
        println!(
            "#{}: {} | VID:PID {:04X}:{:04X} | Modo: {} | IF: {} | Serial: {}",
            i + 1,
            d.name,
            d.vendor_id,
            d.product_id,
            d.mode,
            d.interface_number,
            d.serial
        );
    }
    if devices.is_empty() {
        println!("No se detectó ningún DualSense conectado por USB o Bluetooth.");
    }
}

fn open_dualsense(api: &HidApi) -> Option<(HidDevice, ConnectionMode)> {
    // Priorizamos Bluetooth si hay uno disponible; si no, abrimos el primero que encontremos.
    let mut fallback = None;
    for dev in api.device_list() {
        if !is_dualsense(dev.vendor_id(), dev.product_id()) {
            continue;
        }
        let path = dev.path().to_string_lossy();
        let mode = detect_connection_mode(&path, dev.interface_number());
        if mode == ConnectionMode::Bluetooth {
            if let Ok(opened) = dev.open_device(api) {
                return Some((opened, mode));
            }
        } else if fallback.is_none() {
            if let Ok(opened) = dev.open_device(api) {
                fallback = Some((opened, mode));
            }
        }
    }
    fallback
}

fn cmd_monitor() {
    let api = match HidApi::new() {
        Ok(api) => api,
        Err(e) => {
            eprintln!("Error inicializando HIDAPI: {e}");
            return;
        }
    };

    let Some((device, mode)) = open_dualsense(&api) else {
        eprintln!("No se pudo abrir ningún DualSense. Conéctalo e inténtalo de nuevo.");
        return;
    };

    println!("DualSense abierto en modo: {mode}. Pulsa Ctrl+C para salir.");
    let mut buf = [0u8; 78];
    loop {
        match device.read_timeout(&mut buf, 100) {
            Ok(len) if len > 0 => {
                if let Some(usb_rep) = input_to_usb_report(&buf[..len]) {
                    if let Some(state) = DualSenseState::from_usb_report(&usb_rep) {
                        let btns = state.pressed_buttons().join(",");
                        print!(
                            "\rL({:3},{:3}) R({:3},{:3}) L2:{:3} R2:{:3} DPad:{:<2} Btns:[{:<24}]",
                            state.lx,
                            state.ly,
                            state.rx,
                            state.ry,
                            state.l2,
                            state.r2,
                            state.dpad_name(),
                            btns
                        );
                        let _ = io::stdout().flush();
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("\nError leyendo HID: {e}");
                break;
            }
        }
    }
}

fn cmd_bridge() {
    let shared: SharedBridge = Arc::new((Mutex::new(BridgeState::default()), Condvar::new()));
    let stop = Arc::new(AtomicBool::new(false));
    run_bridge_session(shared, stop);
}

/// Ejecuta una sesión completa del puente HID Bluetooth → USB/IP hasta que `stop` sea `true`.
pub fn run_bridge_session(shared: SharedBridge, stop: Arc<AtomicBool>) {
    let (lock, cvar) = &*shared;

    let api = match HidApi::new() {
        Ok(api) => api,
        Err(e) => {
            lock.lock()
                .unwrap()
                .push_log(format!("[HID] Error inicializando HIDAPI: {e}"));
            return;
        }
    };

    let Some((device, mode)) = open_dualsense(&api) else {
        lock.lock().unwrap().push_log(
            "[HID] No se pudo abrir ningún DualSense. Conéctalo por Bluetooth primero.",
        );
        return;
    };

    {
        let mut guard = lock.lock().unwrap();
        guard.push_log(format!("[HID] DualSense conectado en modo: {mode}"));
        if mode != ConnectionMode::Bluetooth {
            guard.push_log(format!(
                "[HID] Aviso: el mando está en modo {mode}; el puente está pensado para Bluetooth."
            ));
        }

        // Leer Feature Reports reales del DualSense (además, leer 0x05 activa el modo BT completo 0x31).
        for (id, len) in [
            (FEATURE_REPORT_CALIBRATION, 41usize),
            (FEATURE_REPORT_PAIRING_INFO, 20usize),
            (FEATURE_REPORT_FIRMWARE_INFO, 64usize),
        ] {
            let mut fbuf = vec![0u8; len];
            fbuf[0] = id;
            match device.get_feature_report(&mut fbuf) {
                Ok(n) if n > 0 => {
                    guard.push_log(format!("[HID] Feature report 0x{id:02X} leído ({n} bytes)"));
                    fbuf.truncate(n);
                    guard.feature_reports.insert(id, fbuf);
                }
                Ok(_) => {}
                Err(e) => {
                    guard.push_log(format!(
                        "[HID] Aviso: no se pudo leer feature report 0x{id:02X}: {e}"
                    ));
                }
            }
        }
    }

    let server_shared = Arc::clone(&shared);
    let server_stop = Arc::clone(&stop);
    let server_handle = std::thread::spawn(move || {
        if let Err(e) = usbip::run_server(USBIP_DEFAULT_ADDR, server_shared, server_stop) {
            eprintln!("[USB/IP] Error fatal del servidor: {e}");
        }
    });

    let mut buf = [0u8; 78];
    let mut seq: u8 = 0;

    while !stop.load(Ordering::Relaxed) {
        match device.read_timeout(&mut buf, 5) {
            Ok(len) if len > 0 => {
                if buf[0] == REPORT_ID_BT_FULL && len >= 78 && !verify_bt_input_crc(&buf[..len]) {
                    continue;
                }
                if let Some(usb_rep) = input_to_usb_report(&buf[..len]) {
                    let mut guard = lock.lock().unwrap();
                    guard.latest_in = usb_rep;
                    guard.report_seq = guard.report_seq.wrapping_add(1);
                    cvar.notify_all();
                }
            }
            Ok(_) => {}
            Err(e) => {
                lock.lock()
                    .unwrap()
                    .push_log(format!("[HID] Error de lectura: {e}"));
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        // Reenviar reportes de salida (vibración, LEDs, gatillos) al mando físico BT.
        let pending_out: Vec<Vec<u8>> = {
            let mut guard = lock.lock().unwrap();
            guard.out_queue.drain(..).collect()
        };

        for usb_out in pending_out {
            if mode == ConnectionMode::Bluetooth {
                let bt_out = usb_output_to_bt_report(&usb_out, seq);
                seq = seq.wrapping_add(1) & 0x0F;
                if let Err(e) = device.write(&bt_out) {
                    lock.lock()
                        .unwrap()
                        .push_log(format!("[HID] Error enviando salida BT: {e}"));
                }
            } else if let Err(e) = device.write(&usb_out) {
                lock.lock()
                    .unwrap()
                    .push_log(format!("[HID] Error enviando salida USB: {e}"));
            }
        }
    }

    cvar.notify_all();
    let _ = server_handle.join();
}
