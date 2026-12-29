//! Constantes, parseo y traducción de reportes HID del Sony DualSense (PS5).

use crc32fast::Hasher;

/// Vendor ID de Sony Interactive Entertainment.
pub const SONY_VID: u16 = 0x054C;

/// Product ID del DualSense estándar (CFI-ZCT1W).
pub const DUALSENSE_PID: u16 = 0x0CE6;

/// Product ID del DualSense Edge (CFI-ZCP1W).
pub const DUALSENSE_EDGE_PID: u16 = 0x0DF2;

/// Report ID de entrada por USB.
pub const REPORT_ID_USB_IN: u8 = 0x01;
/// Report ID de salida por USB.
pub const REPORT_ID_USB_OUT: u8 = 0x02;

/// Report ID de entrada corto por Bluetooth (cuando no se ha activado el modo completo).
pub const REPORT_ID_BT_SHORT_IN: u8 = 0x01;
/// Report ID de entrada/salida completo por Bluetooth.
pub const REPORT_ID_BT_FULL: u8 = 0x31;

/// Feature Report IDs usados por Windows / Steam al consultar el DualSense por USB.
pub const FEATURE_REPORT_CALIBRATION: u8 = 0x05;
pub const FEATURE_REPORT_PAIRING_INFO: u8 = 0x09;
pub const FEATURE_REPORT_FIRMWARE_INFO: u8 = 0x20;

/// Tamaño del reporte de entrada USB (Report ID + 63 bytes de datos).
pub const USB_IN_REPORT_LEN: usize = 64;
/// Tamaño del reporte de salida USB (Report ID + 47 bytes de datos).
pub const USB_OUT_REPORT_LEN: usize = 48;
/// Tamaño del reporte completo de salida por Bluetooth (incluye CRC32 de 4 bytes).
pub const BT_OUT_REPORT_LEN: usize = 78;

/// Semillas CRC32 de Sony para paquetes Bluetooth.
const BT_CRC_SEED_INPUT: u8 = 0xA1;
const BT_CRC_SEED_OUTPUT: u8 = 0xA2;

/// Tipo de conexión física detectada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionMode {
    Usb,
    Bluetooth,
    Unknown,
}

impl std::fmt::Display for ConnectionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectionMode::Usb => write!(f, "USB"),
            ConnectionMode::Bluetooth => write!(f, "Bluetooth"),
            ConnectionMode::Unknown => write!(f, "Desconocido"),
        }
    }
}

/// Estado simplificado del DualSense para inspección y depuración.
#[derive(Debug, Clone, Default)]
pub struct DualSenseState {
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub l2: u8,
    pub r2: u8,
    pub dpad: u8,
    pub square: bool,
    pub cross: bool,
    pub circle: bool,
    pub triangle: bool,
    pub l1: bool,
    pub r1: bool,
    pub l2_btn: bool,
    pub r2_btn: bool,
    pub create: bool,
    pub options: bool,
    pub l3: bool,
    pub r3: bool,
    pub ps: bool,
    pub touchpad: bool,
    pub mute: bool,
}

impl DualSenseState {
    /// Parsea un reporte de entrada USB (`0x01`, 64 bytes).
    pub fn from_usb_report(report: &[u8]) -> Option<Self> {
        if report.len() < 11 || report[0] != REPORT_ID_USB_IN {
            return None;
        }
        let b0 = report[8];
        let b1 = report[9];
        let b2 = report[10];

        Some(Self {
            lx: report[1],
            ly: report[2],
            rx: report[3],
            ry: report[4],
            l2: report[5],
            r2: report[6],
            dpad: b0 & 0x0F,
            square: (b0 & 0x10) != 0,
            cross: (b0 & 0x20) != 0,
            circle: (b0 & 0x40) != 0,
            triangle: (b0 & 0x80) != 0,
            l1: (b1 & 0x01) != 0,
            r1: (b1 & 0x02) != 0,
            l2_btn: (b1 & 0x04) != 0,
            r2_btn: (b1 & 0x08) != 0,
            create: (b1 & 0x10) != 0,
            options: (b1 & 0x20) != 0,
            l3: (b1 & 0x40) != 0,
            r3: (b1 & 0x80) != 0,
            ps: (b2 & 0x01) != 0,
            touchpad: (b2 & 0x02) != 0,
            mute: (b2 & 0x04) != 0,
        })
    }

