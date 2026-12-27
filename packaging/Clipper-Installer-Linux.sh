#!/bin/sh
# Instalador en línea de Clipper para Linux (x86_64).
#
# Busca la última versión publicada, la verifica y la instala para el usuario
# actual, sin sudo. Volver a ejecutarlo actualiza la instalación.
#
#   sh Clipper-Installer-Linux.sh               instala o actualiza
#   sh Clipper-Installer-Linux.sh --uninstall   desinstala (conserva los clips)

set -eu

REPO=monzabj/cliply
API=${CLIPPER_API:-https://api.github.com/repos/$REPO/releases?per_page=30}
DOWNLOADS=${CLIPPER_DOWNLOADS:-https://github.com/$REPO/releases/download}

DATA=${XDG_DATA_HOME:-$HOME/.local/share}
CONFIG=${XDG_CONFIG_HOME:-$HOME/.config}
APP_DIR=$DATA/clipper-app
APP=$APP_DIR/Clipper.AppImage
LAUNCHER=$HOME/.local/bin/clipper
DESKTOP=$DATA/applications/clipper.desktop
ICON=$DATA/icons/hicolor/256x256/apps/clipper.png
MARK='# Creado por el instalador de Clipper'

# Con doble clic no hay terminal: los mensajes salen por el escritorio.
say() {
  printf '%s\n' "$1"
  if [ ! -t 1 ] && command -v notify-send >/dev/null 2>&1; then
    notify-send -a Clipper Clipper "$1" 2>/dev/null || :
  fi
}
fail() {
  printf 'Error: %s\n' "$1" >&2
  if [ ! -t 2 ] && command -v notify-send >/dev/null 2>&1; then
    notify-send -u critical -a Clipper Clipper "$1" 2>/dev/null || :
  fi
  exit 1
}

fetch() { # url destino [progreso]
  if command -v curl >/dev/null 2>&1; then
    if [ "${3:-}" ] && [ -t 2 ]; then bar=--progress-bar; else bar=-sS; fi
    curl -fL $bar --retry 3 --connect-timeout 20 -A Clipper-Installer -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q --tries=3 --timeout=30 -U Clipper-Installer -O "$2" "$1"
  else
    fail "Hace falta curl o wget."
  fi
}

running() {
  for exe in /proc/[0-9]*/exe; do
    case $(readlink "$exe" 2>/dev/null || :) in
      # Montado por AppImage, o extraído cuando no hay FUSE.
      */.mount_*/clipper* | */appimage_extracted_*/clipper*) return 0 ;;
    esac
  done
  return 1
}

close_clipper() {
  running || return 0
  # Clipper termina de guardar las grabaciones antes de salir.
  say "Cerrando Clipper para continuar…"
  if [ -x "$LAUNCHER" ]; then "$LAUNCHER" --quit >/dev/null 2>&1 || :; fi
  i=0
  while running; do
    i=$((i + 1))
    [ "$i" -le 30 ] || fail "Clipper sigue abierto. Cerralo desde la bandeja y volvé a ejecutar el instalador."
    sleep 1
  done
}

refresh_menus() {
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA/applications" 2>/dev/null || :
  fi
}

uninstall() {
  close_clipper
  rm -f "$APP" "$DESKTOP" "$ICON" "$CONFIG/autostart/clipper.desktop"
  if grep -qF "$MARK" "$LAUNCHER" 2>/dev/null; then rm -f "$LAUNCHER"; fi
  rmdir "$APP_DIR" 2>/dev/null || :
  refresh_menus
  say "Clipper se desinstaló. Tus clips y ajustes siguen en su lugar."
}

# Una línea por archivo publicado: "tag nombre sha256", de la versión más nueva a
# la más vieja. Evita depender de jq o Python, que no están en todas las distros.
list_assets() {
  tr -d '\n\r' <"$1" | sed 's/"\(tag_name\|name\|digest\|prerelease\|draft\)" *: */\n&/g' | awk '
    function text(s) { sub(/^"[a-z_]*" *: */, "", s); if (s !~ /^"/) return ""; sub(/^"/, "", s); sub(/".*/, "", s); return s }
    /^"tag_name"/ { tag = text($0); stable = 1; name = "" }
    /^"(prerelease|draft)" *: *true/ { stable = 0 }
    /^"name"/ { name = text($0) }
    /^"digest"/ { digest = text($0); if (stable && tag != "" && name != "") print tag, name, digest }
  '
}

install_clipper() {
  [ "$(uname -s)" = Linux ] || fail "Este instalador es solo para Linux."
  case $(uname -m) in
    x86_64 | amd64) ;;
    *) fail "Clipper para Linux necesita un procesador x86_64. El tuyo es $(uname -m)." ;;
  esac
  command -v sha256sum >/dev/null 2>&1 || fail "Hace falta sha256sum (paquete coreutils)."

  mkdir -p "$APP_DIR" "$DATA/applications" "$(dirname "$ICON")" "$HOME/.local/bin"
  # Junto al destino, para que el reemplazo final sea instantáneo.
  temp=$(mktemp -d "$APP_DIR/.descarga-XXXXXX")
  trap 'rm -rf "$temp"' EXIT
  trap 'exit 130' INT TERM

  say "Buscando la última versión de Clipper…"
  fetch "$API" "$temp/releases.json" || fail "No se pudo consultar GitHub. Revisá tu conexión y volvé a intentar."

  # La versión estable más alta que incluya un paquete para Linux. Así, una
  # versión que por ahora salió solo para Windows no rompe este instalador.
  version=$(list_assets "$temp/releases.json" | awk '
    $1 ~ /^v[0-9]+\.[0-9]+\.[0-9]+$/ && $2 == "Clipper-" substr($1, 2) "-linux-x86_64.AppImage" { print substr($1, 2) }
  ' | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)
  [ "$version" ] || fail "Todavía no hay una versión de Clipper publicada para Linux."
  file=Clipper-$version-linux-x86_64.AppImage
  digest=$(list_assets "$temp/releases.json" | awk -v tag="v$version" -v name="$file" '$1 == tag && $2 == name { print $3; exit }')
  printf '%s\n' "$digest" | grep -Eq '^sha256:[0-9a-f]{64}$' || fail "GitHub no publicó la verificación de $file."
  digest=${digest#sha256:}

  if [ -f "$APP" ] && [ "$(sha256sum <"$APP" | cut -d' ' -f1)" = "$digest" ]; then
    say "Clipper $version ya está instalado. Revisando los accesos…"
    source=$APP
  else
    say "Descargando Clipper $version…"
    fetch "$DOWNLOADS/v$version/$file" "$temp/$file" progress || fail "No se pudo descargar Clipper."
    say "Verificando la descarga…"
    [ "$(sha256sum <"$temp/$file" | cut -d' ' -f1)" = "$digest" ] ||
      fail "La descarga no pasó la verificación de integridad. Volvé a ejecutar el instalador."
    chmod 755 "$temp/$file"
    source=$temp/$file
  fi

  (cd "$temp" && "$source" --appimage-extract clipper.png >/dev/null 2>&1 &&
    "$source" --appimage-extract 'usr/share/icons/hicolor/256x256/apps/clipper.png' >/dev/null 2>&1) || :
  for picture in "$temp/squashfs-root/usr/share/icons/hicolor/256x256/apps/clipper.png" "$temp/squashfs-root/clipper.png"; do
    if [ -f "$picture" ]; then cp -L "$picture" "$ICON"; break; fi
  done

  if [ "$source" != "$APP" ]; then
    close_clipper
    mv -f "$source" "$APP"
  fi

  if [ ! -e "$LAUNCHER" ] || grep -qF "$MARK" "$LAUNCHER" 2>/dev/null; then
    cat >"$LAUNCHER" <<LAUNCH
#!/bin/sh
$MARK
app='$(printf '%s' "$APP" | sed "s/'/'\\\\''/g")'
# Sin FUSE el paquete se extrae solo antes de arrancar.
if [ ! -e /dev/fuse ] || ! { command -v fusermount3 || command -v fusermount; } >/dev/null 2>&1; then
  export APPIMAGE_EXTRACT_AND_RUN=1
fi
exec "\$app" "\$@"
LAUNCH
    chmod 755 "$LAUNCHER"
    command=$LAUNCHER
  else
    say "Ya existe otro programa en $LAUNCHER, así que no se reemplazó."
    command=$APP
  fi

  exec_line=$(printf '%s' "$command" | sed 's/[\\"`$]/\\\\&/g; s/%/%%/g')
  cat >"$DESKTOP" <<ENTRY
[Desktop Entry]
Type=Application
Name=Clipper
Comment=Guarda los últimos segundos de tu pantalla
Exec="$exec_line"
Icon=clipper
Terminal=false
Categories=AudioVideo;Recorder;
StartupWMClass=clipper
StartupNotify=true
Actions=clip;shot;quit;

[Desktop Action clip]
Name=Guardar clip
Exec="$exec_line" --clip

[Desktop Action shot]
Name=Captura de pantalla
Exec="$exec_line" --shot

[Desktop Action quit]
Name=Salir de Clipper
Exec="$exec_line" --quit
ENTRY
  refresh_menus

  say "Clipper $version quedó instalado. Buscalo en el menú de aplicaciones."
  if ! command -v pactl >/dev/null 2>&1 || ! command -v parec >/dev/null 2>&1; then
    say "Para separar el audio por aplicación instalá el paquete pulseaudio-utils (libpulse en Arch)."
  fi
  if [ -z "${CLIPPER_NO_LAUNCH:-}" ] && [ "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    if command -v setsid >/dev/null 2>&1; then
      setsid "$command" >/dev/null 2>&1 </dev/null &
    else
      nohup "$command" >/dev/null 2>&1 </dev/null &
    fi
  fi
}

main() {
  [ "${HOME:-}" ] || fail "No está definida la carpeta personal (HOME)."
  [ "$(id -u)" != 0 ] || [ "${CLIPPER_ALLOW_ROOT:-}" ] || fail "Ejecutá el instalador con tu usuario, sin sudo."
  case ${1:-} in
    '') install_clipper ;;
    --uninstall) uninstall ;;
    *) fail "Opción desconocida: $1" ;;
  esac
}

# En la última línea: una descarga cortada con "curl | sh" no ejecuta nada.
main "$@"
