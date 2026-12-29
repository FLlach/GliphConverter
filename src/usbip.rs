//! Servidor USB/IP (v1.1.1) mínimo en Rust puro para exponer un DualSense virtual por localhost.
//!
//! Se comunica con el driver cliente `usbip-win2` en Windows mediante:
//!   usbip.exe attach -r 127.0.0.1 -b 1-1

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::dualsense::{
    DUALSENSE_HID_REPORT_DESCRIPTOR, DUALSENSE_USB_PID, DUALSENSE_USB_VID, USB_DEVICE_DESCRIPTOR,
    USB_IN_REPORT_LEN,
};

pub const USBIP_DEFAULT_ADDR: &str = "127.0.0.1:3240";
pub const BUS_ID: &str = "1-1";

const USBIP_VERSION: u16 = 0x0111;
const OP_REQ_DEVLIST: u16 = 0x8005;
const OP_REP_DEVLIST: u16 = 0x0005;
const OP_REQ_IMPORT: u16 = 0x8003;
const OP_REP_IMPORT: u16 = 0x0003;

const USBIP_CMD_SUBMIT: u32 = 0x0000_0001;
const USBIP_CMD_UNLINK: u32 = 0x0000_0002;
const USBIP_RET_SUBMIT: u32 = 0x0000_0003;
const USBIP_RET_UNLINK: u32 = 0x0000_0004;

const USBIP_DIR_IN: u32 = 1;

/// Tiempo máximo de espera en Interrupt IN antes de devolver el último estado conocido.
const IN_WAIT_TIMEOUT: Duration = Duration::from_millis(20);

/// Estado compartido entre el hilo lector de HID (Bluetooth), el servidor USB/IP y la GUI.
pub struct BridgeState {
    pub latest_in: [u8; USB_IN_REPORT_LEN],
    pub report_seq: u64,
    pub attached: bool,
    pub out_queue: Vec<Vec<u8>>,
    /// Caché de Feature Reports reales leídos del DualSense (`0x05`, `0x09`, `0x20`).
    pub feature_reports: HashMap<u8, Vec<u8>>,
    /// Registro de eventos para mostrar en la consola / GUI.
    pub logs: Vec<String>,
}

impl BridgeState {
    pub fn push_log(&mut self, msg: impl Into<String>) {
        let line = msg.into();
        println!("{line}");
        if self.logs.len() >= 150 {
            self.logs.remove(0);
        }
        self.logs.push(line);
    }
}

pub type SharedBridge = Arc<(Mutex<BridgeState>, Condvar)>;

impl Default for BridgeState {
    fn default() -> Self {
        let mut latest_in = [0u8; USB_IN_REPORT_LEN];
        latest_in[0] = 0x01; // Report ID USB IN
        latest_in[1] = 0x80; // LX centro
        latest_in[2] = 0x80; // LY centro
        latest_in[3] = 0x80; // RX centro
        latest_in[4] = 0x80; // RY centro
        latest_in[8] = 0x08; // D-pad neutral
        Self {
            latest_in,
            report_seq: 0,
            attached: false,
            out_queue: Vec::new(),
            feature_reports: HashMap::new(),
            logs: Vec::new(),
        }
    }
}

/// Arranca el servidor USB/IP en `addr` hasta que `stop` sea `true`.
pub fn run_server(addr: &str, shared: SharedBridge, stop: Arc<AtomicBool>) -> io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    {
        let (lock, _) = &*shared;
        let mut guard = lock.lock().unwrap();
        guard.push_log(format!("[USB/IP] Servidor escuchando en {addr} (busid: {BUS_ID})"));
    }

    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((sock, _)) => {
                let _ = sock.set_nodelay(true);
                let _ = sock.set_nonblocking(false);
                let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
                let st = Arc::clone(&shared);
                let stop_client = Arc::clone(&stop);
                std::thread::spawn(move || {
                    if let Err(err) = handle_client(sock, st, stop_client) {
                        eprintln!("[USB/IP] Conexión cerrada: {err}");
                    }
                });
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let (lock, _) = &*shared;
                let mut guard = lock.lock().unwrap();
                guard.push_log(format!("[USB/IP] Error aceptando conexión: {err}"));
            }
        }
    }
    Ok(())
}

