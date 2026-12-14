# Consumo de Clipper en Windows · 14 de diciembre de 2026

En el equipo de prueba, con dos monitores y audio por aplicación activado, la beta usó **36 % menos memoria privada, 31 % menos memoria de video y 48 % menos CPU** que la 2.2.0 durante la ventana medida. El uso del codificador de la GPU fue similar. El costo de CPU aumentó al reproducir video y también durante una de las pruebas sin audio.

## Promedios de todo el árbol de procesos

Las parejas de valores muestran **2.2.0 → 2.3.0-beta.1**. CPU es el porcentaje de la capacidad total de los 16 procesadores lógicos. Las memorias están en MiB.

| Prueba | Segundos | CPU % | Memoria privada | RAM residente¹ | VRAM dedicada | Procesos |
|---|---:|---:|---:|---:|---:|---:|
| Bandeja sin grabar | 16 | 0,024 → 0,018 | 273 → 70 | 389 → 75 | 56 → 14 | 4 → 1 |
| 1080p60 | 16 | 0,598 → 0,311 | 557 → 307 | 520 → 177 | 214 → 137 | 6 → 3 |
| Dos monitores | 27 | 0,524 → 0,643 | 768 → 500 | 606 → 263 | 324 → 230 | 8 → 5 |
| Dos monitores y audio por app | 30 | 2,079 → 1,087 | 823 → 530 | 782 → 297 | 330 → 226 | 11 → 5 |
| Guardar 30 s mientras sigue la captura² | 6 | 10,001 → 0,911 | 909 → 499 | 687 → 264 | 349 → 230 | 8,8 → 5 |
| Reproducir MP4 1080p60³ | 16 | 0,878 → 3,013 | 521 → 197 | 695 → 174 | 162 → 82 | 5 → 1 |

¹ La suma de la memoria residente puede contar páginas compartidas más de una vez. Memoria privada mide compromiso privado. No equivale al uso físico de RAM. [Datos de promedios y picos](results.json) incluye procesos, hilos, handles, lecturas y escrituras en MiB/s, memoria compartida de GPU y utilización por motor. Las lecturas y escrituras incluyen tuberías y caché. El muestreo cada 500 ms puede omitir procesos muy breves y sus picos.

² El guardado tardó aproximadamente 842 ms en la versión clásica y 672 ms en la beta hasta que apareció el clip en el índice. La beta guardó 30,21 s. La captura toma en cuenta los cuadros clave. Los tiempos incluyen el intervalo de consulta de los scripts. El trabajo posterior difiere, en particular la generación de vistas previas. La media de CPU de esos seis segundos incluye toda esa actividad.

³ Patrón H.264 sin audio, ventanas ocultas, después de iniciar la reproducción. Chromium informó 1.027 cuadros totales y 7 descartados a los 17,00 s. Media Engine informó 1.019 renderizados y 6 descartados a los 17,05 s. Los contadores de ambas API tienen definiciones distintas. Con mapa visible o audio a mezclar se usa el editor con composición propia. Una prueba intermedia con ese motor, sin mapa, midió 10,58 % de CPU. El costo de componer las capas y la reproducción en una ventana visible requieren mediciones adicionales.

## Condiciones y alcance

- Windows 11 Pro, Ryzen 7 5700, RTX 5060 Ti, dos pantallas de 1920×1080 y 1366×768, H.264 NVENC, 60 FPS y 12 Mbps por pantalla. Un ensayo por fila y versión, con procesos descendientes de Clipper, incluido FFmpeg. La aplicación instalada siguió activa en segundo plano y quedó fuera de los árboles de prueba.
- Perfiles temporales y una biblioteca inicial de un video. El escritorio capturado y las aplicaciones con sonido pueden variar entre pasadas. No se midieron pérdida de FPS en juegos, consumo eléctrico, carga térmica ni estabilidad durante horas.
- Sin micrófono ni registro de inputs en los perfiles de prueba. Búfer de 30 s sin audio, salvo la prueba por app con audio del sistema, separación habilitada y capacidad de 120 s. Esa medición empezó tras 8 s y duró 30 s, antes de llenar toda la capacidad. No se fijó la cantidad de procesos que emitían sonido. El codificador de video promedió 18,12 % → 17,80 % y las escrituras 3,36 → 2,94 MiB/s en esa prueba.
- Como referencia independiente, en una sesión ya abierta de la 2.2.0 con dos monitores y los auxiliares de audio e inputs, se midieron durante 35 s 3,44 % de CPU, 1.071 MiB privados, 381 MiB de VRAM y 14 procesos. Esta carga es distinta de las filas de arriba.
- Tamaño local descomprimido aproximado de 451 MiB en la clásica y 86 MiB en la beta con FFmpeg. El ejecutable Rust solo ocupa 6,9 MiB.

