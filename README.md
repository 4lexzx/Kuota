# Préstamos S/U

App nativa de Android, hecha en Rust, para llevar tus préstamos: a quién le prestaste, cuánto te
falta cobrar y cuánto has ganado. Funciona sin internet, con los datos dentro del teléfono.

- **Préstamos** con cuotas por día, semana, 15 o 30 días, o con pagos libres, con o sin interés.
  Siempre se ve el capital, el interés y el total.
- **Cobros** completos o por partes, aplazar una fecha, abonar y deshacer. Lo de hoy, aparte.
- **Dinero**: capital prestado y libre, ganancias por semana, mes, año o los días que elijas, e
  historial de todo lo que entró y salió.
- **Clientes** con sus préstamos activos y los culminados por separado.
- **Recordatorios** en la mañana, y durante el día solo si falta cobrar.
- **Cuenta opcional**: con Google o con un correo, los datos se guardan solos en la nube y
  vuelven al cambiar de celular.
- Copias de seguridad y exportación a Excel.

El código y las instrucciones para crear el APK están en [app/](app/README.md).

**En este repositorio no hay datos de clientes.** Viven en tu teléfono y, si creas una cuenta, en
tu proyecto de Firebase.
