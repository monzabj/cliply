# Clipper en Linux

## Instalar, actualizar y desinstalar

```sh
curl -fsSL https://github.com/monzabj/cliply/releases/download/installer/Clipper-Installer-Linux.sh | sh
```

El instalador busca la versión estable más nueva que tenga paquete para Linux,
compara su SHA-256 con el que publica GitHub y la instala para tu usuario, sin
sudo. Volver a ejecutarlo actualiza. También se puede actualizar desde
**Atajos y ajustes → Buscar actualizaciones**.

Para desinstalar sin borrar clips ni ajustes:

```sh
curl -fsSL https://github.com/monzabj/cliply/releases/download/installer/Clipper-Installer-Linux.sh | sh -s -- --uninstall
```

Requisitos: procesador x86_64, glibc 2.28 o posterior, escritorio X11 o Wayland,
y PipeWire o PulseAudio para el sonido. No sirve para Alpine ni otras
distribuciones con musl.

## X11 y Wayland

| | X11 | Wayland |
| --- | --- | --- |
| Captura | ffmpeg (`x11grab`), varios monitores | Hasta cuatro fuentes, elegidas en el diálogo del escritorio |
| Codificador | NVENC o VAAPI si el `ffmpeg` del sistema los admite; si no, CPU | El de Chromium |
| Atajos globales | KDE: Preferencias del sistema. Otros: directos | KDE: Preferencias del sistema. Otros: portal GlobalShortcuts, si existe |
| Teclado y mouse en la pista de inputs | Sí | Solo en juegos que corren con XWayland |
| Controles | Sí | Sí |

En Wayland, **Captura → Agregar fuente** abre el diálogo del escritorio, donde
elegís una pantalla, una ventana o una región. **Cambiar** vuelve a abrirlo. El
permiso de cada fuente se guarda en `~/.config/clipper/portal-permissions.json`,
así que el escritorio no vuelve a preguntar al abrir Clipper si le permitiste
recordarlo. Pregunta de nuevo si lo que compartías ya no existe. Si cancelás el
diálogo, no se repite hasta que toques Armar, Empezar o uses un atajo.

## Atajos en KDE Plasma

Las teclas se registran en KGlobalAccel y aparecen en **Preferencias del sistema
→ Atajos → Clipper**. Un cambio hecho ahí o en Clipper vale para los dos lados.
Si otra aplicación ya usa una tecla, KDE no la entrega y Clipper lo avisa.

Si tu escritorio no permite registrar atajos, creá uno en su configuración con
uno de estos comandos. Clipper tiene que estar abierto:

```sh
~/.local/bin/clipper --clip      # duración del atajo principal
~/.local/bin/clipper --clip=60   # hasta 60 segundos, según lo que haya en el búfer
~/.local/bin/clipper --shot
~/.local/bin/clipper --quit
```

GNOME no muestra íconos de bandeja sin una extensión. En ese caso, abrir Clipper
de nuevo muestra la ventana, y el menú del ícono incluye **Salir de Clipper**.

El audio separado por aplicación usa `pactl` y `parec` (paquete
`pulseaudio-utils`, o `libpulse` en Arch). Sin ellos se graba la mezcla completa.

## Compilar

Hacen falta Rust estable, Node 24 y pnpm.

```sh
pnpm install
pnpm electron:build:linux   # dist/Clipper-x.y.z-linux-x86_64.AppImage y latest-linux.yml
pnpm test
```

Las versiones publicadas usan `CLIPPER_GLIBC=2.28` con `cargo-zigbuild` para
funcionar en distribuciones anteriores a la que compila. `pnpm
test:linux:integration` maneja la app real en la sesión gráfica actual y `pnpm
test:kde:integration` comprueba las fuentes y los atajos de KDE.

El ffmpeg incluido es estático y se cierra al leer MPEG-TS en distribuciones
recientes si intenta cargar los conversores de texto del sistema. `mediaEnv()`
en `electron/linux.js` lo evita: usalo en toda llamada nueva a ese binario.
