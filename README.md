# GliphConverter (Rust)

Puente en Rust para exponer un **DualSense (PS5) conectado por Bluetooth** como si fuera un **DualSense conectado por cable USB** mediante **USB/IP**, con el objetivo de que los juegos de Steam detecten el mando nativamente y muestren los glifos de PlayStation.

## Estructura del proyecto

- `src/main.rs` — CLI (`list`, `check`, `monitor`, `bridge`).
- `src/dualsense.rs` — Constantes VID/PID, parseo de estado, conversión BT (`0x31`) ↔ USB (`0x01`/`0x02`) y CRC32 de Sony.
- `src/usbip.rs` — Servidor USB/IP v1.1.1 en `127.0.0.1:3240` compatible con `usbip-win2`.
- `src/env_check.rs` — Comprobación de `usbip-win2` y `HidHide` en Windows.

## Requisitos

### Para compilar
1. **Rust (rustup)** — `winget install --id Rustlang.Rustup -e`
2. **MSVC C++ Build Tools** (en Visual Studio Installer, activar *Desarrollo para el escritorio con C++*).

### Para ejecutar el puente USB virtual en Windows
1. **`usbip-win2`** (driver firmado de USB/IP para Windows).
2. **`HidHide`** *(recomendado)* para ocultar el DualSense Bluetooth original y evitar doble entrada en el juego.

## Comandos

```powershell
cargo run -- check     # Revisa si usbip-win2 y HidHide están instalados
cargo run -- list      # Detecta mandos DualSense / DualSense Edge
cargo run -- monitor   # Muestra botones y ejes en vivo
cargo run -- bridge    # Inicia el servidor USB/IP en 127.0.0.1:3240
```

Con `bridge` corriendo, desde una terminal de administrador:

```powershell
usbip.exe attach -r 127.0.0.1 -b 1-1
```

## Estado actual

- [x] Detección de mandos DualSense / DualSense Edge (USB y BT)
- [x] Monitor de entradas en vivo
- [x] Conversión de reportes de entrada BT → USB y salida USB → BT con CRC32
- [x] Esqueleto de servidor USB/IP v1.1.1
- [ ] HID Report Descriptor completo de 273 bytes del DualSense USB (próximo paso, idealmente validado con tu mando real)
- [ ] Feature Reports de calibración (`0x05`) y versión de firmware (`0x20`)
- [ ] Auto-attach / auto-ocultamiento con `HidHideCLI`
