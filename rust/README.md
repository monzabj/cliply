# Clipper Rust para Windows x64

Esta beta portátil tiene interfaz, bandeja, atajos, gestión de la biblioteca, editor, audio e inputs en Rust. Usa las API de Windows, OpenGL y el ejecutable de FFmpeg incluido para capturar, codificar y procesar archivos. Funciona sin Electron, Node, WebView ni los auxiliares de C# de la versión clásica.

## Probar la beta

1. Salí de Clipper desde el menú de la bandeja. No abras ambas versiones a la vez.
2. Extraé todo el ZIP en una carpeta nueva y ejecutá `Clipper.exe`. Mantené `ffmpeg.exe` al lado.
3. En **Captura** comprobá las pantallas y los atajos. En **Ajustes** podés activar la pista de inputs opcional. El archivo editable puede contener teclas de ventanas a pantalla completa y botones de control. Compartí solo el MP4 si querés compartir el video.
4. Para volver, salí desde la bandeja y abrí tu instalación habitual. El instalador en línea y el actualizador estable siguen en la versión clásica.

La primera apertura lee la configuración existente. La beta guarda sus preferencias en `%APPDATA%/Clipper/rust-settings.json`. Usa la misma biblioteca, incluidos los videos guardados en otras carpetas. Al escribir por primera vez un índice existente guarda una copia `index.before-rust.json`. Esa copia contiene metadatos. Las ediciones, movimientos y envíos a la papelera afectan los archivos reales. Al guardar un recorte se conserva el video original en `.originals`.

## Qué probar

- Búfer por monitor y ventana, reintento automático y espera silenciosa de ventanas cerradas. Al perder la captura vuelve a llenar el búfer desde cero.
- Grabación continua con nombre, carpeta, atajo opcional y momentos destacados.
- Importación por copia desde una carpeta de Medal, selección múltiple, capturas y búsqueda.
- Visor proporcional, recortes reversibles, capas de audio, mapas de control y teclado, color, escala y posición.

## Alcance

Todavía faltan la actualización automática de la beta, el inicio automático propio, algunos ajustes de la versión clásica, la previsualización al pasar el mouse, la tira de miniaturas y las opciones avanzadas de importación. Los mapas están redibujados y la pista nueva no guarda movimiento ni rueda del mouse. El audio por aplicación depende de la compatibilidad de Windows. Modificar una aplicación reconstruye la mezcla con las pistas aisladas disponibles. Si falta una pista, ese sonido puede quedar fuera de la mezcla. La grabación continua aprovecha el codificador activo de la fuente y su recuperación es distinta de la del búfer.

La beta reduce la memoria en las pruebas de captura. La reproducción requiere más CPU que la versión clásica en el equipo de prueba. Ver [mediciones y condiciones](https://github.com/monzabj/cliply/blob/main/rust/RESULTADOS.md).

## Compilar

Con Rust estable para Windows MSVC, PowerShell 7 y FFmpeg 6.1.1 win32-x64 de ffmpeg-static b6.1.1, ejecutá desde la raíz `./rust/package.ps1 -FFmpegDir C:\ruta\a\ffmpeg-static`. La carpeta debe contener el ejecutable y sus archivos .LICENSE y .README. Para comprobar solo el código usá `cargo check --locked --manifest-path rust/Cargo.toml`. Las herramientas en Python y JavaScript son para comparar procesos y quedan fuera del ZIP.
