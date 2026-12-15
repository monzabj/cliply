## Clipper 2.4.5 para Windows

En la edición clásica, las teclas de función sin modificadores asignadas a clips tienen un respaldo mediante Raw Input cuando el juego está en pantalla completa. Cada tecla usa la pantalla y la duración elegidas en Ajustes. Las combinaciones con Ctrl conservan su propia duración.

## Clipper 2.4.4 para Windows

En la edición clásica, Clipper conserva el último tramo útil cuando DXGI se interrumpe al cambiar a pantalla completa. Si se pide un clip durante la reconexión, puede guardarse ese tramo. Los segundos sin captura quedan fuera del video.

Si DXGI se reinicia varias veces seguidas, Clipper prueba la captura alternativa en la misma pantalla. El atajo fijado a un monitor que ya está grabando evita volver a enumerar las pantallas cuando puede confirmar su identidad física.

## Clipper 2.4.3 para Windows

Al tocar **Borrar**, la tarjeta o el visor muestran **¿Seguro?** y un botón rojo en el mismo lugar. El archivo se envía a la papelera al confirmar. Podés cancelar o cerrar el menú para salir de la confirmación.

## Clipper 2.4.2 para Windows

El instalador vuelve a incluir la interfaz original de Clipper 2.2. La ventana y el ejecutable recuperan la tijera gris sobre fondo amarillo. En la bandeja se usa la tijera transparente original, gris en reposo y amarilla mientras hay captura.

La interfaz clásica usa Electron con los módulos de captura de la 2.2. Conserva la biblioteca, los atajos y las preferencias. El menú de clic derecho permite copiar el clip, mostrarlo en el Explorador o enviarlo a la papelera con confirmación.

La interfaz hecha completamente en Rust sigue disponible en el ZIP portátil de esta versión. Las dos ediciones usan un bloqueo común para evitar escribir en la biblioteca al mismo tiempo.
