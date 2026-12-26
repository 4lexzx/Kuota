//! Kuota: la app. La interfaz está en `ui/`, las reglas en `nucleo`.

pub mod actualizar;
mod control;
pub mod nube;
mod plataforma;

slint::include_modules!();

use nucleo::base::Base;
use nucleo::fecha::Fecha;
use std::path::Path;

pub(crate) const ARCHIVO: &str = "prestamos.db";

/// Crea la ventana con los datos de `carpeta`, sin mostrarla todavía.
pub fn preparar(carpeta: &Path) -> Result<App, slint::PlatformError> {
    let app = App::new()?;
    control::conectar(&app, carpeta);
    Ok(app)
}

/// Abre la app y se queda hasta que se cierra.
pub fn ejecutar(carpeta: &Path) -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;
    preparar(carpeta)?.run()
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn texto_aviso(carpeta: &Path, repaso: bool) -> Option<String> {
    let ruta = carpeta.join(ARCHIVO);
    if !ruta.exists() {
        return None;
    }
    let hoy = Fecha::hoy();
    let base = Base::abrir(&ruta).ok()?;
    let panel = nucleo::informes::panel(&base.prestamos(hoy).ok()?, hoy);
    let reponer = nucleo::informes::por_reponer(&base.movimientos().ok()?);
    let (titulo, cuerpo) = nucleo::informes::aviso(&panel, &reponer, hoy, repaso)?;
    Some(format!("{titulo}\n{cuerpo}"))
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let carpeta = app.internal_data_path().unwrap_or_default();
    plataforma::iniciar(&app);
    if slint::android::init(app).is_ok() {
        let _ = ejecutar(&carpeta);
    }
}