## Seguimiento del visor en 2.4.0-beta.1

Dos ejecuciones de 16 segundos del binario local de [d2b8392](https://github.com/monzabj/cliply/commit/d2b839294133c3cf4f272156c3fbfc3bc85de2f0), con MP4 sintético H.264 a 1920×1080, 60 fps, 12 Mbps, ventana oculta, sin audio ni mapa. Para repetir esta prueba sin capturar el escritorio, ejecutá `python -B rust/compare.py --play-only` con psutil instalado.

| Ejecución | CPU total | Privada (MiB) | Residente (MiB) | VRAM (MiB) | Renderizados | Descartados |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 1,360 % | 195,9 | 172,4 | 72,8 | 1012 | 5 |
| 2 | 1,165 % | 189,0 | 169,1 | 72,8 | 1009 | 6 |

La CPU fue menor que en la primera beta Rust y mayor que en 2.2.0. El resultado no permite concluir una mejora frente a 2.3.0 ni extrapolar a reproducción visible con inputs.

Con Pillow instalado, `python -B rust/check_viewer.py` verifica el contorno de un video sintético en el visor compuesto. Pasaron las seis combinaciones. Esta prueba usa el compositor para incluir los píxeles del video en la imagen de prueba. La superficie nativa de reproducción directa se mide por separado.

| Video | Imagen en ventana de 1210×760 | Imagen en ventana de 720×480 |
|---|---:|---:|
| 1920×1080 | 748×421 | 352×198 |
| 1920×800 | 1010×421 | 476×198 |
| 720×1280 | 236×421 | 112×198 |

## Verificaciones funcionales

- Tras detener únicamente el codificador del perfil de prueba, la beta volvió a acumular al menos medio segundo de video en 1,67 s. Se guardó y decodificó sin errores un clip posterior de 4,87 s. El contenido anterior al corte se pierde.
- Se guardó un clip durante una grabación continua, con directorio y nombre personalizados. La grabación siguió avanzando y se verificaron su marcador y la decodificación de ambos archivos.
- Se probaron dos recortes sucesivos con mapa de inputs y restauración byte por byte, deduplicación por contenido de Medal, protección de índices dañados, detección de pantalla y búsqueda dentro del video. Una mezcla sintética de tres tonos confirmó que silenciar dos pistas conserva la tercera y los originales.
- Se leyeron copias locales de índices con 307 videos, 76 imágenes y 985 rutas referenciadas. Esto valida la lectura de metadatos. No se abrió individualmente cada video. El repositorio contiene únicamente mediciones agregadas.

## Repetir

En Windows, con Python 3 y psutil, ejecutá `python -B rust/compare.py` tras compilar con `rust/package.ps1`. Para la referencia configurá `CLIPPER_ELECTRON_PATH` con el ejecutable 2.2.0 y `CLIPPER_PLAYWRIGHT_MODULE` con la ruta a Playwright si hace falta. Ejecutá `node rust/baseline.cjs` con las dependencias de la app clásica instaladas. Repetí ambos comandos con `--extended` para audio por aplicación. Los scripts usan las dos pantallas indicadas y guardan solo resultados locales en `.test-artifacts`. El test de recuperación asume que la pantalla de 1920×1080 es la salida DXGI 0. No corras los dos perfiles de prueba simultáneamente.
