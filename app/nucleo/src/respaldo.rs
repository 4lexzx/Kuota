//! Copias de seguridad: automáticas (una por día), manuales e importación
//! de copias de esta app (.db) o de versiones anteriores (.json).

use crate::base::{texto_error, Base, Res};
use crate::fecha::Fecha;
use base64::Engine;
use std::fs;
use std::path::Path;

const MAXIMO: usize = 14;

fn io(e: std::io::Error) -> String {
    format!("No se pudo usar el archivo: {e}")
}

impl Base {
    /// Copia completa y compacta en `destino`.
    pub fn exportar(&self, destino: &Path) -> Res<()> {
        let _ = fs::remove_file(destino);
        self.con
            .execute("VACUUM INTO ?", [destino.to_string_lossy()])
            .map(drop)
            .map_err(texto_error)
    }

    /// Una copia por día, como mucho 14. Se llama al abrir la app.
    pub fn respaldo_diario(&self, carpeta: &Path, hoy: Fecha) -> Res<()> {
        fs::create_dir_all(carpeta).map_err(io)?;
        let destino = carpeta.join(format!("{}.db", hoy.iso()));
        if !destino.exists() {
            self.exportar(&destino)?;
        }
        for viejo in respaldos(carpeta).iter().skip(MAXIMO) {
            let _ = fs::remove_file(carpeta.join(format!("{}.db", viejo.iso())));
        }
        Ok(())
    }

    /// Reemplaza los datos por los de un archivo .db o .json. Antes de tocar
    /// nada comprueba el archivo, y guarda lo actual en `seguro`.
    /// Devuelve (clientes, préstamos).
    pub fn importar(&mut self, archivo: &Path, seguro: &Path) -> Res<(usize, usize)> {
        let bytes = fs::read(archivo).map_err(io)?;
        let bytes = if bytes.starts_with(b"SQLite format 3\0") { bytes } else { desde_json(&bytes)? };
        let temporal = archivo.with_extension("importando");
        let resultado: Res<(usize, usize)> = (|| {
            fs::write(&temporal, &bytes).map_err(io)?;
            let nueva = Self::revisar(&temporal)?;
            let cuenta = (nueva.clientes()?.len(), nueva.prestamos(Fecha::hoy())?.len());
            self.exportar(seguro)?;
            let copia = rusqlite::backup::Backup::new(&nueva.con, &mut self.con).map_err(texto_error)?;
            copia
                .run_to_completion(1000, std::time::Duration::ZERO, None)
                .map_err(texto_error)?;
            Ok(cuenta)
        })();
        for sufijo in ["importando", "importando-wal", "importando-shm"] {
            let _ = fs::remove_file(archivo.with_extension(sufijo));
        }
        let cuenta = resultado?;
        self.migrar()?;
        Ok(cuenta)
    }

    fn revisar(ruta: &Path) -> Res<Self> {
        const MAL: &str = "Ese archivo no es una copia de Préstamos.";
        let con = rusqlite::Connection::open(ruta).map_err(|_| MAL)?;
        let tablas: i64 = con
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
                 AND name IN ('clientes', 'prestamos', 'cuotas', 'abonos', 'capital_movs')",
                [],
                |f| f.get(0),
            )
            .map_err(|_| MAL)?;
        if tablas != 5 {
            return Err(MAL.into());
        }
        let estado: String =
            con.query_row("PRAGMA integrity_check", [], |f| f.get(0)).map_err(|_| MAL)?;
        if estado != "ok" {
            return Err("El archivo está dañado.".into());
        }
        // `backup` copia la base tal cual, así que no puede quedar en modo WAL.
        con.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(())).map_err(texto_error)?;
        let mut base = Base { con };
        base.migrar()?;
        Ok(base)
    }
}

/// Fechas con respaldo, de la más nueva a la más antigua.
pub fn respaldos(carpeta: &Path) -> Vec<Fecha> {
    let mut lista: Vec<Fecha> = fs::read_dir(carpeta)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Fecha::leer(e.file_name().to_str()?.strip_suffix(".db")?))
        .collect();
    lista.sort_by(|a, b| b.cmp(a));
    lista
}

fn desde_json(bytes: &[u8]) -> Res<Vec<u8>> {
    const MAL: &str = "Ese archivo no es una copia de Préstamos (.db o .json).";
    // Esas copias traen la marca BOM al principio.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| MAL)?;
    if v["aplicacion"] != "prestamos-su" {
        return Err(MAL.into());
    }
    base64::engine::general_purpose::STANDARD
        .decode(v["base64"].as_str().ok_or(MAL)?)
        .map_err(|_| MAL.into())
}