/// Ejecuta `usbip.exe attach -r 127.0.0.1 -b 1-1`.
pub fn attach_virtual_device(usbip_cli: &str) -> Result<String, String> {
    let output = Command::new(usbip_cli)
        .args(["attach", "-r", "127.0.0.1", "-b", BUS_ID])
        .output()
        .map_err(|e| format!("No se pudo ejecutar usbip.exe: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(if stdout.is_empty() {
            "DualSense virtual acoplado.".to_string()
        } else {
            stdout
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

/// Ejecuta `usbip.exe detach -p <port>` para el puerto virtual acoplado (por defecto busca `054c:0ce6`).
pub fn detach_virtual_device(usbip_cli: &str, port: u32) -> Result<String, String> {
    let output = Command::new(usbip_cli)
        .args(["detach", "-p", &port.to_string()])
        .output()
        .map_err(|e| format!("No se pudo ejecutar usbip.exe: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(if stdout.is_empty() {
            format!("Puerto {port} desacoplado.")
        } else {
            stdout
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

fn handle_client(
    mut stream: TcpStream,
    shared: SharedBridge,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header)?;

    let version = u16::from_be_bytes([header[0], header[1]]);
    let code = u16::from_be_bytes([header[2], header[3]]);
    if version != USBIP_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Versión USB/IP inesperada: 0x{version:04X}"),
        ));
    }

    match code {
        OP_REQ_DEVLIST => {
            send_devlist(&mut stream)?;
            Ok(())
        }
        OP_REQ_IMPORT => {
            let mut busid_buf = [0u8; 32];
            stream.read_exact(&mut busid_buf)?;
            let busid = cstr_from_bytes(&busid_buf);
            if busid != BUS_ID {
                write_import_header(&mut stream, 1)?;
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Bus ID no encontrado: {busid}"),
                ));
            }
            write_import_header(&mut stream, 0)?;
            write_usb_device(&mut stream)?;
            {
                let (lock, _) = &*shared;
                let mut guard = lock.lock().unwrap();
                guard.attached = true;
                guard.push_log(format!("[USB/IP] DualSense virtual acoplado en {BUS_ID}"));
            }
            let res = handle_urb_loop(&mut stream, Arc::clone(&shared), stop);
            {
                let (lock, _) = &*shared;
                let mut guard = lock.lock().unwrap();
                guard.attached = false;
                guard.push_log("[USB/IP] DualSense virtual desacoplado.");
            }
            res
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Opcode USB/IP desconocido: 0x{code:04X}"),
        )),
    }
}

fn handle_urb_loop(
    stream: &mut TcpStream,
    shared: SharedBridge,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let (lock, cvar) = &*shared;
    let mut last_sent_seq: u64 = 0;
    let mut cmd_buf = [0u8; 48];
    while !stop.load(Ordering::Relaxed) {
        if let Err(e) = stream.read_exact(&mut cmd_buf) {
            if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut {
                continue;
            }
            if e.kind() == io::ErrorKind::UnexpectedEof {
                return Ok(());
            }
            return Err(e);
        }

        let command = read_u32(&cmd_buf, 0);
        let seqnum = read_u32(&cmd_buf, 4);
        let direction = read_u32(&cmd_buf, 12);
        let ep = read_u32(&cmd_buf, 16);

        match command {
            USBIP_CMD_SUBMIT => {
                let transfer_len = read_u32(&cmd_buf, 24) as usize;
                let setup = &cmd_buf[40..48];

                let mut out_data = Vec::new();
                if direction != USBIP_DIR_IN && transfer_len > 0 {
                    out_data.resize(transfer_len, 0);
                    stream.read_exact(&mut out_data)?;
                }

                if ep == 0 {
                    let resp = handle_control_transfer(setup, transfer_len, &out_data, lock);
                    send_ret_submit(stream, seqnum, 0, &resp)?;
                } else if direction == USBIP_DIR_IN {
                    let payload = {
                        let guard = lock.lock().unwrap();
                        let (guard, _) = cvar
                            .wait_timeout_while(guard, IN_WAIT_TIMEOUT, |s| {
                                s.report_seq == last_sent_seq
                            })
                            .unwrap();
                        last_sent_seq = guard.report_seq;
                        let len = transfer_len.min(USB_IN_REPORT_LEN);
                        guard.latest_in[..len].to_vec()
                    };
                    send_ret_submit(stream, seqnum, 0, &payload)?;
                } else {
                    if !out_data.is_empty() {
                        let mut guard = lock.lock().unwrap();
                        if guard.out_queue.len() < 16 {
                            guard.out_queue.push(out_data);
                        }
                    }
                    send_ret_submit(stream, seqnum, 0, &[])?;
                }
            }
            USBIP_CMD_UNLINK => {
                let mut ret = [0u8; 48];
                ret[0..4].copy_from_slice(&USBIP_RET_UNLINK.to_be_bytes());
                ret[4..8].copy_from_slice(&seqnum.to_be_bytes());
                // status = 0
                stream.write_all(&ret)?;
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Comando URB desconocido: 0x{command:08X}"),
                ));
            }
        }
    }
    Ok(())
}

