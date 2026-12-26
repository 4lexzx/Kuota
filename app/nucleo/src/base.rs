//! SQLite dentro del teléfono: esquema, migración y lectura.
//!
//! También abre un `prestamos.db` de versiones anteriores y le añade lo que falta.

use crate::calculo::{resumir, Abono, Cuota, Frecuencia, Resumen};
use crate::dinero::{a_centimos, a_soles};
use crate::fecha::Fecha;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashMap;
use std::path::Path;

pub type Res<T> = Result<T, String>;

pub(crate) fn texto_error(e: rusqlite::Error) -> String {
    format!("No se pudo guardar o leer: {e}")
}

/// Lo que se añade a las bases de versiones anteriores.
const COLUMNAS: [(&str, &str, &str); 6] = [
    ("prestamos", "libre", "INTEGER NOT NULL DEFAULT 0"),
    ("cuotas", "fecha_original", "TEXT"),
    ("cuotas", "interes_a_capital", "INTEGER NOT NULL DEFAULT 0"),
    ("capital_movs", "reponer_el", "TEXT"),
    ("capital_movs", "retiro_id", "INTEGER"),
    ("cuotas", "abono_usado", "REAL NOT NULL DEFAULT 0"),
];

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS ajustes (clave TEXT PRIMARY KEY, valor TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS clientes (
  id INTEGER PRIMARY KEY AUTOINCREMENT, nombre TEXT NOT NULL,
  telefono TEXT NOT NULL DEFAULT '', dni TEXT NOT NULL DEFAULT '',
  ubicacion TEXT NOT NULL DEFAULT '', notas TEXT NOT NULL DEFAULT '', creado_en TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS prestamos (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  cliente_id INTEGER NOT NULL REFERENCES clientes(id) ON DELETE CASCADE,
  monto REAL NOT NULL, tasa_pct REAL NOT NULL, tasa_origen TEXT NOT NULL DEFAULT 'automatica',
  frecuencia TEXT NOT NULL, num_cuotas INTEGER NOT NULL, fecha_inicio TEXT NOT NULL,
  dias_totales INTEGER NOT NULL, interes_total REAL NOT NULL, total_pagar REAL NOT NULL,
  cuota REAL NOT NULL, estado TEXT NOT NULL DEFAULT 'activo', notas TEXT NOT NULL DEFAULT '',
  refinanciado_de INTEGER REFERENCES prestamos(id) ON DELETE SET NULL,
  creado_en TEXT NOT NULL, cerrado_en TEXT);
CREATE TABLE IF NOT EXISTS cuotas (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  prestamo_id INTEGER NOT NULL REFERENCES prestamos(id) ON DELETE CASCADE,
  numero INTEGER NOT NULL, fecha TEXT NOT NULL, monto REAL NOT NULL, interes REAL NOT NULL,
  capital REAL NOT NULL, estado TEXT NOT NULL DEFAULT 'pendiente', fecha_pago TEXT,
  UNIQUE (prestamo_id, numero));
CREATE TABLE IF NOT EXISTS abonos (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  prestamo_id INTEGER NOT NULL REFERENCES prestamos(id) ON DELETE CASCADE,
  monto REAL NOT NULL, fecha TEXT NOT NULL, cuota_inicio INTEGER NOT NULL DEFAULT 1,
  nota TEXT NOT NULL DEFAULT '', creado_en TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS capital_movs (
  id INTEGER PRIMARY KEY AUTOINCREMENT, tipo TEXT NOT NULL, monto REAL NOT NULL,
  fecha TEXT NOT NULL, nota TEXT NOT NULL DEFAULT '', creado_en TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS refinanciamientos (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  prestamo_origen_id INTEGER NOT NULL REFERENCES prestamos(id) ON DELETE CASCADE,
  prestamo_nuevo_id INTEGER NOT NULL REFERENCES prestamos(id) ON DELETE CASCADE,
  monto_nuevo REAL NOT NULL, fecha TEXT NOT NULL, nota TEXT NOT NULL DEFAULT '',
  creado_en TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS ganancia_retiros (
  id INTEGER PRIMARY KEY AUTOINCREMENT, monto REAL NOT NULL, fecha TEXT NOT NULL,
  nota TEXT NOT NULL DEFAULT '', creado_en TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_prestamos_cliente ON prestamos (cliente_id);
CREATE INDEX IF NOT EXISTS idx_cuotas_prestamo ON cuotas (prestamo_id);
CREATE INDEX IF NOT EXISTS idx_abonos_prestamo ON abonos (prestamo_id);
";

#[derive(Clone, Debug, Default)]
pub struct Cliente {
    pub id: i64,
    pub nombre: String,
    pub telefono: String,
    pub dni: String,
    pub ubicacion: String,
    pub notas: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    Activo,
    Terminado,
    Refinanciado,
}

#[derive(Clone, Debug)]
pub struct AbonoReg {
    pub id: i64,
    pub monto: i64,
    pub fecha: Fecha,
    pub cuota_inicio: i64,
    pub nota: String,
}

#[derive(Clone, Debug)]
pub struct Prestamo {
    pub id: i64,
    pub cliente_id: i64,
    pub cliente: String,
    pub telefono: String,
    pub monto: i64,
    pub tasa: f64,
    pub tasa_manual: bool,
    pub frecuencia: Frecuencia,
    pub inicio: Fecha,
    /// Día en que se entregó: cuando se registró, o antes si ya había pagos.
    pub creado: Fecha,
    pub interes_total: i64,
    pub total: i64,
    pub cuota: i64,
    pub estado: Estado,
    pub notas: String,
    /// Sin plan de cuotas: se anota cada pago, por el monto que sea.
    pub libre: bool,
    pub cuotas: Vec<Cuota>,
    pub abonos: Vec<AbonoReg>,
    pub resumen: Resumen,
}

impl Prestamo {
    pub fn abonos_simples(&self) -> Vec<Abono> {
        simples(&self.abonos)
    }
}

pub(crate) fn simples(abonos: &[AbonoReg]) -> Vec<Abono> {
    abonos.iter().map(|a| Abono { monto: a.monto, cuota_inicio: a.cuota_inicio }).collect()
}

#[derive(Clone, Debug)]
pub struct MovCapital {
    pub id: i64,
    /// inicial, extra, retiro, reposicion o ganancia
    pub tipo: String,
    pub monto: i64,
    pub fecha: Fecha,
    pub nota: String,
    /// Un retiro que piensas devolver, y cuándo.
    pub reponer_el: Option<Fecha>,
    /// En una reposición, el retiro que devuelve.
    pub retiro: Option<i64>,
}

/// Ganancia que sacaste para ti.
#[derive(Clone, Debug)]
pub struct RetiroGanancia {
    pub id: i64,
    pub monto: i64,
    pub fecha: Fecha,
    pub nota: String,
}

pub struct Base {
    pub(crate) con: Connection,
}

impl Base {
    /// Versión de las tablas.
    pub const VERSION: i64 = 4;

    pub fn abrir(ruta: &Path) -> Res<Self> {
        let con = Connection::open(ruta).map_err(texto_error)?;
        con.busy_timeout(std::time::Duration::from_secs(3)).map_err(texto_error)?;
        con.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;")
            .map_err(texto_error)?;
        Self::preparar(con)
    }

    pub fn en_memoria() -> Res<Self> {
        Self::preparar(Connection::open_in_memory().map_err(texto_error)?)
    }

    fn preparar(con: Connection) -> Res<Self> {
        let mut base = Base { con };
        base.migrar()?;
        Ok(base)
    }

    pub(crate) fn migrar(&mut self) -> Res<()> {
        let paso = || -> rusqlite::Result<()> {
            self.con.execute_batch("PRAGMA foreign_keys = ON;")?;
            let version: i64 = self.con.query_row("PRAGMA user_version", [], |f| f.get(0))?;
            if version >= Self::VERSION {
                return Ok(());
            }
            let tx = self.con.unchecked_transaction()?;
            tx.execute_batch(ESQUEMA)?;
            for (tabla, columna, tipo) in COLUMNAS {
                let tiene: bool = tx.query_row(
                    "SELECT COUNT(*) > 0 FROM pragma_table_info(?) WHERE name = ?",
                    [tabla, columna],
                    |f| f.get(0),
                )?;
                if !tiene {
                    tx.execute_batch(&format!("ALTER TABLE {tabla} ADD COLUMN {columna} {tipo};"))?;
                    if columna == "abono_usado" {
                        deducir_abonos_usados(&tx)?;
                    }
                }
            }
            tx.pragma_update(None, "user_version", Self::VERSION)?;
            tx.commit()
        };
        paso().map_err(texto_error)
    }

    pub fn ajuste(&self, clave: &str) -> Option<String> {
        self.con
            .query_row("SELECT valor FROM ajustes WHERE clave = ?", [clave], |f| f.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn guardar_ajuste(&self, clave: &str, valor: &str) -> Res<()> {
        self.con
            .execute(
                "INSERT INTO ajustes (clave, valor) VALUES (?, ?)
                 ON CONFLICT (clave) DO UPDATE SET valor = excluded.valor",
                [clave, valor],
            )
            .map(drop)
            .map_err(texto_error)
    }

    /// Resume todos los datos en un texto corto: cambia si cambia algo.
    /// El tema y el aviso no cuentan, porque son de cada teléfono.
    pub fn huella(&self) -> Res<String> {
        use rusqlite::types::ValueRef;
        // FNV-1a: no depende de la versión de Rust ni del teléfono.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut sumar = |bytes: &[u8]| {
            for b in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
                h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
            }
        };
        let mut paso = || -> rusqlite::Result<()> {
            for consulta in [
                "SELECT * FROM ajustes WHERE clave NOT IN ('tema', 'aviso', 'recordatorios', 'sonidos', 'sin-cuenta') ORDER BY clave",
                "SELECT * FROM clientes ORDER BY id",
                "SELECT * FROM prestamos ORDER BY id",
                "SELECT * FROM cuotas ORDER BY id",
                "SELECT * FROM abonos ORDER BY id",
                "SELECT * FROM capital_movs ORDER BY id",
                "SELECT * FROM refinanciamientos ORDER BY id",
                "SELECT * FROM ganancia_retiros ORDER BY id",
            ] {
                sumar(consulta.as_bytes());
                let mut c = self.con.prepare(consulta)?;
                let columnas = c.column_count();
                let mut filas = c.query([])?;
                while let Some(f) = filas.next()? {
                    for i in 0..columnas {
                        match f.get_ref(i)? {
                            ValueRef::Null => sumar(b"n"),
                            ValueRef::Integer(n) => sumar(&n.to_le_bytes()),
                            ValueRef::Real(n) => sumar(&n.to_bits().to_le_bytes()),
                            ValueRef::Text(t) | ValueRef::Blob(t) => sumar(t),
                        }
                    }
                }
            }
            Ok(())
        };
        paso().map_err(texto_error)?;
        Ok(format!("{h:016x}"))
    }

    pub fn tasa_semana(&self) -> f64 {
        self.ajuste("tasaSemana")
            .and_then(|t| t.parse().ok())
            .filter(|t: &f64| t.is_finite() && *t > 0.0)
            .unwrap_or(5.0)
    }

    pub fn clientes(&self) -> Res<Vec<Cliente>> {
        let leer = || -> rusqlite::Result<Vec<Cliente>> {
            self.con
                .prepare_cached(
                    "SELECT id, nombre, telefono, dni, ubicacion, notas FROM clientes
                     ORDER BY nombre COLLATE NOCASE",
                )?
                .query_map([], |f| {
                    Ok(Cliente {
                        id: f.get(0)?,
                        nombre: f.get(1)?,
                        telefono: f.get(2)?,
                        dni: f.get(3)?,
                        ubicacion: f.get(4)?,
                        notas: f.get(5)?,
                    })
                })?
                .collect()
        };
        leer().map_err(texto_error)
    }

    /// Todos los préstamos con sus cuotas, abonos y resumen, en 3 consultas.
    pub fn prestamos(&self, hoy: Fecha) -> Res<Vec<Prestamo>> {
        self.leer_prestamos(None, hoy).map_err(texto_error)
    }

    pub fn prestamo(&self, id: i64, hoy: Fecha) -> Res<Prestamo> {
        self.leer_prestamos(Some(id), hoy)
            .map_err(texto_error)?
            .pop()
            .ok_or_else(|| "Ese préstamo ya no existe.".into())
    }

    fn leer_prestamos(&self, id: Option<i64>, hoy: Fecha) -> rusqlite::Result<Vec<Prestamo>> {
        let mut cuotas: HashMap<i64, Vec<Cuota>> = HashMap::new();
        let mut consulta = self.con.prepare_cached(
            "SELECT prestamo_id, numero, fecha, monto, interes, capital, estado, fecha_pago, abono_usado,
                    fecha_original, interes_a_capital
             FROM cuotas WHERE ?1 IS NULL OR prestamo_id = ?1 ORDER BY prestamo_id, numero",
        )?;
        let mut filas = consulta.query([id])?;
        while let Some(f) = filas.next()? {
            cuotas.entry(f.get(0)?).or_default().push(Cuota {
                numero: f.get(1)?,
                fecha: leer_fecha(f, 2)?,
                monto: centimos(f, 3)?,
                interes: centimos(f, 4)?,
                capital: centimos(f, 5)?,
                pagada: f.get_ref(6)?.as_str().unwrap_or("") == "pagada",
                fecha_pago: f.get::<_, Option<String>>(7)?.and_then(|t| Fecha::leer(&t)),
                abono_usado: centimos(f, 8)?,
                fecha_original: f.get::<_, Option<String>>(9)?.and_then(|t| Fecha::leer(&t)),
                al_capital: f.get(10)?,
            });
        }
        let mut abonos: HashMap<i64, Vec<AbonoReg>> = HashMap::new();
        let mut consulta = self.con.prepare_cached(
            "SELECT prestamo_id, id, monto, fecha, cuota_inicio, nota FROM abonos
             WHERE ?1 IS NULL OR prestamo_id = ?1 ORDER BY fecha, id",
        )?;
        let mut filas = consulta.query([id])?;
        while let Some(f) = filas.next()? {
            abonos.entry(f.get(0)?).or_default().push(AbonoReg {
                id: f.get(1)?,
                monto: centimos(f, 2)?,
                fecha: leer_fecha(f, 3)?,
                cuota_inicio: f.get(4)?,
                nota: f.get(5)?,
            });
        }
        self.con
            .prepare_cached(
                "SELECT p.id, p.cliente_id, c.nombre, c.telefono, p.monto, p.tasa_pct, p.tasa_origen,
                        p.frecuencia, p.fecha_inicio, p.interes_total, p.total_pagar, p.cuota,
                        p.estado, p.notas, p.libre, p.creado_en
                 FROM prestamos p JOIN clientes c ON c.id = p.cliente_id
                 WHERE ?1 IS NULL OR p.id = ?1
                 ORDER BY p.fecha_inicio DESC, p.id DESC",
            )?
            .query_map([id], |f| {
                let id: i64 = f.get(0)?;
                let cuotas = cuotas.remove(&id).unwrap_or_default();
                let abonos = abonos.remove(&id).unwrap_or_default();
                let (monto, interes_total, total) = (centimos(f, 4)?, centimos(f, 9)?, centimos(f, 10)?);
                let resumen = resumir(monto, interes_total, total, &cuotas, &simples(&abonos), hoy);
                let inicio = leer_fecha(f, 8)?;
                let registrado = f.get_ref(15)?.as_str().unwrap_or("").get(..10).and_then(Fecha::leer);
                let pagos = cuotas.iter().filter_map(|c| c.fecha_pago).chain(abonos.iter().map(|a| a.fecha));
                let creado = pagos.chain(registrado).fold(inicio, Fecha::min);
                Ok(Prestamo {
                    creado,
                    id,
                    cliente_id: f.get(1)?,
                    cliente: f.get(2)?,
                    telefono: f.get(3)?,
                    monto,
                    tasa: f.get(5)?,
                    tasa_manual: f.get_ref(6)?.as_str().unwrap_or("") == "manual",
                    frecuencia: Frecuencia::leer(f.get_ref(7)?.as_str().unwrap_or(""))
                        .unwrap_or(Frecuencia::Semanal),
                    inicio,
                    interes_total,
                    total,
                    cuota: centimos(f, 11)?,
                    estado: match f.get_ref(12)?.as_str().unwrap_or("") {
                        "terminado" => Estado::Terminado,
                        "cerrado_refinanciado" => Estado::Refinanciado,
                        _ => Estado::Activo,
                    },
                    notas: f.get(13)?,
                    libre: f.get(14)?,
                    cuotas,
                    abonos,
                    resumen,
                })
            })?
            .collect()
    }

    pub fn movimientos(&self) -> Res<Vec<MovCapital>> {
        let leer = || -> rusqlite::Result<Vec<MovCapital>> {
            self.con
                .prepare_cached("SELECT id, tipo, monto, fecha, nota, reponer_el, retiro_id FROM capital_movs ORDER BY fecha DESC, id DESC")?
                .query_map([], |f| {
                    Ok(MovCapital {
                        id: f.get(0)?,
                        tipo: f.get(1)?,
                        monto: centimos(f, 2)?,
                        fecha: leer_fecha(f, 3)?,
                        nota: f.get(4)?,
                        reponer_el: f.get::<_, Option<String>>(5)?.and_then(|t| Fecha::leer(&t)),
                        retiro: f.get(6)?,
                    })
                })?
                .collect()
        };
        leer().map_err(texto_error)
    }

    pub fn retiros_de_ganancia(&self) -> Res<Vec<RetiroGanancia>> {
        let leer = || -> rusqlite::Result<Vec<RetiroGanancia>> {
            self.con
                .prepare_cached("SELECT id, monto, fecha, nota FROM ganancia_retiros ORDER BY fecha DESC, id DESC")?
                .query_map([], |f| {
                    Ok(RetiroGanancia { id: f.get(0)?, monto: centimos(f, 1)?, fecha: leer_fecha(f, 2)?, nota: f.get(3)? })
                })?
                .collect()
        };
        leer().map_err(texto_error)
    }
}

fn centimos(f: &Row, i: usize) -> rusqlite::Result<i64> {
    f.get::<_, f64>(i).map(a_centimos)
}

fn leer_fecha(f: &Row, i: usize) -> rusqlite::Result<Fecha> {
    let t: String = f.get(i)?;
    // Alguna fecha antigua puede traer la hora detrás.
    t.get(..10).and_then(Fecha::leer).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            i,
            rusqlite::types::Type::Text,
            format!("fecha no válida: {t}").into(),
        )
    })
}

/// Los datos antiguos no decían qué cuotas pagó un abono, y por eso se
/// descontaba dos veces. Se deduce: el abono cubre, en orden, las cuotas
/// pagadas desde su inicio cuya fecha de pago no es anterior al abono.
fn deducir_abonos_usados(con: &Connection) -> rusqlite::Result<()> {
    let abonos: Vec<(i64, i64, String, i64)> = con
        .prepare("SELECT prestamo_id, monto, fecha, cuota_inicio FROM abonos ORDER BY prestamo_id, fecha, id")?
        .query_map([], |f| Ok((f.get(0)?, centimos(f, 1)?, f.get(2)?, f.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let mut ocupado: HashMap<i64, i64> = HashMap::new();
    for (prestamo, mut resta, fecha, inicio) in abonos {
        let cuotas: Vec<(i64, i64, bool)> = con
            .prepare_cached(
                "SELECT id, monto, estado = 'pagada', fecha_pago FROM cuotas
                 WHERE prestamo_id = ?1 AND numero >= ?2
                   AND (estado <> 'pagada' OR COALESCE(fecha_pago, '9') >= ?3)
                 ORDER BY numero",
            )?
            .query_map(params![prestamo, inicio, fecha], |f| {
                Ok((f.get(0)?, centimos(f, 1)?, f.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        for (id, monto, pagada) in cuotas {
            let ya = ocupado.entry(id).or_default();
            let usa = resta.min(monto - *ya);
            *ya += usa;
            resta -= usa;
            if pagada && usa > 0 {
                con.execute("UPDATE cuotas SET abono_usado = ? WHERE id = ?", params![a_soles(*ya), id])?;
            }
        }
    }
    Ok(())
}
