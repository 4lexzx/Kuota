#!/usr/bin/env bash
# Crea el APK sin Gradle. Desde Git Bash, dentro de `app/`:
#   ./compilar-apk.sh                 APK final para teléfonos (arm64)
#   ./compilar-apk.sh rapido x86_64   APK de prueba para el emulador
# Firma con la clave de depuración, salvo que se definan CLAVE_ARCHIVO,
# CLAVE_ALIAS y CLAVE_PASE.
set -euo pipefail
cd "$(dirname "$0")"
source ./entorno.sh
perfil="${1:-release}"; destino="${2:-aarch64}"
declare -A abis=([aarch64]=arm64-v8a [x86_64]=x86_64)
abi="${abis[$destino]}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
IFS=. read -r a b c <<< "$version"
codigo=$((a * 10000 + b * 100 + c))
bt="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
jar="$ANDROID_HOME/platforms/$ANDROID_PLATFORM/android.jar"
sdk="${ANDROID_PLATFORM#android-}"; sdk="${sdk%%.*}"
java="$JAVA_HOME/bin"
tmp="target/apk-$destino"; rm -rf "$tmp"; mkdir -p "$tmp/gen" "$tmp/clases" "$tmp/lib/$abi" salida

cargo build --locked --profile "$perfil" --target "$destino-linux-android" -p prestamos --lib
cp "target/$destino-linux-android/$perfil/libprestamos.so" "$tmp/lib/$abi/"
# El programa guarda rutas de esta PC para sus mensajes de error: fuera el nombre de usuario.
usuario="$(basename "$(cygpath -u "$USERPROFILE")")"
# En binario (-b) y sin cambiar de tamaño: si no, Android no puede abrir el archivo.
so="$tmp/lib/$abi/libprestamos.so"; antes="$(stat -c %s "$so")"
LC_ALL=C sed -b -i -E "s#(Users[\\/])$usuario#\1${usuario//?/_}#g" "$so"
[ "$(stat -c %s "$so")" = "$antes" ] || { echo "error: el programa cambió de tamaño"; exit 1; }

"$bt/aapt2" compile --dir android/res -o "$tmp/res.zip"
"$bt/aapt2" link "$tmp/res.zip" -I "$jar" --manifest android/AndroidManifest.xml --java "$tmp/gen" \
  --min-sdk-version 26 --target-sdk-version "$sdk" --version-code "$codigo" --version-name "$version" -o "$tmp/base.apk"
"$java/javac" -nowarn --release 11 -encoding UTF-8 -cp "$jar" -d "$tmp/clases" $(find android/java "$tmp/gen" -name '*.java')
"$java/java" -cp "$bt/lib/d8.jar" com.android.tools.r8.D8 --release --min-api 26 --lib "$jar" --output "$tmp" $(find "$tmp/clases" -name '*.class')
# Sin comprimir la biblioteca: Android la usa desde el APK y no ocupa el doble.
"$java/jar" -u -f "$tmp/base.apk" -M -0 -C "$tmp" lib
"$java/jar" -u -f "$tmp/base.apk" -M -C "$tmp" classes.dex
"$bt/zipalign" -f -P 16 4 "$tmp/base.apk" "$tmp/alineado.apk"
apk="salida/Kuota-$version-$abi.apk"
"$java/java" -jar "$bt/lib/apksigner.jar" sign --ks "${CLAVE_ARCHIVO:-$(cygpath -m "$HOME")/.android/debug.keystore}" \
  --ks-key-alias "${CLAVE_ALIAS:-androiddebugkey}" --ks-pass "pass:${CLAVE_PASE:-android}" --v4-signing-enabled false --out "$apk" "$tmp/alineado.apk"
ls -l "$apk"

# Con el APK final, deja siempre la última versión a mano y con el mismo nombre.
mano="${CARPETA_APK:-$(cygpath -u "$USERPROFILE")/Documents/Proyectos/Apk y exe}"
if [ "$perfil" = release ] && [ "$destino" = aarch64 ] && [ -d "$mano" ]; then
  cp "$apk" "$mano/Kuota.apk"
  ls -l "$mano/Kuota.apk"
fi