/// Responde peticiones de control USB (ep0) para enumerar el dispositivo como DualSense HID
/// y servir los Feature Reports cacheados del mando real (`0x05`, `0x09`, `0x20`).
fn handle_control_transfer(
    setup: &[u8],
    w_length: usize,
    out_data: &[u8],
    state: &Mutex<BridgeState>,
) -> Vec<u8> {
    let bm_request_type = setup[0];
    let b_request = setup[1];
    let w_value = u16::from_le_bytes([setup[2], setup[3]]);
    let report_type = (w_value >> 8) as u8;
    let report_id = (w_value & 0xFF) as u8;

    let data: Vec<u8> = match (bm_request_type, b_request, report_type, report_id) {
        // GET_STATUS (Device)
        (0x80, 0x00, _, _) => vec![0x00, 0x00],
        // SET_CONFIGURATION / SET_INTERFACE / SET_IDLE
        (0x00, 0x09, _, _) | (0x01, 0x0B, _, _) | (0x21, 0x0A, _, _) => Vec::new(),
        // GET_DESCRIPTOR (Device)
        (0x80, 0x06, 0x01, _) => USB_DEVICE_DESCRIPTOR.to_vec(),
        // GET_DESCRIPTOR (Configuration)
        (0x80, 0x06, 0x02, _) => config_descriptor().to_vec(),
        // GET_DESCRIPTOR (String)
        (0x80, 0x06, 0x03, 0) => vec![4, 0x03, 0x09, 0x04], // en-US
        (0x80, 0x06, 0x03, 1) => utf16_string_descriptor("Sony Interactive Entertainment"),
        (0x80, 0x06, 0x03, 2) => utf16_string_descriptor("DualSense Wireless Controller"),
        // GET_DESCRIPTOR (HID)
        (0x81, 0x06, 0x21, _) => hid_descriptor().to_vec(),
        // GET_DESCRIPTOR (HID Report)
        (0x81, 0x06, 0x22, _) => DUALSENSE_HID_REPORT_DESCRIPTOR.to_vec(),
        // HID GET_REPORT (Feature = 0x03)
        (0xA1, 0x01, 0x03, id) => {
            let guard = state.lock().unwrap();
            if let Some(cached) = guard.feature_reports.get(&id) {
                cached.clone()
            } else {
                let mut fallback = vec![0u8; w_length.min(64)];
                if !fallback.is_empty() {
                    fallback[0] = id;
                }
                fallback
            }
        }
        // HID SET_REPORT (Output = 0x02) -> reenviar a la cola de salida BT
        (0x21, 0x09, 0x02, _) => {
            if !out_data.is_empty() {
                let mut guard = state.lock().unwrap();
                if guard.out_queue.len() < 16 {
                    guard.out_queue.push(out_data.to_vec());
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    };

    data.into_iter().take(w_length).collect()
}

fn hid_descriptor() -> [u8; 9] {
    let [rl_lo, rl_hi] = (DUALSENSE_HID_REPORT_DESCRIPTOR.len() as u16).to_le_bytes();
    [9, 0x21, 0x11, 0x01, 0, 1, 0x22, rl_lo, rl_hi]
}

fn config_descriptor() -> [u8; 41] {
    let hid = hid_descriptor();
    [
        // Configuration Descriptor (9)
        9, 0x02, 41, 0x00, 1, 1, 0, 0x80, 250,
        // Interface Descriptor (9) - HID
        9, 0x04, 0, 0, 2, 0x03, 0x00, 0x00, 0,
        // HID Descriptor (9)
        hid[0], hid[1], hid[2], hid[3], hid[4], hid[5], hid[6], hid[7], hid[8],
        // Endpoint IN 0x84 (7) - Interrupt, 64 bytes
        7, 0x05, 0x84, 0x03, 64, 0x00, 4,
        // Endpoint OUT 0x03 (7) - Interrupt, 64 bytes
        7, 0x05, 0x03, 0x03, 64, 0x00, 4,
    ]
}

fn utf16_string_descriptor(text: &str) -> Vec<u8> {
    let mut out = vec![0u8, 0x03];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out[0] = out.len() as u8;
    out
}

fn send_devlist(stream: &mut TcpStream) -> io::Result<()> {
    let mut header = [0u8; 12];
    header[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
    header[2..4].copy_from_slice(&OP_REP_DEVLIST.to_be_bytes());
    header[4..8].copy_from_slice(&0u32.to_be_bytes()); // status OK
    header[8..12].copy_from_slice(&1u32.to_be_bytes()); // 1 device
    stream.write_all(&header)?;
    write_usb_device(stream)?;
    // Interface descriptor summary (4 bytes): class=HID, subclass=0, proto=0, padding=0
    stream.write_all(&[0x03, 0x00, 0x00, 0x00])?;
    Ok(())
}

fn write_import_header(stream: &mut TcpStream, status: u32) -> io::Result<()> {
    let mut header = [0u8; 8];
    header[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
    header[2..4].copy_from_slice(&OP_REP_IMPORT.to_be_bytes());
    header[4..8].copy_from_slice(&status.to_be_bytes());
    stream.write_all(&header)
}

fn write_usb_device(stream: &mut TcpStream) -> io::Result<()> {
    let mut buf = [0u8; 312];
    // path (256 bytes)
    let path = b"/sys/devices/virtual/usbip/1-1";
    buf[..path.len()].copy_from_slice(path);
    // busid (32 bytes)
    let busid = BUS_ID.as_bytes();
    buf[256..256 + busid.len()].copy_from_slice(busid);

    buf[288..292].copy_from_slice(&1u32.to_be_bytes()); // busnum
    buf[292..296].copy_from_slice(&1u32.to_be_bytes()); // devnum
    buf[296..300].copy_from_slice(&2u32.to_be_bytes()); // speed: USB_SPEED_FULL
    buf[300..302].copy_from_slice(&DUALSENSE_USB_VID.to_be_bytes());
    buf[302..304].copy_from_slice(&DUALSENSE_USB_PID.to_be_bytes());
    buf[304..306].copy_from_slice(&0x0100u16.to_be_bytes()); // bcdDevice
    buf[306] = 0; // bDeviceClass
    buf[307] = 0; // bDeviceSubClass
    buf[308] = 0; // bDeviceProtocol
    buf[309] = 1; // bConfigurationValue
    buf[310] = 1; // bNumConfigurations
    buf[311] = 1; // bNumInterfaces
    stream.write_all(&buf)
}

fn send_ret_submit(
    stream: &mut TcpStream,
    seqnum: u32,
    status: i32,
    data: &[u8],
) -> io::Result<()> {
    let mut ret = [0u8; 48];
    ret[0..4].copy_from_slice(&USBIP_RET_SUBMIT.to_be_bytes());
    ret[4..8].copy_from_slice(&seqnum.to_be_bytes());
    ret[20..24].copy_from_slice(&status.to_be_bytes());
    ret[24..28].copy_from_slice(&(data.len() as u32).to_be_bytes());
    stream.write_all(&ret)?;
    if !data.is_empty() {
        stream.write_all(data)?;
    }
    Ok(())
}

fn read_u32(buf: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([buf[offset], buf[offset + 1], buf[offset + 2], buf[offset + 3]])
}

fn cstr_from_bytes(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}
