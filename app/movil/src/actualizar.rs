//! Versiones nuevas: mira cuál es la última publicada en GitHub y la descarga.
//! Instalarla es cosa de Android, que solo la acepta si trae la misma firma.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Version = (u32, u32, u32);

fn leer(v: &str) -> Option<Version> {
    let mut n = v.split('.').map(|p| p.parse().ok());
    let version = (n.next()??, n.next()??, n.next()??);
    n.next().is_none().then_some(version)
}

/// En la PC solo busca si una prueba dice dónde.
fn sitio() -> Option<String> {
    if cfg!(target_os = "android") {
        Some("https://github.com/4lexzx/Kuota/releases".into())
    } else {
        std::env::var("KUOTA_DESCARGAS").ok()
    }
}

fn agente(segundos: u64, saltos: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(saltos)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(segundos)))
        .build()
        .into()
}

/// La versión publicada, si es más nueva que esta. `Err` es que no se pudo mirar.
///
/// Se lee de a dónde lleva `latest`: la API de GitHub limita las consultas por
/// conexión, y los celulares de un mismo operador comparten la suya.
pub fn nueva() -> Result<Option<String>, ()> {
    let Some(sitio) = sitio() else { return Ok(None) };
    let r = agente(12, 0).get(format!("{sitio}/latest")).call().map_err(drop)?;
    let destino = r.headers().get("location").and_then(|l| l.to_str().ok()).ok_or(())?;
    let v = destino.rsplit_once("/tag/v").ok_or(())?.1;
    let publicada = leer(v).ok_or(())?;
    Ok((Some(publicada) > leer(env!("CARGO_PKG_VERSION"))).then(|| v.to_owned()))
}

fn archivo(carpeta: &Path, version: &str) -> PathBuf {
    carpeta.join("actualizacion").join(format!("{version}.apk"))
}

/// Descarga esa versión y avisa del avance de 0 a 100. Si ya estaba, la reusa.
pub fn descargar(carpeta: &Path, version: &str, mut avance: impl FnMut(i32)) -> Option<PathBuf> {
    let final_ = archivo(carpeta, version);
    if final_.exists() {
        return Some(final_);
    }
    leer(version)?;
    std::fs::create_dir_all(final_.parent()?).ok()?;
    let mut r = agente(900, 5).get(format!("{}/download/v{version}/Kuota.apk", sitio()?)).call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let total = r.body().content_length().filter(|t| *t > 0)?;
    let parcial = final_.with_extension("parte");
    let mut salida = std::fs::File::create(&parcial).ok()?;
    let mut entrada = r.body_mut().with_config().limit(200 << 20).reader();
    let (mut trozo, mut van, mut dicho) = (vec![0; 64 << 10], 0u64, -1);
    loop {
        let n = entrada.read(&mut trozo).ok()?;
        if n == 0 {
            break;
        }
        salida.write_all(&trozo[..n]).ok()?;
        van += n as u64;
        let parte = (van * 100 / total) as i32;
        if parte != dicho {
            dicho = parte;
            avance(parte);
        }
    }
    salida.sync_all().ok()?;
    drop(salida);
    if van != total {
        return None;
    }
    std::fs::rename(&parcial, &final_).ok()?;
    Some(final_)
}

/// Borra lo descargado que ya no sirve: esta versión o anteriores, y lo que quedó a medias.
pub fn limpiar(carpeta: &Path) {
    let actual = leer(env!("CARGO_PKG_VERSION"));
    for e in std::fs::read_dir(carpeta.join("actualizacion")).into_iter().flatten().flatten() {
        let ruta = e.path();
        let version = ruta.file_stem().and_then(|n| n.to_str()).and_then(leer);
        if version <= actual || ruta.extension().is_some_and(|x| x == "parte") {
            let _ = std::fs::remove_file(ruta);
        }
    }
}
