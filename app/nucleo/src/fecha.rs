//! Fechas sin hora ni zona: un día es un número, así nunca "salta" por la
//! configuración del teléfono. En la base se guardan como "AAAA-MM-DD".

#[cfg(feature = "base")]
use chrono::{Datelike, Local, Timelike};

const MESES: [&str; 12] = [
    "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre",
    "Octubre", "Noviembre", "Diciembre",
];
const DIAS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

/// Días desde el 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fecha(pub i32);

impl Fecha {
    /// 31/12/2999: un préstamo de pagos libres sin fecha límite.
    pub const SIN_LIMITE: Fecha = Fecha(376_199);

    #[cfg(feature = "base")]
    pub fn hoy() -> Self {
        let a = Local::now();
        Self::de(a.year(), a.month(), a.day())
    }

    /// Año, mes 1-12, día. (Algoritmo "days from civil" de H. Hinnant.)
    pub fn de(anio: i32, mes: u32, dia: u32) -> Self {
        let a = if mes <= 2 { anio - 1 } else { anio };
        let era = a.div_euclid(400);
        let yoe = a.rem_euclid(400);
        let m = (mes as i32 + 9) % 12;
        let doy = (153 * m + 2) / 5 + dia as i32 - 1;
        Fecha(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
    }

    pub fn partes(self) -> (i32, u32, u32) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let dia = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let mes = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (yoe + era * 400 + i32::from(mes <= 2), mes, dia)
    }

    /// Lee "AAAA-MM-DD" y rechaza días que no existen.
    pub fn leer(iso: &str) -> Option<Self> {
        if iso == "2999-12-31" {
            return Some(Self::SIN_LIMITE);
        }
        let b = iso.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        Self::validar(iso.get(..4)?, iso.get(5..7)?, iso.get(8..)?)
    }

    /// Lee lo que escribe una persona: "4/10/2026", "04-10-26".
    pub fn leer_local(texto: &str) -> Option<Self> {
        let mut p = texto.trim().split(['/', '-', '.', ' ']);
        let (d, m, a) = (p.next()?, p.next()?, p.next()?);
        if p.next().is_some() {
            return None;
        }
        let anio = if a.len() == 2 { format!("20{a}") } else { a.to_owned() };
        Self::validar(&anio, m, d)
    }

    fn validar(a: &str, m: &str, d: &str) -> Option<Self> {
        let numero = |s: &str| s.bytes().all(|c| c.is_ascii_digit()).then(|| s.parse::<u32>().ok())?;
        let (a, m, d) = (numero(a)?, numero(m)?, numero(d)?);
        if !(1900..=2200).contains(&a) || !(1..=12).contains(&m) || d < 1 {
            return None;
        }
        let f = Self::de(a as i32, m, d);
        (f.partes() == (a as i32, m, d)).then_some(f)
    }

    pub fn mas(self, dias: i32) -> Self {
        Fecha(self.0 + dias)
    }

    /// Lunes = 0.
    pub fn dia_semana(self) -> usize {
        (self.0 + 3).rem_euclid(7) as usize
    }

    pub fn iso(self) -> String {
        let (a, m, d) = self.partes();
        format!("{a:04}-{m:02}-{d:02}")
    }

    /// "04/10/2026"
    pub fn local(self) -> String {
        if self == Fecha::SIN_LIMITE {
            return "sin fecha límite".into();
        }
        let (a, m, d) = self.partes();
        format!("{d:02}/{m:02}/{a}")
    }

    /// "dom 4 oct"
    pub fn corta(self) -> String {
        let (_, m, d) = self.partes();
        format!("{} {d} {}", self.nombre_dia(), &MESES[m as usize - 1][..3].to_lowercase())
    }

    pub fn nombre_dia(self) -> &'static str {
        DIAS[self.dia_semana()]
    }

    /// "Vence hoy", "Vence en 3 días", "2 días de atraso"
    pub fn vencimiento(self, hoy: Self) -> String {
        if self == Fecha::SIN_LIMITE {
            return "Sin fecha límite".into();
        }
        match self.0 - hoy.0 {
            0 => "Vence hoy".into(),
            1 => "Vence mañana".into(),
            -1 => "1 día de atraso".into(),
            n if n > 1 => format!("Vence en {n} días"),
            n => format!("{} días de atraso", -n),
        }
    }
}

/// "Octubre 2026" (mes 1-12).
pub fn nombre_mes(anio: i32, mes: u32) -> String {
    format!("{} {anio}", MESES[(mes as usize - 1) % 12])
}

pub fn dias_del_mes(anio: i32, mes: u32) -> u32 {
    let (a, m) = if mes == 12 { (anio + 1, 1) } else { (anio, mes + 1) };
    Fecha::de(a, m, 1).mas(-1).partes().2
}

/// "2026-10-04 15:30:12", para el momento en que se registró algo.
#[cfg(feature = "base")]
pub fn ahora() -> String {
    let a = Local::now();
    format!("{} {:02}:{:02}:{:02}", Fecha::hoy().iso(), a.hour(), a.minute(), a.second())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        assert_eq!(Fecha::SIN_LIMITE.iso(), "2999-12-31");
        for n in -20_000..60_000 {
            let f = Fecha(n);
            let (a, m, d) = f.partes();
            assert_eq!(Fecha::de(a, m, d), f);
        }
        assert_eq!(Fecha::leer("1970-01-01"), Some(Fecha(0)));
        assert_eq!(Fecha::leer("2026-02-30"), None);
        assert_eq!(Fecha::leer_local("4/10/26").unwrap().iso(), "2026-10-04");
        assert_eq!(Fecha::leer("2026-10-04").unwrap().corta(), "dom 4 oct");
        assert_eq!(dias_del_mes(2028, 2), 29);
        assert_eq!(dias_del_mes(2026, 12), 31);
    }
}

/// "26/12/2026 a las 10:42", en la hora del teléfono, de una fecha con zona.
#[cfg(feature = "base")]
pub fn momento(iso: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(iso).ok()?.with_timezone(&chrono::Local);
    Some(t.format("%d/%m/%Y a las %H:%M").to_string())
}