    /// Devuelve el nombre legible del D-pad.
    pub fn dpad_name(&self) -> &'static str {
        match self.dpad {
            0 => "N",
            1 => "NE",
            2 => "E",
            3 => "SE",
            4 => "S",
            5 => "SW",
            6 => "W",
            7 => "NW",
            _ => "-",
        }
    }

    /// Resumen compacto de botones presionados.
    pub fn pressed_buttons(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.cross { out.push("X"); }
        if self.circle { out.push("O"); }
        if self.square { out.push("Sq"); }
        if self.triangle { out.push("Tr"); }
        if self.l1 { out.push("L1"); }
        if self.r1 { out.push("R1"); }
        if self.l2_btn { out.push("L2"); }
        if self.r2_btn { out.push("R2"); }
        if self.l3 { out.push("L3"); }
        if self.r3 { out.push("R3"); }
        if self.create { out.push("Create"); }
        if self.options { out.push("Options"); }
        if self.ps { out.push("PS"); }
        if self.touchpad { out.push("Touch"); }
        if self.mute { out.push("Mute"); }
        out
    }
}

/// Comprueba si un VID/PID corresponde a un DualSense o DualSense Edge.
pub fn is_dualsense(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == SONY_VID && (product_id == DUALSENSE_PID || product_id == DUALSENSE_EDGE_PID)
}

/// Detecta si el dispositivo está por USB o Bluetooth según el tamaño de reporte o la ruta HID.
pub fn detect_connection_mode(path: &str, interface_number: i32) -> ConnectionMode {
    let lower = path.to_ascii_lowercase();
    if lower.contains("bth") || lower.contains("00001124") || interface_number == -1 {
        ConnectionMode::Bluetooth
    } else if interface_number == 3 || lower.contains("usb") {
        ConnectionMode::Usb
    } else {
        ConnectionMode::Unknown
    }
}

/// Calcula el CRC32 que Sony exige al final de los reportes Bluetooth (`0x31`).
pub fn bt_crc32(seed: u8, payload: &[u8]) -> u32 {
    let mut hasher = Hasher::new();
    hasher.update(&[seed]);
    hasher.update(payload);
    hasher.finalize()
}

/// Verifica el CRC32 de un reporte de entrada Bluetooth `0x31`.
pub fn verify_bt_input_crc(report: &[u8]) -> bool {
    if report.len() < BT_OUT_REPORT_LEN || report[0] != REPORT_ID_BT_FULL {
        return false;
    }
    let data = &report[..74];
    let expected = u32::from_le_bytes([report[74], report[75], report[76], report[77]]);
    bt_crc32(BT_CRC_SEED_INPUT, data) == expected
}

/// Convierte un reporte de entrada del DualSense (USB `0x01`, BT corto `0x01` o BT completo `0x31`)
/// al formato estándar de entrada USB de 64 bytes (`0x01`).
pub fn input_to_usb_report(raw: &[u8]) -> Option<[u8; USB_IN_REPORT_LEN]> {
    if raw.is_empty() {
        return None;
    }

    let mut out = [0u8; USB_IN_REPORT_LEN];
    out[0] = REPORT_ID_USB_IN;

    match raw[0] {
        // BT completo (0x31): los datos del mando empiezan en el byte 2 (después de 0x31 + tag).
        REPORT_ID_BT_FULL if raw.len() >= 65 => {
            out[1..64].copy_from_slice(&raw[2..65]);
            Some(out)
        }
        // USB nativo (0x01, 64 bytes) o BT corto (0x01, ~10-11 bytes).
        REPORT_ID_USB_IN | REPORT_ID_BT_SHORT_IN if raw.len() >= 10 => {
            let copy_len = raw.len().min(USB_IN_REPORT_LEN);
            out[..copy_len].copy_from_slice(&raw[..copy_len]);
            Some(out)
        }
        _ => None,
    }
}

