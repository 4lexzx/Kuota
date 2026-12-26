# Kuota para Android

App nativa hecha en Rust: interfaz con [Slint](https://slint.dev) y datos en SQLite, dentro del teléfono.

| Carpeta | Qué hay |
|---|---|
| `nucleo/` | Cálculos, base de datos, copias de seguridad. Sin nada de pantalla |
| `movil/` | Interfaz (`ui/*.slint`) y lo que la conecta con el núcleo (`src/control.rs`) |
| `android/` | Manifiesto, iconos y tres clases Java: selector de archivos, entrada con Google y recordatorios de cobro, que Android solo ofrece desde Java |

## Crear el APK

Desde Git Bash, en esta carpeta:

```
./compilar-apk.sh
```

Queda en `salida/` y, si existe, también en `Documents/Proyectos/Apk y exe/Kuota.apk`
(se cambia con `CARPETA_APK`). Para subir de versión, cambia `version` en `Cargo.toml`.

Se firma con `~/.android/debug.keystore`. **Guarda una copia de ese archivo**: Android solo
actualiza una app si el APK nuevo tiene la misma firma. Para usar otra clave, define
`CLAVE_ARCHIVO`, `CLAVE_ALIAS` y `CLAVE_PASE`.

## Cuenta en la nube

La app trabaja siempre con su base local. Con una cuenta (Ajustes), `movil/src/nube.rs` guarda la
última versión completa en Firestore, en `copias/{uid}`. Si dos celulares cambiaron por separado,
la app pregunta con qué datos quedarse.

- `movil/nube.txt`: proyecto de Firebase y su clave web, que es pública. Vacío, la app funciona sin cuenta.
- Con Google entra por el selector de cuentas de Android 14 o más (`Google.java`). Exige que la huella
  SHA-1 de la firma del APK esté registrada en la app de Android del proyecto: si cambias de firma,
  agrega la nueva en la consola.
- `firestore.rules`: cada cuenta solo lee y escribe su propia copia. Es lo publicado en la consola.

## Publicar una versión

1. Sube `version` en `Cargo.toml`, crea el APK y publica en GitHub un release `vX.Y.Z` con el
   archivo `Kuota.apk`. El número debe ser el mismo.
2. Quien ya tiene la app recibe el aviso y la actualiza desde ahí (`movil/src/actualizar.rs` la
   descarga e `Instalar.java` la instala encima). La página ofrece siempre el último release.

Las versiones nuevas deben ir firmadas con la misma clave, o Android no las instala.

## Pruebas

```
cargo test -p nucleo
cargo test -p prestamos --test nube
cargo run -p prestamos --example capturas -- carpeta-nueva
```

La última recorre la app con datos inventados y guarda una imagen de cada pantalla.
