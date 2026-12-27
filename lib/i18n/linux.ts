import type { DictKey } from './dictionaries'

/** Wayland is Linux with an extra set of rules, so it falls back to `linux`. */
export type TextPlatform = 'linux' | 'wayland' | null

type Texts = Partial<Record<DictKey, string>>

const linux: Record<'en' | 'es', Texts> = {
  en: {
    'selection.deleteDone': '{n} clips sent to the trash.',
    'viewer.deleteFailed': 'The file could not be moved to the trash.',
    'viewer.deleteBodyDesktop': 'The file goes to the trash.',
    'settings.appAudioDesc': 'On by default. Needs PipeWire or PulseAudio with pactl and parec. Keeps editable tracks for apps heard in new clips and uses more memory and CPU. Turn it off for microphone + whole computer only.',
    'settings.micDeviceDesc': 'Which microphone to mix in. Default follows the system.',
    'settings.launchOnStartup': 'Start with the session',
    'top.hotkeyFailed': 'The system would not give Clipper the key {keys}. Another app is holding it. Pick a different one.',
    'update.unsupportedDesc': 'Updates work in the copy placed by the Linux installer, not when running from source.',
  },
  es: {
    'viewer.deleteBodyDesktop': 'El archivo se manda a la papelera.',
    'settings.appAudioDesc': 'Activado por defecto. Necesita PipeWire o PulseAudio con pactl y parec. Guarda pistas editables de las apps que suenan en nuevos clips y usa más memoria y CPU. Desactivalo para grabar solo micrófono + computadora completa.',
    'settings.micDeviceDesc': 'Cuál micrófono mezclar. Por defecto sigue al del sistema.',
    'settings.micDefault': 'El del sistema',
    'settings.launchOnStartup': 'Arrancar con la sesión',
    'top.hotkeyFailed': 'El sistema no le dio a Clipper la tecla {keys}. Otra app la tiene agarrada. Elegí otra.',
    'update.unsupportedDesc': 'Las actualizaciones andan en la copia que deja el instalador de Linux, no corriendo desde el código.',
  },
}

const wayland: Record<'en' | 'es', Texts> = {
  en: {
    'top.recordingN': 'Recording {n} sources',
    'settings.autoArmAll': 'All sources',
    'settings.redoSetup': 'Set up again',
    'gallery.filterSource': 'Filter by game or source',
    'gallery.filterAll': 'All games and sources',
    'setup.title': 'Set up Clipper',
    'setup.oneFound': 'When you finish, your desktop will ask what to record. You can add more sources under Capture.',
    'toast.noSource': '"{name}" has no source. Add one under Capture.',
    'top.nothingPicked': 'No source yet',
    'settings.launchOnStartupDesc': 'Open Clipper when you log in. On Wayland your desktop may ask which screen to share each time.',
    'top.hotkeyFailed': 'Your Wayland desktop does not let Clipper register {keys}. Add a shortcut in the system settings that runs: clipper --clip',
    'toast.hotkeyFailed': 'Could not bind {keys}. Add a system shortcut that runs: clipper --clip',
  },
  es: {
    'top.recordingN': 'Grabando {n} fuentes',
    'settings.autoArmAll': 'Todas las fuentes',
    'settings.redoSetup': 'Volver a configurar',
    'gallery.filterSource': 'Filtrar por juego o fuente',
    'gallery.filterAll': 'Todos los juegos y fuentes',
    'setup.title': 'Prepará Clipper',
    'setup.oneFound': 'Al terminar, tu escritorio te va a preguntar qué grabar. Podés agregar más fuentes en Captura.',
    'toast.noSource': '«{name}» no tiene una fuente. Agregá una en Captura.',
    'top.nothingPicked': 'Todavía no agregaste una fuente',
    'settings.launchOnStartupDesc': 'Abrir Clipper al iniciar sesión. En Wayland tu escritorio puede preguntar qué pantalla compartir cada vez.',
    'top.hotkeyFailed': 'Tu escritorio Wayland no deja que Clipper registre {keys}. Creá un atajo en la configuración del sistema que ejecute: clipper --clip',
    'toast.hotkeyFailed': 'No se pudo asignar {keys}. Creá un atajo del sistema que ejecute: clipper --clip',
  },
}

export function platformText(lang: 'en' | 'es', platform: TextPlatform, key: DictKey): string | undefined {
  if (!platform) return undefined
  return (platform === 'wayland' ? wayland[lang][key] : undefined) ?? linux[lang][key]
}