/// Convierte un reporte de salida USB (`0x02`, hasta 48 bytes) en un reporte Bluetooth completo (`0x31`, 78 bytes)
/// con cabecera de secuencia y CRC32 al final.
pub fn usb_output_to_bt_report(usb_out: &[u8], seq: u8) -> [u8; BT_OUT_REPORT_LEN] {
    let mut bt = [0u8; BT_OUT_REPORT_LEN];
    bt[0] = REPORT_ID_BT_FULL;
    bt[1] = (seq & 0x0F) << 4; // sequence counter en el nibble superior
    bt[2] = 0x10; // tag HID DS_OUTPUT_TAG

    // Los 47 bytes de carga útil del reporte USB 0x02 van en bt[3..50].
    let max_payload = USB_OUT_REPORT_LEN - 1;
    if usb_out.len() > 1 && usb_out[0] == REPORT_ID_USB_OUT {
        let payload = &usb_out[1..];
        let copy_len = payload.len().min(max_payload);
        bt[3..3 + copy_len].copy_from_slice(&payload[..copy_len]);
    } else {
        let copy_len = usb_out.len().min(max_payload);
        bt[3..3 + copy_len].copy_from_slice(&usb_out[..copy_len]);
    }

    let crc = bt_crc32(BT_CRC_SEED_OUTPUT, &bt[..74]);
    bt[74..78].copy_from_slice(&crc.to_le_bytes());
    bt
}

/// HID Report Descriptor del DualSense USB para enumeración completa de ejes, botones,
/// salida de feedback (`0x02`) y feature reports (`0x05`, `0x09`, `0x20`).
pub const DUALSENSE_HID_REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x01,       // Usage Page (Generic Desktop Ctrls)
    0x09, 0x05,       // Usage (Game Pad)
    0xA1, 0x01,       // Collection (Application)
    // --- Input Report 0x01 (63 bytes payload = 64 total con Report ID) ---
    0x85, 0x01,       //   Report ID (1)
    0x09, 0x30,       //   Usage (X)       - LX
    0x09, 0x31,       //   Usage (Y)       - LY
    0x09, 0x32,       //   Usage (Z)       - RX
    0x09, 0x35,       //   Usage (Rz)      - RY
    0x09, 0x33,       //   Usage (Rx)      - L2 analog
    0x09, 0x34,       //   Usage (Ry)      - R2 analog
    0x15, 0x00,       //   Logical Minimum (0)
    0x26, 0xFF, 0x00, //   Logical Maximum (255)
    0x75, 0x08,       //   Report Size (8)
    0x95, 0x06,       //   Report Count (6)
    0x81, 0x02,       //   Input (Data, Var, Abs)
    0x06, 0x00, 0xFF, //   Usage Page (Vendor Defined 0xFF00)
    0x09, 0x20,       //   Usage (0x20)    - seq counter
    0x95, 0x01,       //   Report Count (1)
    0x81, 0x02,       //   Input (Data, Var, Abs)
    0x05, 0x01,       //   Usage Page (Generic Desktop Ctrls)
    0x09, 0x39,       //   Usage (Hat switch) - D-pad
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x07,       //   Logical Maximum (7)
    0x35, 0x00,       //   Physical Minimum (0)
    0x46, 0x3B, 0x01, //   Physical Maximum (315)
    0x65, 0x14,       //   Unit (System: English Rotation, Length: Centimeter)
    0x75, 0x04,       //   Report Size (4)
    0x95, 0x01,       //   Report Count (1)
    0x81, 0x42,       //   Input (Data, Var, Abs, Null)
    0x65, 0x00,       //   Unit (None)
    0x05, 0x09,       //   Usage Page (Button)
    0x19, 0x01,       //   Usage Minimum (0x01)
    0x29, 0x0F,       //   Usage Maximum (0x0F) - 15 botones
    0x15, 0x00,       //   Logical Minimum (0)
    0x25, 0x01,       //   Logical Maximum (1)
    0x75, 0x01,       //   Report Size (1)
    0x95, 0x0F,       //   Report Count (15)
    0x81, 0x02,       //   Input (Data, Var, Abs)
    0x75, 0x01,       //   Report Size (1)
    0x95, 0x05,       //   Report Count (5) - padding bits para alinear a byte 11
    0x81, 0x03,       //   Input (Const, Var, Abs)
    0x06, 0x00, 0xFF, //   Usage Page (Vendor Defined 0xFF00)
    0x09, 0x21,       //   Usage (0x21)    - timestamp, gyro, accel, touchpad, batería
    0x15, 0x00,       //   Logical Minimum (0)
    0x26, 0xFF, 0x00, //   Logical Maximum (255)
    0x75, 0x08,       //   Report Size (8)
    0x95, 0x35,       //   Report Count (53) -> total 6 + 1 + 3 + 53 = 63 bytes
    0x81, 0x02,       //   Input (Data, Var, Abs)
    // --- Output Report 0x02 (47 bytes payload = 48 total con Report ID) ---
    0x85, 0x02,       //   Report ID (2)
    0x09, 0x22,       //   Usage (0x22)
    0x95, 0x2F,       //   Report Count (47)
    0x91, 0x02,       //   Output (Data, Var, Abs)
    // --- Feature Report 0x05 (40 bytes payload = 41 total) - calibración IMU ---
    0x85, 0x05,       //   Report ID (5)
    0x09, 0x23,       //   Usage (0x23)
    0x95, 0x28,       //   Report Count (40)
    0xB1, 0x02,       //   Feature (Data, Var, Abs)
    // --- Feature Report 0x09 (19 bytes payload = 20 total) - info de emparejamiento/MAC ---
    0x85, 0x09,       //   Report ID (9)
    0x09, 0x24,       //   Usage (0x24)
    0x95, 0x13,       //   Report Count (19)
    0xB1, 0x02,       //   Feature (Data, Var, Abs)
    // --- Feature Report 0x20 (63 bytes payload = 64 total) - versión de firmware/hardware ---
    0x85, 0x20,       //   Report ID (32)
    0x09, 0x25,       //   Usage (0x25)
    0x95, 0x3F,       //   Report Count (63)
    0xB1, 0x02,       //   Feature (Data, Var, Abs)
    0xC0,             // End Collection
];

