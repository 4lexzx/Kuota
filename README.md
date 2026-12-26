# Kuota

Gestor de préstamos para Android, hecho en Rust: a quién le prestaste, cuánto te
falta cobrar y cuánto has ganado. Funciona sin internet, con los datos dentro del teléfono.

**[Descargar la app](https://kuota-prestamos.vercel.app/)** (Android 8 o más nuevo)

- **Préstamos** con cuotas por día, semana, 15 o 30 días, o con pagos libres, con o sin interés.
  Siempre se ve el capital, el interés y el total.
- **Cobros** completos o por partes, aplazar una fecha, abonar y deshacer. Lo de hoy, aparte.
- **Dinero**: capital prestado y libre, ganancias por semana, mes, año o los días que elijas, e
  historial de todo lo que entró y salió.
- **Clientes** con sus préstamos activos y los culminados por separado.
- **Recordatorios** en la mañana, y durante el día solo si falta cobrar.
- **Mensajes de cobro por WhatsApp**: a uno o a todos los del día, uno tras otro, con tu propio texto.
- **Cuenta opcional**: con Google o con un correo, los datos se guardan solos en la nube y
  vuelven al cambiar de celular.
- Copias de seguridad y exportación a Excel.
- **Actualizaciones** desde la misma app: avisa cuando hay una versión nueva y la instala encima, sin perder datos.

El código y las instrucciones para crear el APK están en [app/](app/README.md). La página de descarga está en `web/`; se publica
sola al subir cambios, y ofrece siempre el APK de la última versión publicada en Releases.

**En este repositorio no hay datos de clientes.** Viven en tu teléfono y, si creas una cuenta, en
tu proyecto de Firebase.
