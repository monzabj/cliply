## Clipper 2.4 para Windows

La biblioteca vuelve a tener la barra lateral, el estado del búfer y la fila de grabación continua de la interfaz clásica. El visor respeta las proporciones del video incluso en ventanas chicas.

- Hacé clic derecho en la miniatura o el título para **copiar el archivo**, **abrir su ubicación** o **borrar**. Borrar pide confirmación y envía el clip y sus pistas a la papelera.
- Ajustá el recorte con los tiradores de la tira de miniaturas. En Computadora podés desplegar las aplicaciones grabadas por separado.
- Elegí el mapa de teclado o control, su posición y el color de pulsación. La pista opcional incluye movimiento y rueda del mouse en pantalla completa. Los clips anteriores conservan los datos que tenían.
- En Captura podés ver las fuentes disponibles. El búfer reintenta la conexión y espera en silencio si una ventana está cerrada. Después de un corte empieza a llenarse de nuevo.
- Automático prioriza H.264 con aceleración de hardware. VP9 genera WebM y requiere más CPU.
- Importá desde varias carpetas de Medal desde el menú de la biblioteca. Podés copiar o mover los archivos con verificación.

### Actualización

Desde la versión instalada, abrí **Ajustes → Buscar actualizaciones**. Si usaste la beta portátil, cerrala desde la bandeja antes de iniciar la versión instalada. También podés usar el [instalador en línea](https://github.com/monzabj/cliply/releases/download/installer/Clipper-Installer.exe). La actualización conserva la biblioteca y la configuración.

Los mapas y algunos controles están redibujados en Rust. El soporte de audio por proceso depende de Windows. Los datos de inputs quedan en un archivo local separado que puede incluir pulsaciones de teclas. Para compartir solo el resultado, copiá el video después de guardar los cambios.