pub const DUALSENSE_USB_VID: u16 = SONY_VID;
pub const DUALSENSE_USB_PID: u16 = DUALSENSE_PID;

/// Descriptor de dispositivo USB (18 bytes) de un DualSense cableado.
pub const USB_DEVICE_DESCRIPTOR: [u8; 18] = [
    18,         // bLength
    0x01,       // bDescriptorType (Device)
    0x00, 0x02, // bcdUSB 2.00
    0x00,       // bDeviceClass (defined at interface level)
    0x00,       // bDeviceSubClass
    0x00,       // bDeviceProtocol
    64,         // bMaxPacketSize0
    0x4C, 0x05, // idVendor: 0x054C (Sony Corp.)
    0xE6, 0x0C, // idProduct: 0x0CE6 (DualSense Wireless Controller)
    0x00, 0x01, // bcdDevice: 1.00
    1,          // iManufacturer
    2,          // iProduct
    0,          // iSerialNumber
    1,          // bNumConfigurations
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bt_full_input_to_usb_report() {
        let mut bt = [0u8; 78];
        bt[0] = REPORT_ID_BT_FULL;
        bt[1] = 0x01;
        bt[2] = 0x80; // lx
        bt[3] = 0x7F; // ly
        bt[4] = 0x81; // rx
        bt[5] = 0x7E; // ry
        bt[6] = 0xFF; // l2
        bt[7] = 0x20; // r2
        bt[9] = 0x28; // dpad = 8 (neutral) + cross (0x20)

        let usb = input_to_usb_report(&bt).expect("should convert");
        assert_eq!(usb[0], REPORT_ID_USB_IN);
        assert_eq!(usb[1], 0x80);
        assert_eq!(usb[5], 0xFF);

        let state = DualSenseState::from_usb_report(&usb).expect("should parse");
        assert_eq!(state.lx, 0x80);
        assert_eq!(state.l2, 0xFF);
        assert!(state.cross);
        assert_eq!(state.dpad, 8);
    }

    #[test]
    fn builds_valid_bt_output_crc() {
        let mut usb_out = [0u8; USB_OUT_REPORT_LEN];
        usb_out[0] = REPORT_ID_USB_OUT;
        usb_out[1] = 0xFF;
        let bt = usb_output_to_bt_report(&usb_out, 3);
        assert_eq!(bt[0], REPORT_ID_BT_FULL);
        assert_eq!(bt[1], 0x30);
        assert_eq!(bt[2], 0x10);
        assert_eq!(bt[3], 0xFF);

        let expected = bt_crc32(BT_CRC_SEED_OUTPUT, &bt[..74]);
        let actual = u32::from_le_bytes([bt[74], bt[75], bt[76], bt[77]]);
        assert_eq!(actual, expected);
    }
}
