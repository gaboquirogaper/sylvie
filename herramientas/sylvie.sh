#!/bin/bash
# Probar, publicar e instalar Sylvie de corrido (Mac).
#
#   bash herramientas/sylvie.sh            → probar, y si te gusta, publicar e instalar
#   bash herramientas/sylvie.sh publicar   → directo a publicar e instalar
#   bash herramientas/sylvie.sh instalar   → instala la última versión publicada
#
# Nada se hace público hasta que los instaladores de Mac y Windows estén completos.

set -u
REPO="gaboquirogaper/sylvie"
cd "$(dirname "$0")/.." || exit 1

titulo() { printf '\n\033[1;32m▸ %s\033[0m\n' "$1"; }
fallo() { printf '\n\033[1;31m✗ %s\033[0m\n' "$1"; exit 1; }
cerrar_sylvie() { pkill -x sylvie 2>/dev/null; pkill -f "Sylvie.app" 2>/dev/null; sleep 1; }

# Última compilación de instaladores para ese código, y cómo va.
corrida() {
  gh run list --repo "$REPO" --workflow publicar.yml --limit 10 --json databaseId,headSha,createdAt \
    --jq "[.[] | select(.headSha == \"$1\")] | sort_by(.createdAt) | last | .databaseId // empty" 2>/dev/null
}
estado() { gh run view "$1" --repo "$REPO" --json status,conclusion --jq '.status + " " + (.conclusion // "")' 2>/dev/null; }

probar() {
  titulo "Abriendo Sylvie en modo prueba (la primera vez tarda unos minutos)"
  echo "  Cuando termines de probar, vuelve aquí y presiona Ctrl + C."
  cerrar_sylvie
  trap ':' INT
  npm install --no-audit --no-fund --silent
  npm run tauri dev
  trap - INT
  cerrar_sylvie
}

publicar() {
  command -v gh >/dev/null || fallo "Falta la herramienta gh de GitHub."
  gh auth status >/dev/null 2>&1 || fallo "Inicia sesión en GitHub con: gh auth login"
  VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version") || fallo "No pude leer la versión."
  TAG="v$VERSION"

  BORRADOR=$(gh release view "$TAG" --repo "$REPO" --json isDraft --jq .isDraft 2>/dev/null)
  [ "$BORRADOR" = "false" ] && fallo "La $TAG ya está publicada. Hay que subir el número de versión."

  titulo "Subiendo el código a GitHub"
  git add -A || fallo "Git no pudo preparar los cambios."
  if ! git diff --cached --quiet; then
    git commit -q -m "Sylvie $VERSION" || fallo "Git no pudo guardar los cambios."
  fi
  git push -q origin main || fallo "No se pudo subir. Revisa tu conexión."

  SHA=$(git rev-parse HEAD)
  ID=$(corrida "$SHA")
  ESTADO=""
  [ -n "$ID" ] && ESTADO=$(estado "$ID")
  case "$ESTADO" in
    "" | *failure* | *cancelled* | *timed_out*)
      # Primera vez, o el intento anterior falló: se reemplaza (nunca uno ya publicado).
      [ "$BORRADOR" = "true" ] && gh release delete "$TAG" --repo "$REPO" --yes >/dev/null 2>&1
      VIEJA="$ID"
      git push -q origin ":refs/tags/$TAG" >/dev/null 2>&1
      git tag -f "$TAG" >/dev/null && git push -q origin "refs/tags/$TAG" || fallo "No se pudo subir la etiqueta $TAG."
      ID=""
      for _ in $(seq 1 30); do
        ID=$(corrida "$SHA")
        [ -n "$ID" ] && [ "$ID" != "$VIEJA" ] && break
        ID=""
        sleep 5
      done
      [ -z "$ID" ] && fallo "GitHub no empezó a armarla. Míralo en https://github.com/$REPO/actions"
      ;;
    *) echo "  Ya se estaba armando: sigo desde ahí." ;;
  esac

  titulo "GitHub está armando los instaladores de Mac y Windows (unos 10 a 15 minutos)"
  echo "  Puedes dejar esto abierto y seguir con lo tuyo. Si se corta, vuelve a correr: bash herramientas/sylvie.sh publicar"
  while :; do
    ESTADO=$(estado "$ID")
    case "$ESTADO" in completed*) break ;; esac
    printf '.'
    sleep 15
  done
  echo
  case "$ESTADO" in
    *success*) ;;
    *) fallo "La compilación falló. No se publicó nada. Pásale este enlace a Claude: https://github.com/$REPO/actions/runs/$ID" ;;
  esac

  ARCHIVOS=$(gh release view "$TAG" --repo "$REPO" --json assets --jq '.assets[].name')
  for parte in aarch64.dmg x64.dmg x64-setup.exe; do
    echo "$ARCHIVOS" | grep -q "$parte" || fallo "Falta el instalador $parte. No se publicó nada."
  done

  titulo "Publicando la $TAG"
  gh release edit "$TAG" --repo "$REPO" --draft=false --latest >/dev/null || fallo "No se pudo publicar."
  echo "  https://github.com/$REPO/releases/latest"
}

instalar() {
  titulo "Instalando la última versión en tu Mac"
  case "$(uname -m)" in arm64) CHIP="aarch64" ;; *) CHIP="x64" ;; esac
  DIR=$(mktemp -d)
  gh release download --repo "$REPO" --pattern "*_${CHIP}.dmg" --dir "$DIR" || fallo "No se pudo descargar."
  hdiutil attach "$DIR"/*.dmg -nobrowse -quiet -mountpoint "$DIR/disco" || fallo "No se pudo abrir el instalador."
  if [ ! -d "$DIR/disco/Sylvie.app" ]; then
    hdiutil detach "$DIR/disco" -quiet
    fallo "El instalador vino incompleto. Tu Sylvie actual sigue igual."
  fi
  cerrar_sylvie
  rm -rf /Applications/Sylvie.app
  cp -R "$DIR/disco/Sylvie.app" /Applications/ || fallo "No se pudo copiar a Aplicaciones."
  hdiutil detach "$DIR/disco" -quiet
  xattr -dr com.apple.quarantine /Applications/Sylvie.app 2>/dev/null
  # La firma cambia en cada versión: sin esto, macOS muestra el permiso «activado» pero no lo respeta.
  tccutil reset ScreenCapture com.gabo.sylvie >/dev/null 2>&1
  tccutil reset Microphone com.gabo.sylvie >/dev/null 2>&1
  open /Applications/Sylvie.app
  titulo "Listo 🌱 Sylvie $(defaults read /Applications/Sylvie.app/Contents/Info CFBundleShortVersionString 2>/dev/null) instalada"
  echo "  Para la PC, pega esto en PowerShell:"
  echo "  irm https://raw.githubusercontent.com/$REPO/main/herramientas/instalar-windows.ps1 | iex"
}

case "${1:-todo}" in
  publicar) publicar && instalar ;;
  instalar) instalar ;;
  todo)
    probar
    printf '\n¿Funcionó todo? Escribe s para publicarla e instalarla, o Enter para dejarlo aquí: '
    read -r R
    case "$R" in s | S | si | sí | Si | Sí | SI) publicar && instalar ;; *) echo "Sin problema, no se publicó nada." ;; esac
    ;;
  *) fallo "No conozco «$1». Usa: publicar, instalar, o nada para probar primero." ;;
esac
