# Roadmap — GliphConverter

Hoja de ruta para continuar el desarrollo de **GliphConverter** (puente en Rust de **DualSense Bluetooth → USB virtual** para que los juegos de Steam reconozcan el mando y muestren los glifos nativos de PS5).

---

## Estado actual (`v0.1.0`)

- [x] Lectura y detección de DualSense (`054C:0CE6`) y DualSense Edge (`054C:0DF2`) con `hidapi`
- [x] Lectura de *Feature Reports* reales (`0x05`, `0x09`, `0x20`) y activación de modo BT completo (`0x31`)
- [x] Conversión de reportes de entrada BT → USB (`0x01`) y salida USB (`0x02`) → BT (`0x31`) con CRC32
- [x] Servidor USB/IP v1.1.1 en `127.0.0.1:3240` con sincronización mediante `Condvar`
- [x] Instalación y verificación de `usbip-win2` y `HidHide`
- [x] Acoplamiento verificado en Windows (`usbip.exe attach -r 127.0.0.1 -b 1-1`)
- [x] Primera interfaz visual nativa en Rust (`eframe` / `egui 0.38.1`) con monitor en vivo y auto-`attach`
- [x] Binario release compilado sin errores ni warnings: `target/release/gliph-converter.exe`

---

## Fase 1 — Rediseño visual: DualSense oficial + *Liquid Glass* (Siguiente sesión)

- [ ] **Silueta y distribución oficial del DualSense**
  - Cuerpo estilizado con curvas/empuñaduras similares al mando real (dibujo vectorial con `egui::Painter` o SVG rasterizado).
  - **Touchpad central** con indicador de toque/clic y **barra LED lateral** iluminada en vivo.
  - **Izquierda**: D-Pad en cruz oficial + `Create`.
  - **Derecha**: Botones $\triangle, \bigcirc, \times, \square$ con posición, tamaño y colores sutiles oficiales + `Options`.
  - **Parte inferior simétrica**: Sticks analógicos **L** y **R** con anillo, desplazamiento suave y feedback de clic (`L3`/`R3`).
  - **Parte superior**: `L1` / `R1` y gatillos **L2 / R2** con llenado analógico progresivo (`0..255`).
  - **Centro inferior**: Botón **PS** y botón **Mute**.
- [ ] **Estilo visual *Liquid Glass***
  - Paleta profunda con degradados radiales suaves de fondo (azul PlayStation / cian / violeta muy sutil).
  - Tarjetas y botones con efecto cristal translúcido (opacidad cuidada, bordes finos con brillo especular superior, sombras difusas y esquinas redondeadas).
  - Micro-animaciones suaves en transiciones de estado (`CONECTADO`, `ESPERANDO USB/IP`, `DETENIDO`), pulsaciones de botones y presión de gatillos.
  - Revisar legibilidad y contraste de texto en todo el panel.

---

## Fase 2 — Integración real con Steam y estabilidad

- [ ] **Integración automática con `HidHideCLI`**
  - Ocultar automáticamente el DualSense Bluetooth real al iniciar el puente.
  - Agregar `gliph-converter.exe` a la *whitelist* de `HidHide` para que pueda seguir leyéndolo.
  - Restaurar visibilidad automáticamente al detener el puente o cerrar la app.
- [ ] **Compatibilidad USB más fiel**
  - Exponer el `iSerialNumber` real del mando en los descriptores USB.
  - Evaluar el **HID Report Descriptor exacto de 273 bytes** y, si algún juego lo requiere, mapear la interfaz HID como **IF 3** (con descriptores stub o dummy para interfaces 0–2).
  - Validar *Feature Reports* adicionales que Steam o juegos de Sony consulten.
- [ ] **Pruebas en juegos reales de Steam**
  - Probar detección en *Steam → Ajustes → Control* y en al menos 2–3 juegos con glifos nativos de PS5.
  - Verificar que no exista doble entrada ni desconexiones al suspender/reanudar el mando.
- [ ] **Auto-reconexión**
  - Reintentar lectura y re-acoplamiento si el DualSense se apaga por inactividad o se desconecta del Bluetooth.

---

## Fase 3 — Experiencia de escritorio y empaquetado

- [ ] **Modo ventana limpia**: ocultar la consola de Windows en el build *release* (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` para modo GUI).
- [ ] **Bandeja del sistema (*System Tray*)**: minimizar al tray con menú rápido (*Iniciar/Detener puente*, *Abrir ventana*, *Salir*).
- [ ] **Persistencia de configuración** (`config.toml` o JSON): recordar `auto-attach`, preferencia de `HidHide`, color de LED y si inicia minimizado.
- [ ] **Icono oficial** del ejecutable (`.ico` embebido en Windows) y opción de inicio automático con Windows.
- [ ] **Detección real del puerto USB/IP**: parsear `usbip.exe port` en lugar de asumir siempre el puerto `1` al hacer `detach`.

---

## Fase 4 — Sugerencias de features para implementar

- **Batería en tiempo real**: mostrar porcentaje y estado de carga del DualSense leyendo los bytes de batería del reporte `0x31`.
- **Control de Lightbar y LEDs de jugador**: selector de color RGB, brillo y modo dinámico (ej. color según nivel de batería).
- **Monitor de rendimiento y latencia**: tasa de sondeo en vivo (*polling rate* en Hz), paquetes BT recibidos, errores de CRC32 descartados y latencia del puente.
- **Deadzone y calibración visual**: ajuste interactivo de zona muerta para sticks L/R y gatillos L2/R2 con previsualización sobre la silueta del mando.
- **Soporte para DualSense Edge (`0x0DF2`)**: mostrar estado de botones traseros y perfiles Fn.
- **Visualizador de touchpad multitáctil**: mostrar en tiempo real la posición de los 2 dedos sobre el touchpad de la silueta oficial.
- **Telemetría IMU (giroscopio / acelerómetro)**: vista opcional en una pestaña de diagnóstico.
- **Perfiles por juego**: cambiar automáticamente configuración (ej. activar puente, color de LED o deadzone) según el proceso `.exe` activo.
- **Soporte multimando**: permitir conectar varios DualSense por Bluetooth exponiéndolos en `1-1`, `1-2`, etc.
- **Vibración de prueba / test de gatillos**: botones en la UI para comprobar que el canal de salida (`0x02` → `0x31`) responde en el mando físico.
- **Hápticos HD y audio por Bluetooth** *(investigación avanzada a largo plazo)*: reenvío de audio/hápticos como en proyectos estilo `vds` / `ds5-bt-haptics`.
