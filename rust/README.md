# Clipper Rust portátil para Windows x64

Aplicación de escritorio en Rust con egui, Windows Media Foundation, OpenGL, WASAPI y FFmpeg. El paquete de escritorio funciona sin Electron, Node, WebView ni los auxiliares de C# de la versión clásica.

- [Descargas para Windows](https://github.com/monzabj/cliply/releases/latest)

El ZIP portátil contiene la aplicación Rust. El instalador de la misma versión incluye la interfaz original de la 2.2. Cerrá la edición que estés usando desde la bandeja antes de abrir la otra.
- [Cambios y actualización](RELEASE.md)
- [Pruebas y consumo](RESULTADOS.md)

## Biblioteca

La primera apertura lee la configuración existente. Las preferencias nativas se guardan en `%APPDATA%/Clipper/rust-settings.json`. Se mantiene la biblioteca, incluidos los videos guardados en otras carpetas. Al escribir por primera vez un índice existente se guarda una copia de metadatos en `index.before-rust.json`. Las ediciones, movimientos y envíos a la papelera afectan a los archivos reales. Al guardar un recorte se conserva el video original en `.originals`.

La pista de inputs está activa de forma predeterminada si no elegiste una preferencia antes. Se puede desactivar en Ajustes. El archivo local editable puede incluir teclas de ventanas a pantalla completa, mouse y botones de control. Compartí solo el video si querés compartir el resultado.

## Desarrollo en Windows

Desde la raíz del repositorio con Rust MSVC, Windows SDK, Node y pnpm instalados, ejecutá `pnpm install --frozen-lockfile` y `./rust/package.ps1 -Portable` en PowerShell 7. Este script verifica FFmpeg, ejecuta las pruebas en modo release y empaqueta la edición portátil.

La prueba de actualización se ejecuta únicamente en un runner desechable de GitHub. Para probar el visor en un perfil aislado con clips sintéticos, ejecutá `python -B rust/check_viewer.py` después de compilar. Requiere Pillow.
